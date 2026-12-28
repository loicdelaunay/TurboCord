//! What tells the interface to look at the state again.

use crate::{InstanceId, Key, state::Notification};
use parking_lot::Mutex;
use std::{collections::HashSet, sync::Arc};
use tokio::sync::Notify;
use turbocord_client::Choice;
use turbocord_model::Snowflake;

/// A part of the state that changed. Only sent for what is displayed, except
/// for what the guild rail, the tray and the notifications need.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Change {
    /// Added, removed, renamed or reordered.
    Instances,
    Connection(InstanceId),
    /// The guild rail: its entries or their order.
    Guilds,
    /// Name, roles, emojis or permissions of a guild.
    Guild(Key),
    /// The channel tree of a guild.
    Channels(Key),
    /// The list of private conversations.
    PrivateChannels,
    Messages(Key),
    /// The badge of a guild or a channel.
    Unread(Key),
    Typing(Key),
    /// The displayed member list of a guild.
    Members(Key),
    /// Status or activity of someone displayed.
    Presence,
    Relationships,
    Settings,
    Tabs,
    /// The keyring stopped or started working.
    Secrets,
}

/// Something that happens once, as opposed to a state to look at.
#[derive(Clone, PartialEq, Debug)]
pub enum Notice {
    /// To show to the user, the decision being already made.
    Notify(Notification),
    /// The instance refused the token: the user has to log in again.
    LoginExpired(InstanceId),
    /// Something the user must do on the official site first.
    ActionRequired(InstanceId, String),
    /// Suggestions for the option of a command being typed.
    Autocomplete { instance: InstanceId, nonce: Option<String>, choices: Vec<Choice> },
    /// An application wants a form filled, see [`crate::Core::submit_form`].
    Form(Box<Form>),
    /// An application did not answer.
    InteractionFailed { instance: InstanceId, nonce: Option<String> },
    /// Settings could not be written on the disk.
    SaveFailed,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Form {
    pub channel: Key,
    pub id: Snowflake,
    pub application: Snowflake,
    pub custom_id: String,
    pub title: String,
    /// As described by Discord's documentation of components.
    pub components: serde_json::Value,
}

/// Everything that changed since the last one was taken.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Changes {
    pub set: HashSet<Change>,
    pub notices: Vec<Notice>,
}

/// Notices kept while nobody reads them; the oldest go first.
const MAX_NOTICES: usize = 64;

#[derive(Default)]
struct Shared {
    pending: Mutex<Changes>,
    wake: Notify,
    closed: std::sync::atomic::AtomicBool,
}

pub(crate) struct Sender(Arc<Shared>);

/// Usable from any executor. However fast the state changes, it accumulates
/// into a single batch until that batch is taken.
pub struct ChangeReceiver(Arc<Shared>);

pub(crate) fn channel() -> (Sender, ChangeReceiver) {
    let shared = Arc::<Shared>::default();
    (Sender(shared.clone()), ChangeReceiver(shared))
}

impl Sender {
    pub fn send(&self, changes: impl IntoIterator<Item = Change>, notices: impl IntoIterator<Item = Notice>) {
        let mut pending = self.0.pending.lock();
        let before = (pending.set.len(), pending.notices.len());
        pending.set.extend(changes);
        pending.notices.extend(notices);
        let excess = pending.notices.len().saturating_sub(MAX_NOTICES);
        pending.notices.drain(..excess);
        // Already awake, or about to be, when there was something.
        let wake = before == (0, 0) && !(pending.set.is_empty() && pending.notices.is_empty());
        drop(pending);
        if wake {
            self.0.wake.notify_one();
        }
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.0.closed.store(true, std::sync::atomic::Ordering::Release);
        self.0.wake.notify_one();
    }
}

impl ChangeReceiver {
    /// Waits for something to change. `None` once the core is gone.
    pub async fn recv(&mut self) -> Option<Changes> {
        loop {
            if let Some(changes) = self.try_recv() {
                return Some(changes);
            }
            if self.0.closed.load(std::sync::atomic::Ordering::Acquire) {
                return None;
            }
            self.0.wake.notified().await;
        }
    }

    pub fn try_recv(&mut self) -> Option<Changes> {
        let mut pending = self.0.pending.lock();
        (!pending.set.is_empty() || !pending.notices.is_empty()).then(|| std::mem::take(&mut *pending))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{FutureExt, future::poll_immediate};

    #[tokio::test]
    async fn a_flood_makes_one_batch() {
        let (sender, mut receiver) = channel();
        assert!(poll_immediate(receiver.recv()).await.is_none());
        for _ in 0..1000 {
            sender.send([Change::Presence, Change::Tabs], []);
        }
        assert_eq!(receiver.recv().await.unwrap().set.len(), 2);
        assert!(receiver.recv().now_or_never().is_none());
        sender.send([], []);
        assert!(receiver.recv().now_or_never().is_none(), "nothing changed");
        drop(sender);
        assert!(receiver.recv().await.is_none());
    }
}
