//! Reading everything at once, with the time to change one's mind.

use super::{Core, Inner};
use crate::{Error, InstanceId, Key, Result, state::Reading};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::sync::oneshot;
use turbocord_client::Rest;
use turbocord_model::Snowflake;

/// More channels than this in one request are refused.
const BULK: usize = 100;

/// Everything was marked read, and no server knows yet.
pub(super) struct Held {
    channels: HashMap<Key, Reading>,
    /// Ends the wait when it is dropped.
    _wait: oneshot::Sender<()>,
}

impl Held {
    /// Read or marked unread meanwhile: that alone counts.
    pub fn forget(&mut self, channel: Key) {
        self.channels.remove(&channel);
    }

    /// Another device read a channel too. Returns whether it knows less than us.
    pub fn heard(&mut self, channel: Key, message: Snowflake, mentions: Option<u32>) -> bool {
        let Some(reading) = self.channels.get_mut(&channel) else { return false };
        if message >= reading.to {
            self.forget(channel);
            return false;
        }
        reading.former.last_message_id = message;
        reading.former.mention_count = mentions.unwrap_or(reading.former.mention_count);
        true
    }
}

impl Core {
    /// Marks everything read on every server that is connected, private conversations
    /// included. It shows at once, and servers are only told after `hold`: until then,
    /// [`Self::undo_read_everything`] costs nothing. Fails when one of them could not be
    /// told, and what it does not know is unread again.
    pub async fn read_everything(&self, hold: Duration) -> Result<()> {
        let inner = self.0.clone();
        self.run(async move {
            // The former time can no longer be undone.
            inner.release();
            let channels = inner.update(|state, fx| {
                let unread = state.unread_channels();
                state.read_many(unread, fx)
            });
            let (wait, ended) = oneshot::channel();
            inner.acks.lock().held = Some(Held { channels, _wait: wait });
            // Closing must not wait for this.
            let weak = Arc::downgrade(&inner);
            drop(inner);
            if tokio::time::timeout(hold, ended).await.is_ok() {
                return Ok(());
            }
            let Some(inner) = weak.upgrade() else { return Ok(()) };
            let held = inner.acks.lock().held.take();
            match held {
                Some(held) => inner.tell_everything(held.channels).await,
                None => Ok(()),
            }
        })
        .await?
    }

    /// Whether it was not too late.
    pub fn undo_read_everything(&self) -> bool {
        let Some(held) = self.0.acks.lock().held.take() else { return false };
        let read = self.0.update(|state, fx| state.unread_again(held.channels, fx));
        read.into_iter().for_each(|(channel, message)| self.0.queue_ack(channel, message));
        true
    }
}

impl Inner {
    /// Does not wait any longer to tell what was read.
    pub(super) fn release(self: &Arc<Self>) {
        let held = self.acks.lock().held.take();
        for (channel, reading) in held.into_iter().flat_map(|h| h.channels) {
            self.queue_ack(channel, reading.to);
        }
    }

    /// A server gave its whole state again, which knows nothing of what was read here.
    pub(super) fn read_again(self: &Arc<Self>, instance: InstanceId) {
        let mut acks = self.acks.lock();
        let Some(held) = &mut acks.held else { return };
        let known = held.channels.extract_if(|c, _| c.instance == instance).collect();
        drop(acks);
        let read = self.update(|state, fx| state.read_as_before(known, fx));
        if let Some(held) = &mut self.acks.lock().held {
            held.channels.extend(read);
        }
    }

    /// The user looks at these channels, up to their end: they stay read, whatever becomes
    /// of the others.
    pub(super) fn looked_at(self: &Arc<Self>, channels: &[Key]) {
        let mut acks = self.acks.lock();
        let Some(held) = &mut acks.held else { return };
        let seen: Vec<_> = channels.iter().filter_map(|c| Some((*c, held.channels.remove(c)?.to))).collect();
        drop(acks);
        seen.into_iter().for_each(|(channel, message)| self.queue_ack(channel, message));
    }

    async fn tell_everything(self: &Arc<Self>, mut channels: HashMap<Key, Reading>) -> Result<()> {
        let mut by_instance: HashMap<_, Vec<_>> = HashMap::new();
        for (channel, reading) in &channels {
            by_instance.entry(channel.instance).or_default().push((channel.id, reading.to));
        }
        let told = by_instance.into_iter().map(|(instance, read)| async move {
            let told = match self.rest(instance) {
                Ok(rest) => self.tell(instance, &rest, &read).await.map_err(|(known, e)| (known, e.into())),
                // The account was removed meanwhile.
                Err(Error::UnknownInstance) => Ok(()),
                Err(e) => Err((0, e)),
            };
            told.map_err(|(known, e)| {
                (read[known..].iter().map(|(c, _)| Key::new(instance, *c)).collect::<Vec<_>>(), e)
            })
        });
        // Together, for the slowest not to hold the others back.
        let mut outcome = Ok(());
        let mut untold = HashSet::new();
        for failure in futures::future::join_all(told).await.into_iter().filter_map(Result::err) {
            untold.extend(failure.0);
            outcome = Err(failure.1);
        }
        channels.retain(|channel, _| untold.contains(channel));
        self.update(|state, fx| state.unread_again(channels, fx));
        outcome
    }

    /// Tells a server up to where channels were read. When it fails, says how many of
    /// them it knows.
    pub(super) async fn tell(
        &self,
        instance: InstanceId,
        rest: &Rest,
        read: &[(Snowflake, Snowflake)],
    ) -> std::result::Result<(), (usize, turbocord_client::Error)> {
        for (i, chunk) in read.chunks(BULK).enumerate() {
            self.acks.lock().tell(instance, chunk);
            let told = match chunk {
                [(channel, message)] => rest.ack(*channel, *message).await,
                many => rest.ack_many(many).await,
            };
            if let Err(e) = told {
                // No confirmation will come.
                self.acks.lock().untold(instance, chunk);
                return Err((i * BULK, e));
            }
        }
        Ok(())
    }
}
