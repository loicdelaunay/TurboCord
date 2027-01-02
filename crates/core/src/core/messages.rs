//! Writing, and telling what was read.

use super::{Core, Inner, read_all::Held};
use crate::{
    Change, Error, InstanceId, Key, Result, composer,
    gif::GifItem,
    markup,
    split::split,
    state::{Delivery, LoadFailure, SendFailure, Transfer},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::{task::AbortHandle, time::Instant};
use turbocord_client::{
    AllowedMentions, Error as ClientError, MessageEdit, NewMessage, NewPoll, Page, Progress, Upload, UploadSource,
    nonce,
};
use turbocord_model::{
    Attachment, Emoji, Message, MessageFlags, MessageKind, MessageReference, Snowflake, User,
    gateway::{MessageAck, ReactionEvent},
};

/// A message to send.
#[derive(Clone, Debug, Default)]
pub struct Outgoing {
    pub content: String,
    /// The message answered, and whether to notify its author.
    pub reply_to: Option<(Snowflake, bool)>,
    pub files: Vec<Upload>,
    pub stickers: Vec<Snowflake>,
    pub poll: Option<NewPoll>,
    /// Notifies nobody.
    pub silent: bool,
    /// Without previews of its links.
    pub no_embeds: bool,
    /// Not a command, although it may start like one.
    pub literal: bool,
}

/// What did not leave of several messages.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Unfinished {
    /// The first one that was not even tried.
    pub next: usize,
    /// What happened to the one before. `None` when it was stopped on purpose.
    pub failure: Option<SendFailure>,
}

impl Outgoing {
    pub fn text(content: impl Into<String>) -> Self {
        Self { content: content.into(), ..Self::default() }
    }

    /// A GIF alone, as the official client sends them.
    pub fn gif(gif: &GifItem) -> Self {
        match &gif.file {
            Some(path) => Self { files: Upload::file(path.clone()).into_iter().collect(), ..Self::default() },
            None => Self::text(gif.url.clone()),
        }
    }

    fn build(&self, channel: Snowflake, nonce: &str) -> NewMessage {
        let mut message = NewMessage::text(self.content.clone());
        if let Some((id, ping)) = self.reply_to {
            message = message.reply_to(channel, id, ping);
        }
        message.nonce = Some(nonce.to_owned());
        message.sticker_ids.clone_from(&self.stickers);
        message.poll.clone_from(&self.poll);
        message.flags.set(MessageFlags::SUPPRESS_NOTIFICATIONS, self.silent);
        message.flags.set(MessageFlags::SUPPRESS_EMBEDS, self.no_embeds);
        message.flags |= self.flags();
        message
    }

    /// What to show until the server answers.
    fn preview(&self, channel: Key, nonce: &str, replied: Option<Message>) -> Message {
        let attachment = |(upload, id): (&Upload, u64)| Attachment {
            id: Snowflake(id),
            filename: upload.filename.clone(),
            description: upload.description.clone(),
            size: match &upload.source {
                UploadSource::Memory(bytes) => bytes.len() as u64,
                UploadSource::File(_) => 0,
            },
            duration_secs: upload.voice.as_ref().map(|voice| voice.duration_secs),
            waveform: upload.voice.as_ref().map(|voice| voice.waveform.clone()),
            ..Default::default()
        };
        Message {
            channel_id: channel.id,
            content: self.content.clone(),
            timestamp: crate::clock::to_iso(crate::clock::now_ms()),
            kind: if self.reply_to.is_some() { MessageKind::Reply } else { MessageKind::Default },
            attachments: self.files.iter().zip(0..).map(attachment).collect(),
            message_reference: self.reply_to.map(|(id, _)| MessageReference {
                message_id: Some(id),
                channel_id: Some(channel.id),
                ..Default::default()
            }),
            referenced_message: replied.map(Box::new),
            nonce: Some(nonce.to_owned()),
            flags: self.flags(),
            ..Default::default()
        }
    }
}

/// What can be read of a message on another server: its text, the addresses of
/// its files, and what embeds or a poll said when there was no text.
fn portable(state: &crate::State, channel: Key, message: &Message) -> String {
    let message = message.message_snapshots.first().map_or(message, |s| &s.message);
    let mut parts = vec![markup::portable(state, channel, &message.content)];
    parts.extend(message.attachments.iter().map(|a| a.url.clone()));
    parts.extend(message.sticker_items.iter().map(|s| format!(":{}:", s.name)));
    if message.content.trim().is_empty() {
        for embed in &message.embeds {
            let texts = [&embed.title, &embed.description, &embed.url].into_iter().flatten();
            parts.extend(texts.map(|t| markup::portable(state, channel, t)));
        }
    }
    if let Some(poll) = &message.poll {
        parts.extend(poll.question.text.clone());
        let answers = poll.answers.iter().filter_map(|a| a.poll_media.text.as_deref());
        parts.extend(answers.map(|a| format!("- {a}")));
    }
    parts.retain(|p| !p.trim().is_empty());
    parts.join("\n").trim().to_owned()
}

/// Kept until the server has it.
pub(super) struct Unsent {
    outgoing: Arc<Outgoing>,
    task: Option<AbortHandle>,
}

#[derive(Default)]
pub(super) struct Acks {
    /// Read here, not told yet.
    pub waiting: HashMap<Key, Snowflake>,
    /// Told, not confirmed yet.
    told: HashMap<Key, HashSet<Snowflake>>,
    /// Everything was read at once, which can still be undone.
    pub held: Option<Held>,
}

impl Acks {
    /// Whatever was read there no longer counts.
    pub fn forget(&mut self, channel: Key) {
        self.waiting.remove(&channel);
        if let Some(held) = &mut self.held {
            held.forget(channel);
        }
    }

    pub fn tell(&mut self, instance: InstanceId, read: &[(Snowflake, Snowflake)]) {
        for (channel, message) in read {
            self.told.entry(Key::new(instance, *channel)).or_default().insert(*message);
        }
    }

    pub fn untold(&mut self, instance: InstanceId, read: &[(Snowflake, Snowflake)]) {
        read.iter().for_each(|(channel, _)| _ = self.told.remove(&Key::new(instance, *channel)));
    }

    /// A channel was marked unread here: forgets that it was read, and expects
    /// the confirmation.
    pub fn went_back(&mut self, channel: Key, to: Snowflake) {
        self.forget(channel);
        self.told.entry(channel).or_default().insert(to);
    }
}

/// Reading a busy channel makes one request, not one by message.
const ACK_DELAY: Duration = Duration::from_millis(1200);
const TYPING_INTERVAL: Duration = Duration::from_secs(8);

impl Core {
    /// Shows a message at once and sends it. The answer tells how it went, and
    /// so does the [`Delivery`] of the message on screen.
    pub async fn send(&self, channel: Key, mut outgoing: Outgoing) -> Result<Snowflake, SendFailure> {
        if !outgoing.literal
            && let Some(expanded) = composer::expand_command(&outgoing.content)
        {
            outgoing.content = expanded;
        }
        outgoing.content = self.0.hooks.before_send(channel, outgoing.content);
        let nonce = nonce();
        let inner = &self.0;
        let behind = inner.update(|state, fx| {
            let replied = outgoing.reply_to.and_then(|(id, _)| state.message(channel, id));
            let preview = outgoing.preview(channel, &nonce, replied.map(|i| i.message.clone()));
            state.add_pending(channel, preview, fx);
            state.messages(channel).is_some_and(|w| w.has_newer)
        });
        if behind {
            inner.load(channel, Page::Latest);
        }
        self.deliver(channel, nonce, Arc::new(outgoing)).await
    }

    /// Sends several messages, each once the server has the one before. `next` is called
    /// ahead of each with its place, and stops there by answering `false`. What cannot be
    /// sent stops the others too: it stays on screen like any message that failed.
    pub async fn send_in_turn(
        &self,
        channel: Key,
        messages: Vec<Outgoing>,
        mut next: impl FnMut(usize) -> bool,
    ) -> Result<(), Unfinished> {
        for (i, message) in messages.into_iter().enumerate() {
            if !next(i) {
                return Err(Unfinished { next: i, failure: None });
            }
            if let Err(failure) = self.send(channel, message).await {
                return Err(Unfinished { next: i + 1, failure: Some(failure) });
            }
        }
        Ok(())
    }

    /// Sends again a message that failed.
    pub async fn retry(&self, channel: Key, nonce: &str) -> Result<Snowflake, SendFailure> {
        let known = self.0.unsent.lock().get(&(channel, nonce.to_owned())).map(|u| u.outgoing.clone());
        let Some(outgoing) = known else {
            return Err(SendFailure::Refused { code: 0, message: String::new() });
        };
        let delivery = Delivery::Sending(Transfer::default());
        self.0.update(|state, fx| state.set_delivery(channel, nonce, delivery, fx));
        // The same nonce: a server that enforces it answers with the message of the first
        // attempt, if that one had arrived after all.
        self.deliver(channel, nonce.to_owned(), outgoing).await
    }

    /// Gives up on a message that failed, or stops sending its files.
    pub fn cancel(&self, channel: Key, nonce: &str) {
        let unsent = self.0.unsent.lock().remove(&(channel, nonce.to_owned()));
        if let Some(task) = unsent.and_then(|u| u.task) {
            task.abort();
        }
        self.0.update(|state, fx| state.drop_pending(channel, nonce, fx));
    }

    async fn deliver(&self, channel: Key, nonce: String, outgoing: Arc<Outgoing>) -> Result<Snowflake, SendFailure> {
        let inner = self.0.clone();
        let id = (channel, nonce.clone());
        inner.unsent.lock().insert(id.clone(), Unsent { outgoing: outgoing.clone(), task: None });
        let task = self.0.rt.spawn(async move {
            let sent = inner.transmit(channel, &nonce, &outgoing).await;
            match sent {
                Ok(message) => {
                    inner.unsent.lock().remove(&(channel, nonce.clone()));
                    let id = message.id;
                    let remember = inner.hooks.wants_recent_messages() || inner.state.read().looks_back();
                    inner.update(|state, fx| {
                        state.drop_pending(channel, &nonce, fx);
                        state.message_received(channel.instance, message, remember, fx);
                    });
                    Ok(id)
                }
                Err(failure) => {
                    let delivery = Delivery::Failed(failure.clone());
                    inner.update(|state, fx| state.set_delivery(channel, &nonce, delivery, fx));
                    Err(failure)
                }
            }
        });
        if let Some(unsent) = self.0.unsent.lock().get_mut(&id) {
            unsent.task = Some(task.abort_handle());
        }
        // Cancelled, or closing.
        task.await.unwrap_or(Err(SendFailure::Network))
    }

    /// Copies a message elsewhere. Between two servers only its content can follow.
    pub async fn forward(&self, from: Key, message: Snowflake, to: Key) -> Result<Snowflake> {
        if from.instance == to.instance {
            let guild = self.read(|s| s.guild_of(from)).map(|g| g.id);
            let copy = NewMessage::forward(guild, from.id, message);
            let sent = self.request(to.instance, move |rest| async move { rest.send_message(to.id, &copy).await });
            return Ok(sent.await?.id);
        }
        let (text, limit) = self
            .read(|state| {
                let text = portable(state, from, &state.message(from, message)?.message);
                Some((text, state.message_limit(to.instance)))
            })
            .filter(|(text, _)| !text.is_empty())
            .ok_or(Error::NotFound)?;
        self.request(to.instance, move |rest| async move {
            let mut last = Snowflake::default();
            for part in split(&text, limit) {
                let mut copy = NewMessage::text(part.text);
                // Whoever wrote it cannot call the people of another server.
                copy.allowed_mentions = Some(AllowedMentions { parse: Vec::new(), replied_user: false });
                last = rest.send_message(to.id, &copy).await?.id;
            }
            Ok(last)
        })
        .await
    }

    pub async fn edit_message(&self, channel: Key, message: Snowflake, content: &str) -> Result<()> {
        let edit = MessageEdit { content: Some(content.to_owned()), ..Default::default() };
        // The event that follows changes what is displayed.
        self.request(channel.instance, move |rest| async move {
            rest.edit_message(channel.id, message, &edit).await.map(drop)
        })
        .await
    }

    /// Adds our reaction, or takes it back. Shown before the server agrees.
    pub async fn toggle_reaction(&self, channel: Key, message: Snowflake, emoji: Emoji) -> Result<()> {
        let react = |add: bool| {
            self.0.update(|state, fx| {
                let shown = state.shown(channel.instance);
                let Some(instance) = state.instance_mut(channel.instance) else { return };
                let event = ReactionEvent {
                    user_id: instance.me.id,
                    channel_id: channel.id,
                    message_id: message,
                    guild_id: None,
                    emoji: emoji.clone(),
                    ..Default::default()
                };
                instance.react(&event, add, &shown, fx);
            });
        };
        let add = self.read(|state| {
            let item = state.message(channel, message);
            !item.is_some_and(|i| i.message.reactions.iter().any(|r| r.me && r.emoji.same(&emoji)))
        });
        react(add);
        let copy = emoji.clone();
        let asked = self.request(channel.instance, move |rest| async move {
            if add {
                rest.react(channel.id, message, &copy).await
            } else {
                rest.unreact(channel.id, message, &copy, None).await
            }
        });
        asked.await.inspect_err(|_| react(!add))
    }

    /// To call on each key press: tells the others once in a while.
    pub fn typing(&self, channel: Key) {
        if !self.read(|s| s.settings.send_typing) {
            return;
        }
        let Ok(rest) = self.0.rest(channel.instance) else { return };
        let now = Instant::now();
        let mut last = self.0.typed.lock();
        if last.is_some_and(|(c, at)| c == channel && now - at < TYPING_INTERVAL) {
            return;
        }
        *last = Some((channel, now));
        self.0.rt.spawn(async move { rest.typing(channel.id).await });
    }

    /// Shows a message that only this user sees, until the channel is unloaded.
    pub fn show_local_message(&self, channel: Key, author: &str, content: &str) {
        self.0.update(|state, fx| {
            let last = state.messages(channel).and_then(|w| w.end_id()).unwrap_or_default();
            let id = Snowflake::from_timestamp_ms(crate::clock::now_ms()).max(Snowflake(last.0 + 1));
            let message = Message {
                id,
                channel_id: channel.id,
                author: User { username: author.to_owned(), bot: true, ..Default::default() },
                content: content.to_owned(),
                timestamp: crate::clock::to_iso(crate::clock::now_ms()),
                flags: MessageFlags::EPHEMERAL,
                // Not a person of this server.
                webhook_id: Some(Snowflake(0)),
                ..Default::default()
            };
            state.message_received(channel.instance, message, false, fx);
        });
    }

    /// Removes from the screen a deleted message that was kept, or one only
    /// visible here.
    pub fn dismiss_message(&self, channel: Key, message: Snowflake) {
        self.0.update(|state, fx| {
            let local =
                state.message(channel, message).is_some_and(|i| i.message.flags.contains(MessageFlags::EPHEMERAL));
            if local {
                state.delete_message(channel, message, crate::DeleteDecision::Remove, fx);
            } else if state.forget_ghost(channel, message) {
                fx.changes.insert(Change::Messages(channel));
            }
        });
    }
}

impl Core {
    /// Forgets every deleted message that was kept.
    pub fn forget_deleted(&self) {
        self.0.update(|state, fx| {
            let places = state.forget_ghosts();
            fx.changes.extend(places.into_iter().map(Change::Messages));
        });
    }
}

impl Inner {
    async fn transmit(
        self: &Arc<Self>,
        channel: Key,
        nonce: &str,
        outgoing: &Outgoing,
    ) -> Result<Message, SendFailure> {
        let rest = self.rest(channel.instance).map_err(|_| SendFailure::LoggedOut)?;
        let message = outgoing.build(channel.id, nonce);
        let sent = if outgoing.files.is_empty() {
            rest.send_message(channel.id, &message).await
        } else {
            let transfer = Transfer::default();
            let delivery = Delivery::Sending(transfer.clone());
            self.update(|state, fx| state.set_delivery(channel, nonce, delivery, fx));
            let inner = Arc::downgrade(self);
            let progress: Progress = Arc::new(move |sent, total| {
                if transfer.set(sent, total)
                    && let Some(inner) = inner.upgrade()
                    // Never waits: the next percent will do.
                    && inner.state.try_read().is_some_and(|s| s.shows(channel))
                {
                    inner.changes.send([Change::Messages(channel)], []);
                }
            });
            rest.send_files(channel.id, &message, &outgoing.files, Some(progress)).await
        };
        sent.map_err(|e| SendFailure::from(&e))
    }

    // ---- Read states ----

    pub(super) fn queue_ack(self: &Arc<Self>, channel: Key, message: Snowflake) {
        let mut acks = self.acks.lock();
        if let Some(held) = &mut acks.held {
            held.forget(channel);
        }
        let armed = !acks.waiting.is_empty();
        acks.waiting.insert(channel, message);
        if !armed {
            let inner = Arc::downgrade(self);
            self.rt.spawn(async move {
                tokio::time::sleep(ACK_DELAY).await;
                if let Some(inner) = inner.upgrade() {
                    inner.flush_acks().await;
                }
            });
        }
    }

    pub(super) async fn flush_acks(self: &Arc<Self>) {
        let waiting = std::mem::take(&mut self.acks.lock().waiting);
        let mut by_instance: HashMap<_, Vec<_>> = HashMap::new();
        for (channel, message) in waiting {
            by_instance.entry(channel.instance).or_default().push((channel.id, message));
        }
        for (instance, channels) in by_instance {
            let Ok(rest) = self.rest(instance) else { continue };
            if let Err((_, e)) = self.tell(instance, &rest, &channels).await {
                tracing::info!("read state not saved: {e}");
            }
        }
    }

    /// Whether an acknowledgment only repeats ours, possibly after we read more.
    pub(super) fn is_echo(&self, instance: InstanceId, ack: &MessageAck) -> bool {
        let (channel, message) = (Key::new(instance, ack.channel_id), ack.message_id);
        let mut acks = self.acks.lock();
        // Marked unread elsewhere, it comes back here too.
        if !ack.manual && acks.held.as_mut().is_some_and(|h| h.heard(channel, message, ack.mention_count)) {
            return true;
        }
        let Some(told) = acks.told.get_mut(&channel) else { return false };
        let echo = told.remove(&message);
        // Older ones were overtaken.
        told.retain(|m| *m > message);
        if told.is_empty() {
            acks.told.remove(&channel);
        }
        echo
    }
}

/// Codes of <https://discord.com/developers/docs/topics/opcodes-and-status-codes#json>.
mod code {
    pub const SLOW_MODE: u32 = 20016;
    pub const TOO_LARGE: u32 = 40005;
    pub const MISSING_ACCESS: u32 = 50001;
    pub const NOT_VERIFIED: u32 = 50009;
    pub const CANNOT_WRITE_TO_USER: u32 = 50007;
    pub const MISSING_PERMISSIONS: u32 = 50013;
}

impl From<&ClientError> for SendFailure {
    fn from(error: &ClientError) -> Self {
        let wait = |after: &Option<Duration>| after.map_or(0, |d| d.as_millis() as u64);
        match error {
            ClientError::Unauthorized | ClientError::Suspended => Self::LoggedOut,
            ClientError::Captcha => Self::Captcha,
            ClientError::RateLimited { retry_after } => Self::TooSoon { wait: wait(retry_after) },
            ClientError::File(_) => Self::File,
            ClientError::Api { status, error } => match error.code {
                code::SLOW_MODE => Self::TooSoon { wait: 0 },
                code::TOO_LARGE => Self::TooLarge,
                code::NOT_VERIFIED => Self::NotVerified,
                code::CANNOT_WRITE_TO_USER => Self::PrivateMessagesRefused,
                code::MISSING_ACCESS | code::MISSING_PERMISSIONS => Self::Forbidden,
                _ if *status == 413 => Self::TooLarge,
                _ if *status == 403 => Self::Forbidden,
                code => Self::Refused { code, message: error.message.clone() },
            },
            _ => Self::Network,
        }
    }
}

impl From<&ClientError> for LoadFailure {
    fn from(error: &ClientError) -> Self {
        match error {
            ClientError::Unauthorized | ClientError::Suspended => Self::LoggedOut,
            ClientError::Api { status: 403 | 404, .. } => Self::Forbidden,
            ClientError::Http(_) | ClientError::Timeout => Self::Network,
            _ => Self::Refused,
        }
    }
}
