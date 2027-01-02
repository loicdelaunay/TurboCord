//! What tells the interface to look at the state again.

use crate::{
    InstanceId, Key,
    state::{CallEnd, Notification, VideoEnd, VideoId},
};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tokio::sync::Notify;
use turbocord_client::Choice;
use turbocord_model::{Component, Snowflake, gateway::Modal};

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
    /// The rules of AutoMod, which the state does not keep.
    AutoMod(Key),
    /// The applications and accounts linked to a guild, not kept either.
    Integrations(Key),
    /// Status or activity of someone displayed.
    Presence,
    Relationships,
    Settings,
    Tabs,
    /// The call, who talks in it, its videos (but not their pictures), or our devices. Also the calls
    /// of private conversations, whether they ring here or not. Who comes and goes in the channels of a
    /// guild is a [`Self::Channels`].
    Call,
    /// Who is in the voice channels of any guild, for the rail.
    Voice,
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
    /// An application received a press, a choice or a command.
    InteractionDone { instance: InstanceId, nonce: Option<String> },
    /// An application did not answer.
    InteractionFailed { instance: InstanceId, nonce: Option<String> },
    /// The call is over, or never began, for a reason that is not the user's.
    CallEnded { channel: Key, why: CallEnd },
    /// We are in the call, but the server refused to call the others.
    NobodyCalled { channel: Key },
    /// A video of the call is over, or never began, for a reason that is not the user's. The call
    /// goes on.
    VideoEnded { video: VideoId, why: VideoEnd },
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
    /// What to display.
    pub fields: Vec<Component>,
    /// The same, as received.
    pub components: serde_json::Value,
}

impl Form {
    pub(crate) fn new(instance: InstanceId, modal: Modal) -> Self {
        Self {
            channel: Key::new(instance, modal.channel_id),
            id: modal.id,
            application: modal.application.id,
            custom_id: modal.custom_id,
            title: modal.title,
            fields: modal.components.iter().filter_map(|c| Component::deserialize(c).ok()).collect(),
            components: modal.components.into(),
        }
    }

    /// The components to give to [`crate::Core::submit_form`], filled with the
    /// answers by `custom_id`: the text typed, the values chosen, or anything at
    /// all for a box that is ticked.
    pub fn answer(&self, answers: &HashMap<String, Vec<String>>) -> serde_json::Value {
        self.components.as_array().into_iter().flatten().map(|c| fill(c, answers)).collect()
    }
}

fn fill(raw: &Value, answers: &HashMap<String, Vec<String>>) -> Value {
    let mut out = json!({ "type": raw["type"] });
    if let Some(id) = raw.get("id") {
        out["id"] = id.clone();
    }
    if let Some(Value::Array(inner)) = raw.get("components") {
        out["components"] = inner.iter().map(|c| fill(c, answers)).collect();
    }
    if let Some(inner) = raw.get("component") {
        out["component"] = fill(inner, answers);
    }
    let Some(custom_id) = raw["custom_id"].as_str() else { return out };
    out["custom_id"] = custom_id.into();
    let given = answers.get(custom_id).map_or(&[][..], Vec::as_slice);
    match Component::deserialize(raw) {
        Ok(Component::TextInput(_)) => out["value"] = given.first().map_or("", String::as_str).into(),
        Ok(Component::RadioGroup(_)) => out["value"] = given.first().cloned().into(),
        Ok(Component::Checkbox(_)) => out["value"] = (!given.is_empty()).into(),
        _ => out["values"] = given.into(),
    }
    out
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

    #[test]
    fn forms_are_filled_whatever_their_layout() {
        let modal: Modal = serde_json::from_value(json!({
            "id": "1", "channel_id": "2", "application": { "id": "3" }, "custom_id": "form", "title": "T",
            "components": [
                { "type": 1, "components": [{ "type": 4, "custom_id": "name", "style": 1, "label": "Name" }] },
                { "type": 10, "id": 4, "content": "text" },
                { "type": 18, "label": "Pick", "component": { "type": 3, "id": 7, "custom_id": "pick", "options": [] } },
                { "type": 18, "label": "Agree", "component": { "type": 23, "custom_id": "agree" } },
            ],
        }))
        .unwrap();
        let form = Form::new(InstanceId(1), modal);
        assert!(form.fields[2].find("pick").is_some());
        let answers = [("name", vec!["Ana"]), ("pick", vec!["a", "b"])];
        let answers = answers.map(|(k, v)| (k.to_owned(), v.into_iter().map(str::to_owned).collect())).into();
        let expected = json!([
            { "type": 1, "components": [{ "type": 4, "custom_id": "name", "value": "Ana" }] },
            { "type": 10, "id": 4 },
            { "type": 18, "component": { "type": 3, "id": 7, "custom_id": "pick", "values": ["a", "b"] } },
            { "type": 18, "component": { "type": 23, "custom_id": "agree", "value": false } },
        ]);
        assert_eq!(form.answer(&answers), expected);
    }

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
