use turbocord_model::{Event, InstanceId, Key, Message};

/// What becomes of a deleted message.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DeleteDecision {
    #[default]
    Remove,
    /// Stays on screen, marked as deleted, in memory only.
    Keep,
}

/// Where plugins come in. Called synchronously from the network side, without
/// any lock held: must return fast.
pub trait Hooks: Send + Sync {
    /// Changes what is about to be sent.
    fn before_send(&self, _channel: Key, content: String) -> String {
        content
    }

    /// Every event, the guilds of [`Event::Ready`] excepted: the state has them.
    fn on_event(&self, _instance: InstanceId, _event: &Event) {}

    fn on_delete(&self, _message: &Message, _channel: Key) -> DeleteDecision {
        DeleteDecision::Remove
    }

    /// Whether to remember the former text of an edited message.
    fn on_edit(&self, _before: &Message, _channel: Key) -> bool {
        false
    }

    /// Whether `on_delete` and `on_edit` matter in channels that are not open
    /// either, at the cost of remembering the last messages received.
    fn wants_recent_messages(&self) -> bool {
        false
    }
}

/// An application without plugins.
pub struct NoHooks;
impl Hooks for NoHooks {}
