//! Messages: reading them back, and everything that posting one implies.

use crate::{
    app::{Access, Ctx, Tx},
    error::{Error, Limited, Result},
    hub::Audience,
    id::{iso, now_ms, parse_iso, random_id},
    media::{content_type, percent_encode},
    store::{self, RowExt, Sql, ToDb},
    voice::calls,
};
use anyhow::Context;
use rusqlite::Params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};
use turbocord_model::*;

pub const MAX_CONTENT: usize = 4000;
const MAX_POLL_HOURS: u64 = 32 * 24;

// ---- Reading --------------------------------------------------------------

struct Stored {
    message: Message,
    author: Snowflake,
    /// Shown as the author instead.
    webhook: Option<User>,
    mentions: Vec<Snowflake>,
    reference: Option<MessageReference>,
    snapshot: Option<Message>,
}

impl Ctx<'_> {
    /// Messages as `viewer` sees them. `filter` is a condition on `m`.
    pub fn messages(&self, viewer: Snowflake, filter: &str, params: impl Params) -> anyhow::Result<Vec<Message>> {
        self.load_messages(viewer, filter, params, true)
    }

    pub fn message(&self, viewer: Snowflake, channel: Snowflake, id: Snowflake) -> Result<Message> {
        self.messages(viewer, "m.id = ? AND m.channel_id = ?", [id.db(), channel.db()])?
            .pop()
            .ok_or(Error::UNKNOWN_MESSAGE)
    }

    fn load_messages(
        &self,
        viewer: Snowflake,
        filter: &str,
        params: impl Params,
        references: bool,
    ) -> anyhow::Result<Vec<Message>> {
        let sql = format!(
            "SELECT id, channel_id, author_id, kind, content, flags, edited_at, pinned_at IS NOT NULL,
                    mention_everyone, mentions, mention_roles, ref_kind, ref_message, ref_channel, ref_guild,
                    snapshot, poll, webhook_id, webhook_name, embeds,
                    (SELECT avatar FROM webhooks WHERE id = m.webhook_id), stickers
             FROM messages m WHERE {filter}"
        );
        let rows = self.all(&sql, params, |r| {
            let id = r.id(0)?;
            let reference = match r.get(11)? {
                Some(kind) => Some(MessageReference {
                    kind,
                    message_id: r.opt_id(12)?,
                    channel_id: r.opt_id(13)?,
                    guild_id: r.opt_id(14)?,
                }),
                None => None,
            };
            let webhook = match r.opt_id(17)? {
                Some(id) => Some(User {
                    id,
                    username: r.get::<_, Option<String>>(18)?.unwrap_or_default(),
                    discriminator: Some("0000".into()),
                    avatar: r.get(20)?,
                    bot: true,
                    ..Default::default()
                }),
                None => None,
            };
            Ok(Stored {
                message: Message {
                    id,
                    channel_id: r.id(1)?,
                    kind: MessageKind::from_code(r.get(3)?),
                    content: r.get(4)?,
                    flags: MessageFlags::from_bits_retain(r.uint(5)?),
                    timestamp: iso(id.timestamp_ms()),
                    edited_timestamp: r.date(6)?,
                    pinned: r.get(7)?,
                    mention_everyone: r.get(8)?,
                    mention_roles: r.json(10)?.unwrap_or_default(),
                    poll: r.json(16)?,
                    embeds: r.json(19)?.unwrap_or_default(),
                    sticker_items: r.json(21)?.unwrap_or_default(),
                    webhook_id: webhook.as_ref().map(|w| w.id),
                    ..Default::default()
                },
                webhook,
                author: r.id(2)?,
                mentions: r.json(9)?.unwrap_or_default(),
                reference,
                snapshot: r.json(15)?,
            })
        })?;
        let mut users: HashMap<Snowflake, User> = HashMap::new();
        let mut user = |id| -> anyhow::Result<Option<User>> {
            if let Some(u) = users.get(&id) {
                return Ok(Some(u.clone()));
            }
            let found = store::user(self, id)?;
            users.extend(found.clone().map(|u| (id, u)));
            Ok(found)
        };
        rows.into_iter()
            .map(|stored| {
                let Stored { mut message, author, webhook, mentions, reference, snapshot } = stored;
                message.author = match webhook {
                    Some(webhook) => webhook,
                    None => user(author)?.context("message without an author")?,
                };
                message.mentions =
                    mentions.into_iter().filter_map(|u| user(u).transpose()).collect::<Result<_, _>>()?;
                message.attachments = self.attachments(message.id)?;
                message.reactions = self.reactions(message.id, viewer)?;
                if message.kind == MessageKind::Call {
                    message.call = calls::told(self, message.id)?;
                }
                if let Some(poll) = &mut message.poll {
                    poll.results = Some(self.poll_results(message.id, viewer, poll)?);
                }
                if message.flags.contains(MessageFlags::HAS_THREAD) {
                    message.thread = store::channel(self, message.id)?.map(Box::new);
                }
                if let Some(mut copy) = snapshot {
                    copy.attachments = std::mem::take(&mut message.attachments);
                    message.message_snapshots = vec![MessageSnapshot { message: Box::new(copy) }];
                } else if references
                    && let Some(MessageReference { message_id: Some(id), channel_id: Some(from), .. }) = &reference
                {
                    let filter = "m.id = ? AND m.channel_id = ?";
                    let found = self.load_messages(viewer, filter, [id.db(), from.db()], false)?.pop();
                    message.referenced_message = found.map(Box::new);
                }
                message.message_reference = reference;
                Ok(message)
            })
            .collect()
    }

    fn attachments(&self, message: Snowflake) -> anyhow::Result<Vec<Attachment>> {
        let sql = "SELECT id, channel_id, filename, content_type, size, width, height, description, duration, waveform
                   FROM attachments WHERE message_id = ? ORDER BY position";
        Ok(self.all(sql, [message.db()], |r| {
            let (id, channel, filename) = (r.id(0)?, r.id(1)?, r.get::<_, String>(2)?);
            let url = format!("{}/attachments/{channel}/{id}/{}", self.app.urls.http, percent_encode(&filename));
            Ok(Attachment {
                id,
                filename,
                content_type: r.get(3)?,
                size: r.uint(4)?,
                proxy_url: url.clone(),
                url,
                width: r.get(5)?,
                height: r.get(6)?,
                description: r.get(7)?,
                duration_secs: r.get(8)?,
                waveform: r.get(9)?,
            })
        })?)
    }

    fn reactions(&self, message: Snowflake, viewer: Snowflake) -> anyhow::Result<Vec<Reaction>> {
        let sql = "SELECT emoji, emoji_name, animated, count(*), max(user_id = ?2) FROM reactions
                   WHERE message_id = ?1 GROUP BY emoji ORDER BY min(created_at)";
        Ok(self.all(sql, [message.db(), viewer.db()], |r| {
            Ok(Reaction {
                emoji: stored_emoji(&r.get::<_, String>(0)?, r.get(1)?, r.get(2)?),
                count: r.get(3)?,
                me: r.get(4)?,
                ..Default::default()
            })
        })?)
    }

    fn poll_results(&self, message: Snowflake, viewer: Snowflake, poll: &Poll) -> anyhow::Result<PollResults> {
        let sql =
            "SELECT answer_id, count(*), max(user_id = ?2) FROM poll_votes WHERE message_id = ?1 GROUP BY answer_id";
        let answer_counts = self.all(sql, [message.db(), viewer.db()], |r| {
            Ok(PollAnswerCount { id: r.get(0)?, count: r.get(1)?, me_voted: r.get(2)? })
        })?;
        Ok(PollResults { is_finalized: poll_ended(poll), answer_counts })
    }

    /// The names of the files attached to some messages, to be given to
    /// [`Tx::release`] once these are deleted. `filter` is a condition on `m`.
    pub fn blobs(&self, filter: &str, params: impl Params) -> anyhow::Result<Vec<String>> {
        let sql =
            format!("SELECT DISTINCT a.blob FROM attachments a JOIN messages m ON m.id = a.message_id WHERE {filter}");
        Ok(self.all(&sql, params, |r| r.get(0))?)
    }
}

pub fn poll_ended(poll: &Poll) -> bool {
    poll.expiry.as_deref().and_then(parse_iso).is_some_and(|t| t <= now_ms())
}

/// Reactions store the identifier of a custom emoji, or a Unicode emoji itself.
pub fn stored_emoji(key: &str, name: String, animated: bool) -> Emoji {
    Emoji { id: key.parse().ok(), name: Some(name), animated, ..Default::default() }
}

/// What `MESSAGE_UPDATE` carries: everything but what depends on the viewer.
pub fn update_payload(message: &Message, guild: Option<Snowflake>) -> Result<Value> {
    let mut value = serde_json::to_value(message)?;
    if let Some(o) = value.as_object_mut() {
        for key in ["reactions", "poll", "referenced_message"] {
            o.remove(key);
        }
        if let Some(guild) = guild {
            o.insert("guild_id".into(), json!(guild));
        }
    }
    Ok(value)
}

// ---- Posting --------------------------------------------------------------

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct AllowedMentions {
    parse: Vec<String>,
    users: Vec<Snowflake>,
    roles: Vec<Snowflake>,
    replied_user: Option<bool>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct NewAttachment {
    pub uploaded_filename: Option<String>,
    pub filename: Option<String>,
    pub description: Option<String>,
    pub duration_secs: Option<f64>,
    pub waveform: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct NewPoll {
    question: PollMedia,
    answers: Vec<PollAnswer>,
    /// Hours.
    duration: Option<u64>,
    allow_multiselect: bool,
}

#[derive(Default)]
pub struct Draft {
    /// Imposed on the first message of a forum post, which shares its thread's.
    pub id: Option<Snowflake>,
    pub kind: MessageKind,
    /// Who is in the call it announces.
    pub call: Option<Vec<Snowflake>>,
    pub content: String,
    pub nonce: Option<String>,
    pub flags: MessageFlags,
    pub reference: Option<MessageReference>,
    pub allowed_mentions: Option<AllowedMentions>,
    pub attachments: Vec<NewAttachment>,
    pub poll: Option<NewPoll>,
    /// Users a system message is about.
    pub about: Vec<Snowflake>,
    /// The webhook writing on behalf of the author, and the name it takes.
    pub webhook: Option<(Snowflake, String)>,
    pub embeds: Vec<Embed>,
    pub stickers: Vec<Snowflake>,
}

/// Who and what a text refers to, once permissions are taken into account.
#[derive(Default)]
struct Mentions {
    users: Vec<Snowflake>,
    roles: Vec<Snowflake>,
    everyone: bool,
}

fn find_mentions(content: &str) -> (BTreeSet<Snowflake>, BTreeSet<Snowflake>) {
    let (mut users, mut roles) = (BTreeSet::new(), BTreeSet::new());
    for part in content.split("<@").skip(1) {
        let Some((inside, _)) = part.split_once('>') else { continue };
        let (set, id) = match inside.strip_prefix('&') {
            Some(id) => (&mut roles, id),
            None => (&mut users, inside.trim_start_matches('!')),
        };
        set.extend(id.parse::<Snowflake>().ok());
    }
    (users, roles)
}

impl Ctx<'_> {
    fn resolve_mentions(&self, access: &Access, content: &str, allowed: Option<&AllowedMentions>) -> Mentions {
        let (mut users, mut roles) = find_mentions(content);
        let parses = |kind: &str| allowed.is_none_or(|a| a.parse.iter().any(|p| p == kind));
        if let Some(a) = allowed {
            users.retain(|u| parses("users") || a.users.contains(u));
            roles.retain(|r| parses("roles") || a.roles.contains(r));
        }
        let Some(guild) = &access.guild else {
            users.retain(|u| access.people.contains(u));
            return Mentions { users: users.into_iter().collect(), ..Default::default() };
        };
        let loud = access.can(Permissions::MENTION_EVERYONE);
        users.retain(|u| guild.members.contains_key(u));
        roles.retain(|r| *r != guild.id && guild.roles.iter().any(|g| g.id == *r && (loud || g.mentionable)));
        let everyone = loud && parses("everyone") && (content.contains("@everyone") || content.contains("@here"));
        Mentions { users: users.into_iter().collect(), roles: roles.into_iter().collect(), everyone }
    }

    /// Whom a new message is for: their unread counter goes up.
    fn notified(&self, author: Option<Snowflake>, access: &Access, mentions: &Mentions) -> Vec<Snowflake> {
        let Some(guild) = &access.guild else {
            return access.people.iter().copied().filter(|u| Some(*u) != author).collect();
        };
        let named = |id: &Snowflake, roles: &[Snowflake]| {
            mentions.everyone || mentions.users.contains(id) || mentions.roles.iter().any(|r| roles.contains(r))
        };
        let anchor = access.anchor();
        let private = access.channel.kind == ChannelKind::PrivateThread;
        guild
            .members
            .iter()
            .filter(|(id, m)| Some(**id) != author && named(id, &m.roles) && (!private || access.people.contains(id)))
            .map(|(id, _)| *id)
            .filter(|id| guild.channel_permissions(*id, anchor).contains(Permissions::VIEW_CHANNEL))
            .collect()
    }

    /// Refuses the messages of an account too recent for the level the guild asks
    /// for. Whoever was given a role is trusted.
    pub fn check_verified(&self, user: Snowflake, access: &Access) -> Result<()> {
        const MINUTE: u64 = 60_000;
        let Some(guild) = &access.guild else { return Ok(()) };
        if user == guild.owner || guild.members.get(&user).is_none_or(|m| !m.roles.is_empty()) {
            return Ok(());
        }
        let sql = "SELECT g.verification, m.joined_at FROM guilds g JOIN members m ON m.guild_id = g.id
                   WHERE g.id = ? AND m.user_id = ?";
        let known = self.one(sql, [guild.id.db(), user.db()], |r| Ok((r.get::<_, u8>(0)?, r.uint(1)?)))?;
        let Some((level, joined)) = known else { return Ok(()) };
        let age = |since: u64| now_ms().saturating_sub(since);
        let too_recent = level >= 2 && age(user.timestamp_ms()) < 5 * MINUTE || level >= 3 && age(joined) < 10 * MINUTE;
        if too_recent { Err(Error::NOT_VERIFIED) } else { Ok(()) }
    }
}

fn read_poll(new: NewPoll) -> Result<Poll> {
    let invalid = |field: &str, message: &str| Err(Error::field(format!("poll.{field}"), "INVALID_POLL", message));
    let clean = |t: Option<String>| t.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    let Some(question) = clean(new.question.text).filter(|q| q.chars().count() <= 300) else {
        return invalid("question", "Must be between 1 and 300 characters in length.");
    };
    let mut answers = Vec::new();
    for (i, a) in new.answers.into_iter().enumerate() {
        let Some(text) = clean(a.poll_media.text).filter(|t| t.chars().count() <= 55) else {
            return invalid("answers", "Must be between 1 and 55 characters in length.");
        };
        let emoji = a.poll_media.emoji.filter(|e| e.name.as_ref().is_none_or(|n| n.len() <= 64));
        answers.push(PollAnswer { answer_id: i as u32 + 1, poll_media: PollMedia { text: Some(text), emoji } });
    }
    if !(1..=10).contains(&answers.len()) {
        return invalid("answers", "Must be between 1 and 10 in length.");
    }
    let hours = new.duration.unwrap_or(24).clamp(1, MAX_POLL_HOURS);
    Ok(Poll {
        question: PollMedia { text: Some(question), emoji: None },
        answers,
        expiry: Some(iso(now_ms() + hours * 3_600_000)),
        allow_multiselect: new.allow_multiselect,
        results: None,
    })
}

fn json_list(ids: &[Snowflake]) -> Result<Option<String>> {
    Ok(if ids.is_empty() { None } else { Some(serde_json::to_string(ids)?) })
}

impl Tx<'_> {
    /// Refuses a message sent too soon in a channel in slow mode, or a post opened too
    /// soon in such a forum. Remembers the others.
    pub fn check_slowmode(&self, user: Snowflake, access: &Access) -> Result<()> {
        let period = u64::from(access.channel.rate_limit_per_user) * 1000;
        if period == 0 || access.can(Permissions::MANAGE_MESSAGES) || access.can(Permissions::MANAGE_CHANNELS) {
            return Ok(());
        }
        let (now, key) = (now_ms(), [access.channel.id.db(), user.db()]);
        let sql = "SELECT at FROM last_posts WHERE channel_id = ? AND user_id = ?";
        let next = self.one(sql, key, |r| r.uint(0))?.map_or(0, |last| last + period);
        match next.checked_sub(now).filter(|ms| *ms > 0) {
            None => {
                let sql = "INSERT OR REPLACE INTO last_posts (channel_id, user_id, at) VALUES (?, ?, ?)";
                self.run(sql, [key[0], key[1], now.db()])?;
                Ok(())
            }
            Some(ms) => {
                let after = Duration::from_millis(ms);
                Err(Error::RateLimited(Limited { after, global: false, limit: 1, code: 20016 }))
            }
        }
    }

    /// Posts a message in a channel where the caller checked that `author` may.
    pub fn post(&mut self, author: Snowflake, access: &Access, draft: Draft) -> Result<Message> {
        let channel = &access.channel;
        let guild_id = channel.guild_id;
        let content = draft.content.trim();
        if content.chars().count() > MAX_CONTENT {
            let message = format!("Must be {MAX_CONTENT} or fewer in length.");
            return Err(Error::field("content", "BASE_TYPE_MAX_LENGTH", message));
        }
        let id = draft.id.unwrap_or_else(|| self.app.ids.next());
        let mut mentions = self.resolve_mentions(access, content, draft.allowed_mentions.as_ref());
        mentions.users.extend(draft.about);

        let mut snapshot = None;
        let mut forwarded = None;
        let reference = match draft.reference {
            Some(MessageReference { kind: 1, message_id: Some(source), channel_id: Some(from), .. }) => {
                let access = self.access_with(author, from, Permissions::READ_MESSAGE_HISTORY)?;
                let m = self.message(author, from, source)?;
                // Forwarding a forward passes the original on.
                let inner = m.message_snapshots.into_iter().next().map(|s| *s.message);
                let original = inner.unwrap_or(Message {
                    content: m.content,
                    timestamp: m.timestamp,
                    edited_timestamp: m.edited_timestamp,
                    kind: m.kind,
                    flags: m.flags - MessageFlags::HAS_THREAD,
                    embeds: m.embeds,
                    sticker_items: m.sticker_items,
                    ..Default::default()
                });
                snapshot = Some(serde_json::to_string(&Message { attachments: Vec::new(), ..original })?);
                forwarded = Some(source);
                let guild_id = access.channel.guild_id;
                Some(MessageReference { kind: 1, message_id: Some(source), channel_id: Some(from), guild_id })
            }
            Some(MessageReference { message_id, channel_id, .. }) => {
                let from = channel_id.unwrap_or(channel.id);
                if draft.kind == MessageKind::Reply {
                    let target = message_id.filter(|_| from == channel.id).ok_or(Error::UNKNOWN_MESSAGE)?;
                    // Nobody is behind the messages of a webhook.
                    let sql =
                        "SELECT iif(webhook_id IS NULL, author_id, 0) FROM messages WHERE id = ? AND channel_id = ?";
                    let replied =
                        self.one(sql, [target.db(), from.db()], |r| r.id(0))?.ok_or(Error::UNKNOWN_MESSAGE)?;
                    let ping = draft.allowed_mentions.as_ref().and_then(|a| a.replied_user).unwrap_or(true);
                    let here = match &access.guild {
                        Some(guild) => guild.members.contains_key(&replied),
                        None => access.people.contains(&replied),
                    };
                    if ping && here && !mentions.users.contains(&replied) {
                        mentions.users.push(replied);
                    }
                }
                Some(MessageReference { kind: 0, message_id, channel_id: Some(from), guild_id })
            }
            None => None,
        };
        let poll = draft.poll.map(read_poll).transpose()?.map(|p| serde_json::to_string(&p)).transpose()?;
        if content.is_empty()
            && draft.attachments.is_empty()
            && poll.is_none()
            && snapshot.is_none()
            && draft.embeds.is_empty()
            && draft.stickers.is_empty()
            && matches!(draft.kind, MessageKind::Default | MessageKind::Reply)
        {
            return Err(Error::EMPTY_MESSAGE);
        }

        let stickers = self.find_stickers(author, access, &draft.stickers)?;

        self.prepare_cached(
            "INSERT INTO messages (id, channel_id, author_id, kind, content, flags, mention_everyone, mentions,
                                   mention_roles, ref_kind, ref_message, ref_channel, ref_guild, snapshot, poll,
                                   webhook_id, webhook_name, embeds, stickers)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?
        .execute(rusqlite::params![
            id.db(),
            channel.id.db(),
            author.db(),
            draft.kind.code(),
            content,
            draft.flags.bits().db(),
            mentions.everyone,
            json_list(&mentions.users)?,
            json_list(&mentions.roles)?,
            reference.as_ref().map(|r| r.kind),
            reference.as_ref().and_then(|r| r.message_id).map(ToDb::db),
            reference.as_ref().and_then(|r| r.channel_id).map(ToDb::db),
            reference.as_ref().and_then(|r| r.guild_id).map(ToDb::db),
            snapshot,
            poll,
            draft.webhook.as_ref().map(|(id, _)| id.db()),
            draft.webhook.as_ref().map(|(_, name)| name),
            (!draft.embeds.is_empty()).then(|| serde_json::to_string(&draft.embeds)).transpose()?,
            (!stickers.is_empty()).then(|| serde_json::to_string(&stickers)).transpose()?,
        ])?;
        if let Some(people) = draft.call {
            let sql = "INSERT INTO calls (message_id, people) VALUES (?, ?)";
            self.run(sql, (id.db(), serde_json::to_string(&people)?))?;
        }
        for (i, attachment) in draft.attachments.into_iter().take(10).enumerate() {
            self.attach(author, channel.id, id, i, attachment)?;
        }
        if let Some(source) = forwarded {
            // A copy of its own for each message, all sharing the same file.
            let files = self.all("SELECT id FROM attachments WHERE message_id = ?", [source.db()], |r| r.id(0))?;
            if !files.is_empty() {
                access.require(Permissions::ATTACH_FILES)?;
            }
            for blob in files {
                self.run(
                    "INSERT INTO attachments SELECT ?1, ?2, ?3, ?4, position, blob, filename, content_type, size, width,
                            height, description, duration, waveform FROM attachments WHERE id = ?5",
                    [random_id().db(), id.db(), channel.id.db(), author.db(), blob.db()],
                )?;
            }
        }
        let person = draft.webhook.is_none().then_some(author);
        self.after_post(person, access, id, &mentions)?;

        let mut message = self.message(author, channel.id, id)?;
        message.nonce = draft.nonce;
        let mut event = message.clone();
        event.guild_id = guild_id;
        if let Some(guild) = guild_id.filter(|_| person.is_some()) {
            event.member = store::member(self, guild, author)?.map(|m| Member { user: None, ..m });
        }
        self.emit(access.audience(), "MESSAGE_CREATE", &event)?;
        Ok(message)
    }

    /// The stickers as a message keeps them: those of the guilds the author is in.
    fn find_stickers(&self, author: Snowflake, access: &Access, ids: &[Snowflake]) -> Result<Vec<Sticker>> {
        if ids.len() > 3 {
            return Err(Error::field("sticker_ids", "BASE_TYPE_MAX_LENGTH", "Must be 3 or fewer in length."));
        }
        let mut found = Vec::with_capacity(ids.len());
        for id in ids {
            let sql = "SELECT s.name, s.format, s.guild_id FROM stickers s JOIN members m ON m.guild_id = s.guild_id
                       WHERE s.id = ? AND m.user_id = ?";
            let (name, format, home) = self
                .one(sql, [id.db(), author.db()], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.id(2)?)))?
                .ok_or(Error::CANNOT_SEND_STICKER)?;
            if access.channel.guild_id != Some(home) {
                access.require(Permissions::USE_EXTERNAL_STICKERS)?;
            }
            found.push(Sticker { id: *id, name, format_type: StickerFormat::from_code(format), ..Default::default() });
        }
        Ok(found)
    }

    /// Turns a finished upload of the author into an attachment.
    fn attach(
        &self,
        author: Snowflake,
        channel: Snowflake,
        message: Snowflake,
        i: usize,
        a: NewAttachment,
    ) -> Result<()> {
        let unknown = || Error::field(format!("attachments.{i}"), "UPLOAD_UNKNOWN", "This file was not received.");
        let blob = a.uploaded_filename.ok_or_else(unknown)?;
        let (filename, size, width, height) = self
            .one(
                "DELETE FROM uploads WHERE blob = ? AND user_id = ? AND stored = 1
                 RETURNING filename, size, width, height",
                (&blob, author.db()),
                |r| Ok((r.get::<_, String>(0)?, r.uint(1)?, r.get::<_, Option<u32>>(2)?, r.get::<_, Option<u32>>(3)?)),
            )?
            .ok_or_else(unknown)?;
        let filename = a.filename.map_or(filename, |f| crate::media::clean_filename(&f));
        self.prepare_cached(
            "INSERT INTO attachments (id, message_id, channel_id, user_id, position, blob, filename, content_type,
                                      size, width, height, description, duration, waveform)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?
        .execute(rusqlite::params![
            random_id().db(),
            message.db(),
            channel.db(),
            author.db(),
            i as i64,
            blob,
            filename,
            content_type(&filename),
            size.db(),
            width,
            height,
            a.description.map(|d| d.chars().take(1024).collect::<String>()),
            a.duration_secs.filter(|d| d.is_finite() && *d >= 0.0),
            a.waveform.filter(|w| w.len() <= 400),
        ])?;
        Ok(())
    }

    /// Unread counters, and the conversations and threads a message revives.
    fn after_post(
        &mut self,
        author: Option<Snowflake>,
        access: &Access,
        id: Snowflake,
        mentions: &Mentions,
    ) -> Result<()> {
        let channel = &access.channel;
        self.run(
            "UPDATE channels SET last_message_id = ?1, message_count = message_count + (id <> ?1) WHERE id = ?2",
            [id.db(), channel.id.db()],
        )?;
        if let Some(author) = author {
            self.run(
                "INSERT INTO read_states (user_id, channel_id, last_message_id) VALUES (?, ?, ?)
                 ON CONFLICT DO UPDATE SET last_message_id = excluded.last_message_id, mention_count = 0",
                [author.db(), channel.id.db(), id.db()],
            )?;
        }
        for user in self.notified(author, access, mentions) {
            // Nobody is called by those they blocked or ignore.
            self.run(
                "INSERT INTO read_states (user_id, channel_id, last_message_id, mention_count)
                 SELECT ?1, ?2, 0, 1 WHERE NOT EXISTS
                 (SELECT 1 FROM relationships WHERE user_id = ?1 AND other_id = ?3 AND (ignored OR kind = 2))
                 ON CONFLICT DO UPDATE SET mention_count = mention_count + 1",
                [user.db(), channel.id.db(), author.unwrap_or_default().db()],
            )?;
        }
        if access.guild.is_none() {
            let sql = "UPDATE recipients SET closed = 0 WHERE channel_id = ? AND closed = 1 RETURNING user_id";
            for user in self.all(sql, [channel.id.db()], |r| r.id(0))? {
                let channel = self.conversation(channel.id, user)?;
                self.emit(Audience::user(user), "CHANNEL_CREATE", &channel)?;
            }
        }
        if channel.kind.is_thread() {
            if let Some(author) = author
                && self.join_thread(channel.id, author)?
            {
                self.thread_members_changed(access, &[author], &[])?;
            }
            if channel.thread_metadata.as_ref().is_some_and(|m| m.archived) {
                let sql = "UPDATE channels SET archived = 0, archive_changed = ? WHERE id = ?";
                self.run(sql, [now_ms().db(), channel.id.db()])?;
                self.emit(access.audience(), "THREAD_UPDATE", &store::channel(self, channel.id)?)?;
            }
        }
        Ok(())
    }

    /// Returns whether the user was not in the thread yet.
    pub fn join_thread(&self, thread: Snowflake, user: Snowflake) -> Result<bool> {
        let sql = "INSERT OR IGNORE INTO thread_members (channel_id, user_id, joined_at) VALUES (?, ?, ?)";
        Ok(self.run(sql, [thread.db(), user.db(), now_ms().db()])? > 0)
    }

    /// Tells who came into a thread, or left it.
    pub fn thread_members_changed(
        &mut self,
        access: &Access,
        added: &[Snowflake],
        removed: &[Snowflake],
    ) -> Result<()> {
        let thread = store::channel(self, access.channel.id)?.ok_or(Error::UNKNOWN_CHANNEL)?;
        let joined = |user: &Snowflake| ThreadMember {
            id: Some(thread.id),
            user_id: Some(*user),
            join_timestamp: Some(iso(now_ms())),
            ..Default::default()
        };
        let event = gateway::ThreadMembersUpdate {
            id: thread.id,
            guild_id: thread.guild_id.unwrap_or_default(),
            member_count: thread.member_count,
            added_members: added.iter().map(joined).collect(),
            removed_member_ids: removed.to_vec(),
        };
        self.emit(access.audience(), "THREAD_MEMBERS_UPDATE", &event)
    }

    /// Changes the text of a message, without notifying anyone again.
    pub fn edit_content(
        &self,
        access: &Access,
        id: Snowflake,
        content: &str,
        allowed: Option<&AllowedMentions>,
    ) -> Result<()> {
        let content = content.trim();
        if content.chars().count() > MAX_CONTENT {
            let message = format!("Must be {MAX_CONTENT} or fewer in length.");
            return Err(Error::field("content", "BASE_TYPE_MAX_LENGTH", message));
        }
        let mentions = self.resolve_mentions(access, content, allowed);
        self.run(
            "UPDATE messages SET content = ?, edited_at = ?, mention_everyone = ?, mentions = ?, mention_roles = ?
             WHERE id = ?",
            (
                content,
                now_ms().db(),
                mentions.everyone,
                json_list(&mentions.users)?,
                json_list(&mentions.roles)?,
                id.db(),
            ),
        )?;
        Ok(())
    }

    /// Announces a change to a message and returns it as `viewer` sees it.
    pub fn updated(&mut self, viewer: Snowflake, access: &Access, id: Snowflake) -> Result<Message> {
        let message = self.message(viewer, access.channel.id, id)?;
        self.emit(access.audience(), "MESSAGE_UPDATE", &update_payload(&message, access.channel.guild_id)?)?;
        Ok(message)
    }

    /// Deletes the files that no remaining attachment uses.
    pub fn release(&mut self, mut blobs: Vec<String>) -> Result<()> {
        let mut unused = Vec::new();
        for blob in blobs.drain(..) {
            if !self.exists("SELECT 1 FROM attachments WHERE blob = ?", [&blob])? {
                unused.push(blob);
            }
        }
        self.delete_blobs(unused);
        Ok(())
    }
}

impl Ctx<'_> {
    /// A direct or group conversation as one of its members sees it.
    pub fn conversation(&self, id: Snowflake, viewer: Snowflake) -> Result<Channel> {
        let mut channel = store::channel(self, id)?.ok_or(Error::UNKNOWN_CHANNEL)?;
        let mut people = store::recipients(self, id)?;
        people.retain(|u| *u != viewer);
        channel.recipients = store::users(self, &people)?;
        channel.nicks = store::nicks(self, id)?;
        Ok(channel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_are_found_in_text() {
        let (users, roles) = find_mentions("<@1> hi <@!2>, <@&3> <@x> <@4 and <@1>");
        assert_eq!(users.into_iter().map(|u| u.0).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(roles.into_iter().map(|u| u.0).collect::<Vec<_>>(), [3]);
    }

    #[test]
    fn polls_are_checked() {
        let poll = |question: &str, answers: &[&str]| {
            let answers = answers.iter().map(|a| json!({"poll_media": {"text": a}})).collect::<Vec<_>>();
            read_poll(serde_json::from_value(json!({"question": {"text": question}, "answers": answers})).unwrap())
        };
        let p = poll("Lunch?", &["yes", "no"]).unwrap();
        assert_eq!(p.answers.iter().map(|a| a.answer_id).collect::<Vec<_>>(), [1, 2]);
        assert!(!poll_ended(&p));
        assert!(poll(" ", &["yes"]).is_err());
        assert!(poll("Lunch?", &[]).is_err());
    }
}
