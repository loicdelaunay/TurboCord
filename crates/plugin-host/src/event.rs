//! What the application tells plugins, and what they ask of it.

use crate::{manifest::Permission, worker::Job};
use std::sync::mpsc::Sender;
use turbocord_model::Key;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct User {
    pub id: Key,
    /// Name to display.
    pub name: String,
    pub bot: bool,
    /// Whether this is the account in use on that instance.
    pub me: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Message {
    pub id: Key,
    pub channel: Key,
    /// Absent in private conversations.
    pub guild: Option<Key>,
    pub author: User,
    pub content: String,
    /// Milliseconds since the Unix epoch.
    pub sent_at: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Typing {
    pub user: User,
    pub channel: Key,
    pub guild: Option<Key>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Online,
    Idle,
    Dnd,
    Offline,
}

/// Something that happened, delivered to the plugins allowed to know.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    TypingStart(Typing),
    TypingStop(Typing),
    MessageCreate(Message),
    MessageUpdate {
        message: Message,
        /// The former text, when it is still known.
        previous: Option<String>,
        edited_at: u64,
    },
    MessageDelete {
        message: Key,
        channel: Key,
        guild: Option<Key>,
    },
    Presence {
        user: Key,
        status: Status,
    },
    /// What the user is looking at.
    Focus {
        channel: Option<Key>,
        guild: Option<Key>,
    },
}

impl Event {
    pub fn permission(&self) -> Permission {
        match self {
            Self::TypingStart(_) | Self::TypingStop(_) => Permission::Typing,
            Self::MessageCreate(_) | Self::MessageUpdate { .. } | Self::MessageDelete { .. } => {
                Permission::MessagesRead
            }
            Self::Presence { .. } => Permission::Presence,
            Self::Focus { .. } => Permission::Decorations,
        }
    }
}

/// Where a decoration is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Target {
    Channel(Key),
    Guild(Key),
    /// Below the message field of a channel.
    Composer(Key),
    /// A user, in the member list.
    Member(Key),
    Message(Key),
}

/// A colour role of the current theme.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Color {
    Neutral,
    Primary,
    Secondary,
    Tertiary,
    Error,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Label {
    pub text: String,
    /// To write after the text in the user's own time format, in milliseconds
    /// since the Unix epoch.
    pub time: Option<u64>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Decoration {
    pub color: Color,
    /// Users whose avatar to show.
    pub avatars: Vec<Key>,
    pub badge: Option<Label>,
    /// Lines below a message.
    pub lines: Vec<Label>,
    pub tooltip: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DeleteDecision {
    Remove,
    /// Leave the message on screen until [`Action::ForgetMessage`]. How to draw
    /// it is also available as the decoration of [`Target::Message`].
    Keep,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HttpMethod {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
}

/// A request already checked against the domains the user accepted.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HttpRequest {
    pub method: HttpMethod,
    /// Normalized HTTPS URL without credentials.
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HttpReply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Something a plugin asks the application to do.
#[derive(Debug)]
pub enum Action {
    /// These decorations changed: read them again with `PluginHost::decorations`.
    Decorated(Vec<Target>),
    /// Remove a message that a [`DeleteDecision::Keep`] had left on screen.
    ForgetMessage { message: Key, channel: Key },
    /// A message only this user sees, not sent to the server.
    LocalMessage { channel: Key, text: String },
    /// The user typed a command of this plugin in this channel moments ago.
    SendMessage { channel: Key, text: String },
    /// A short text inside the window.
    Toast(String),
    /// A notification of the system.
    Notify { title: String, body: String },
    /// To run with no cookies nor credentials of the application, without
    /// following redirects, and without connecting to private addresses.
    Http { request: HttpRequest, reply: HttpReplier },
    /// The plugin started, stopped or crashed: see `PluginHost::list`.
    Status,
    /// New lines in `PluginHost::logs`.
    Logged,
}

/// Implemented by the application. Called from the plugin thread, between two
/// calls into plugins: it must hand the work over and return.
pub trait Services: Send + Sync + 'static {
    fn act(&self, plugin: &str, action: Action);
}

impl<F: Fn(&str, Action) + Send + Sync + 'static> Services for F {
    fn act(&self, plugin: &str, action: Action) {
        self(plugin, action)
    }
}

/// Carries the answer of an HTTP request back to the plugin. Dropping it
/// reports a failure.
#[derive(Debug)]
pub struct HttpReplier {
    pub(crate) jobs: Sender<Job>,
    pub(crate) plugin: String,
    pub(crate) request: u64,
    pub(crate) sent: bool,
}

impl HttpReplier {
    /// Stop reading a response past this size: the plugin would not get it.
    pub const MAX_BODY: usize = 1 << 20;

    /// The error text is meant for the author of the plugin.
    pub fn send(mut self, outcome: Result<HttpReply, String>) {
        self.finish(outcome);
    }

    fn finish(&mut self, outcome: Result<HttpReply, String>) {
        let outcome = match outcome {
            Ok(reply) if reply.body.len() > Self::MAX_BODY => Err("response too large".into()),
            other => other,
        };
        self.sent = true;
        // The host is shutting down when nobody listens.
        let _ = self.jobs.send(Job::Http { plugin: self.plugin.clone(), request: self.request, outcome });
    }
}

impl Drop for HttpReplier {
    fn drop(&mut self) {
        if !self.sent {
            self.finish(Err("request abandoned".into()));
        }
    }
}
