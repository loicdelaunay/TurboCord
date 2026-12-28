//! The other side of `wit/turbocord-plugin.wit`: what a plugin may call, with
//! the permission checked in each function.

use crate::{
    event::{self, Action, HttpReplier},
    files::Storage,
    host::{LogEntry, Shared},
    manifest::{Manifest, Permission, Value},
    worker::Job,
};
use std::{
    collections::HashSet,
    sync::{Arc, mpsc::Sender},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use turbocord_model::{InstanceId, Key, Snowflake};
use wasmtime::{
    Engine, ResourceLimiter,
    component::{HasSelf, Linker},
};

wasmtime::component::bindgen!({ path: "../../wit", world: "plugin" });

pub(crate) use turbocord::plugin::types as wit;
use wit::Error;

pub(crate) const MAX_MEMORY: usize = 32 << 20;
const MAX_TABLE: usize = 20_000;
const MAX_BADGE: usize = 256;
const MAX_LINE: usize = 2_000;
const MAX_LINES: usize = 20;
const MAX_AVATARS: usize = 10;
const MAX_MESSAGE: usize = 4_000;
const MAX_LOG: usize = 2_000;
const MAX_REQUESTS: usize = 8;
const MAX_REQUEST_BODY: usize = 256 << 10;
const MAX_HEADERS: usize = 32;
const MIN_TIMER: Duration = Duration::from_secs(1);
/// How long a command may take, network included, before it sends its message.
const ACTIVATION: Duration = Duration::from_secs(30);
const MAX_ACTIVATIONS: usize = 8;
/// Toasts, notifications and local messages per minute.
const MAX_NOTICES: u32 = 30;

pub(crate) fn link(engine: &Engine) -> wasmtime::Result<Linker<Guest>> {
    let mut linker = Linker::new(engine);
    Plugin::add_to_linker::<Guest, HasSelf<Guest>>(&mut linker, |guest| guest)?;
    Ok(linker)
}

struct Activation {
    token: u64,
    channel: Key,
    expires: Instant,
}

/// The state of one running plugin, on the host side.
pub(crate) struct Guest {
    pub id: String,
    pub manifest: Arc<Manifest>,
    pub storage: Storage,
    pub memory: usize,
    pub timer: Option<Instant>,
    /// What to tell the application once the call is over.
    pub actions: Vec<Action>,
    pub changed: HashSet<event::Target>,
    pub logged: bool,
    /// HTTP requests waiting for their answer.
    pub requests: HashSet<u64>,
    /// Those of an instance that crashed, still under way: nobody waits for their
    /// answer, but they count.
    pub abandoned: HashSet<u64>,
    activations: Vec<Activation>,
    notices: (Option<Instant>, u32),
    counter: u64,
    shared: Arc<Shared>,
    jobs: Sender<Job>,
}

impl Guest {
    pub fn new(id: String, manifest: Arc<Manifest>, storage: Storage, shared: Arc<Shared>, jobs: Sender<Job>) -> Self {
        Self {
            id,
            manifest,
            storage,
            memory: 0,
            timer: None,
            actions: Vec::new(),
            changed: HashSet::new(),
            logged: false,
            requests: HashSet::new(),
            abandoned: HashSet::new(),
            activations: Vec::new(),
            notices: (None, 0),
            counter: 0,
            shared,
            jobs,
        }
    }

    /// The one that takes over after a crash. Crashing gives back no quota.
    pub fn successor(&mut self) -> Self {
        let storage = std::mem::replace(&mut self.storage, Storage::new(&self.shared.dir));
        let mut next =
            Self::new(self.id.clone(), self.manifest.clone(), storage, self.shared.clone(), self.jobs.clone());
        next.notices = self.notices;
        next.abandoned = std::mem::take(&mut self.abandoned);
        next.abandoned.extend(self.requests.drain());
        next
    }

    pub fn log_line(&mut self, level: LogLevel, text: String) {
        self.shared.log(LogEntry { plugin: self.id.clone(), time: now(), level, text: cut(text, MAX_LOG) });
        self.logged = true;
    }

    /// Allows one message in `channel`, following an action of the user.
    pub fn activate(&mut self, channel: Key) -> u64 {
        let now = Instant::now();
        self.activations.retain(|a| a.expires > now);
        if self.activations.len() >= MAX_ACTIVATIONS {
            self.activations.remove(0);
        }
        // Not a secret: a token is only looked up among those of this plugin.
        self.counter += 1;
        self.activations.push(Activation { token: self.counter, channel, expires: now + ACTIVATION });
        self.counter
    }

    fn require(&self, permission: Permission) -> Result<(), Error> {
        self.manifest.permissions.contains(&permission).then_some(()).ok_or(Error::PermissionDenied)
    }

    fn notice(&mut self) -> Result<(), Error> {
        let (since, count) = &mut self.notices;
        if since.is_none_or(|s| s.elapsed() > Duration::from_secs(60)) {
            (*since, *count) = (Some(Instant::now()), 0);
        }
        *count += 1;
        (*count <= MAX_NOTICES).then_some(()).ok_or(Error::QuotaExceeded)
    }

    fn check_request(&self, request: wit::HttpRequest) -> Result<event::HttpRequest, Error> {
        if !self.manifest.permissions.iter().any(|p| matches!(p, Permission::Http(_))) {
            return Err(Error::PermissionDenied);
        }
        let url = url::Url::parse(&request.url).map_err(|_| Error::InvalidArgument)?;
        let plain = url.scheme() == "https" && url.port().is_none() && url.username().is_empty();
        if !plain || url.password().is_some() {
            return Err(Error::InvalidArgument);
        }
        let host = url.host_str().ok_or(Error::InvalidArgument)?;
        if !self.manifest.permissions.iter().any(|p| p.allows_host(host)) {
            return Err(Error::PermissionDenied);
        }
        let headers = request.headers.len() <= MAX_HEADERS && request.headers.iter().all(|(n, v)| is_header(n, v));
        if !headers || request.body.len() > MAX_REQUEST_BODY {
            return Err(Error::InvalidArgument);
        }
        let method = match request.method {
            wit::HttpMethod::Get => event::HttpMethod::Get,
            wit::HttpMethod::Head => event::HttpMethod::Head,
            wit::HttpMethod::Post => event::HttpMethod::Post,
            wit::HttpMethod::Put => event::HttpMethod::Put,
            wit::HttpMethod::Patch => event::HttpMethod::Patch,
            wit::HttpMethod::Delete => event::HttpMethod::Delete,
        };
        // Hand over what was checked, not what was written.
        Ok(event::HttpRequest { method, url: url.into(), headers: request.headers, body: request.body })
    }
}

fn is_header(name: &str, value: &str) -> bool {
    const RESERVED: [&str; 8] =
        ["host", "connection", "content-length", "transfer-encoding", "upgrade", "te", "trailer", "origin"];
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && !RESERVED.iter().any(|r| name.eq_ignore_ascii_case(r))
        && !name.to_ascii_lowercase().starts_with("proxy-")
        && value.len() <= 4_096
        && value.bytes().all(|b| (b' '..=b'~').contains(&b))
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn cut(mut text: String, max: usize) -> String {
    text.truncate(text.floor_char_boundary(max));
    text
}

pub use turbocord::plugin::types::Level as LogLevel;

impl wit::Host for Guest {}

impl turbocord::plugin::host::Host for Guest {
    fn log(&mut self, level: wit::Level, text: String) {
        self.log_line(level, text);
    }

    fn now(&mut self) -> u64 {
        now()
    }

    fn language(&mut self) -> String {
        self.shared.language.lock().clone()
    }

    fn setting(&mut self, key: String) -> Option<wit::Value> {
        let setting = self.manifest.setting(&key)?;
        Some(match self.shared.setting(&self.id, setting) {
            Value::Bool(v) => wit::Value::Bool(v),
            Value::Number(v) => wit::Value::Number(v),
            Value::Text(v) => wit::Value::Text(v),
        })
    }

    fn set_timer(&mut self, delay_ms: Option<u32>) {
        self.timer = delay_ms.map(|ms| Instant::now() + Duration::from_millis(ms.into()).max(MIN_TIMER));
    }

    fn decorate(&mut self, target: wit::Target, decoration: Option<wit::Decoration>) -> Result<(), Error> {
        self.require(Permission::Decorations)?;
        let target = target.into();
        let decoration = decoration.map(Into::into);
        let changed = self.shared.outputs.write().decorate(&self.id, target, decoration);
        if changed.map_err(|_| Error::QuotaExceeded)? {
            self.changed.insert(target);
        }
        Ok(())
    }

    fn forget_message(&mut self, message: wit::Id) -> Result<(), Error> {
        self.require(Permission::MessagesDeleted)?;
        let message = message.into();
        if let Some(channel) = self.shared.outputs.write().forget(&self.id, message) {
            self.actions.push(Action::ForgetMessage { message, channel });
        }
        Ok(())
    }

    fn show_local_message(&mut self, channel: wit::Id, text: String) -> Result<(), Error> {
        self.require(Permission::Commands)?;
        self.notice()?;
        self.actions.push(Action::LocalMessage { channel: channel.into(), text: cut(text, MAX_MESSAGE) });
        Ok(())
    }

    fn send_message(&mut self, channel: wit::Id, text: String, activation: u64) -> Result<(), Error> {
        self.require(Permission::MessagesSend)?;
        if text.trim().is_empty() || text.len() > MAX_MESSAGE {
            return Err(Error::InvalidArgument);
        }
        let channel = channel.into();
        let now = Instant::now();
        let position = self
            .activations
            .iter()
            .position(|a| a.token == activation && a.channel == channel && a.expires > now)
            .ok_or(Error::ActivationRequired)?;
        self.activations.remove(position);
        self.actions.push(Action::SendMessage { channel, text });
        Ok(())
    }

    fn toast(&mut self, text: String) -> Result<(), Error> {
        self.require(Permission::Notifications)?;
        self.notice()?;
        self.actions.push(Action::Toast(cut(text, MAX_BADGE)));
        Ok(())
    }

    fn notify(&mut self, title: String, body: String) -> Result<(), Error> {
        self.require(Permission::Notifications)?;
        self.notice()?;
        self.actions.push(Action::Notify { title: cut(title, MAX_BADGE), body: cut(body, MAX_LINE) });
        Ok(())
    }

    fn fetch(&mut self, request: wit::HttpRequest) -> Result<u64, Error> {
        let request = self.check_request(request)?;
        if self.requests.len() + self.abandoned.len() >= MAX_REQUESTS {
            return Err(Error::QuotaExceeded);
        }
        // Unique across instances: a late answer must not reach a restarted plugin.
        let id = self.shared.next_request();
        self.requests.insert(id);
        let reply = HttpReplier { jobs: self.jobs.clone(), plugin: self.id.clone(), request: id, sent: false };
        self.actions.push(Action::Http { request, reply });
        Ok(id)
    }

    fn storage_get(&mut self, key: String) -> Result<Option<String>, Error> {
        self.require(Permission::Storage)?;
        Ok(self.storage.get(&key))
    }

    fn storage_set(&mut self, key: String, value: Option<String>) -> Result<(), Error> {
        self.require(Permission::Storage)?;
        self.storage.set(key, value).then_some(()).ok_or(Error::QuotaExceeded)
    }

    fn storage_keys(&mut self) -> Result<Vec<String>, Error> {
        self.require(Permission::Storage)?;
        Ok(self.storage.keys())
    }
}

impl ResourceLimiter for Guest {
    fn memory_growing(&mut self, current: usize, desired: usize, _: Option<usize>) -> wasmtime::Result<bool> {
        let total = self.memory - current.min(self.memory) + desired;
        let fits = total <= MAX_MEMORY;
        if fits {
            self.memory = total;
        }
        Ok(fits)
    }

    fn table_growing(&mut self, _: usize, desired: usize, _: Option<usize>) -> wasmtime::Result<bool> {
        Ok(desired <= MAX_TABLE)
    }

    fn instances(&self) -> usize {
        32
    }

    fn tables(&self) -> usize {
        32
    }

    fn memories(&self) -> usize {
        8
    }
}

// ---- Conversions ------------------------------------------------------------

impl From<Key> for wit::Id {
    fn from(key: Key) -> Self {
        Self { instance: key.instance.0, snowflake: key.id.0 }
    }
}

impl From<wit::Id> for Key {
    fn from(id: wit::Id) -> Self {
        Key::new(InstanceId(id.instance), Snowflake(id.snowflake))
    }
}

impl From<event::User> for wit::User {
    fn from(u: event::User) -> Self {
        Self { id: u.id.into(), name: u.name, bot: u.bot, me: u.me }
    }
}

impl From<event::Message> for wit::Message {
    fn from(m: event::Message) -> Self {
        Self {
            id: m.id.into(),
            channel: m.channel.into(),
            guild: m.guild.map(Into::into),
            author: m.author.into(),
            content: m.content,
            sent_at: m.sent_at,
        }
    }
}

impl From<event::Typing> for wit::Typing {
    fn from(t: event::Typing) -> Self {
        Self { user: t.user.into(), channel: t.channel.into(), guild: t.guild.map(Into::into) }
    }
}

impl From<event::Event> for wit::Event {
    fn from(event: event::Event) -> Self {
        use event::{Event as E, Status as S};
        match event {
            E::TypingStart(t) => Self::TypingStart(t.into()),
            E::TypingStop(t) => Self::TypingStop(t.into()),
            E::MessageCreate(m) => Self::MessageCreate(m.into()),
            E::MessageUpdate { message, previous, edited_at } => {
                Self::MessageUpdate(wit::MessageEdit { message: message.into(), previous, edited_at })
            }
            E::MessageDelete { message, channel, guild } => Self::MessageDelete(wit::MessageRemoval {
                message: message.into(),
                channel: channel.into(),
                guild: guild.map(Into::into),
            }),
            E::Presence { user, status } => {
                let status = match status {
                    S::Online => wit::Status::Online,
                    S::Idle => wit::Status::Idle,
                    S::Dnd => wit::Status::Dnd,
                    S::Offline => wit::Status::Offline,
                };
                Self::Presence(wit::Presence { user: user.into(), status })
            }
            E::Focus { channel, guild } => {
                Self::Focus(wit::Place { channel: channel.map(Into::into), guild: guild.map(Into::into) })
            }
        }
    }
}

impl From<wit::Target> for event::Target {
    fn from(target: wit::Target) -> Self {
        match target {
            wit::Target::Channel(id) => Self::Channel(id.into()),
            wit::Target::Guild(id) => Self::Guild(id.into()),
            wit::Target::Composer(id) => Self::Composer(id.into()),
            wit::Target::Member(id) => Self::Member(id.into()),
            wit::Target::Message(id) => Self::Message(id.into()),
        }
    }
}

impl From<wit::Decoration> for event::Decoration {
    fn from(d: wit::Decoration) -> Self {
        let label = |l: wit::Label, max| event::Label { text: cut(l.text, max), time: l.time };
        Self {
            color: match d.color {
                wit::Color::Neutral => event::Color::Neutral,
                wit::Color::Primary => event::Color::Primary,
                wit::Color::Secondary => event::Color::Secondary,
                wit::Color::Tertiary => event::Color::Tertiary,
                wit::Color::Error => event::Color::Error,
            },
            avatars: d.avatars.into_iter().take(MAX_AVATARS).map(Into::into).collect(),
            badge: d.badge.map(|b| label(b, MAX_BADGE)),
            lines: d.lines.into_iter().take(MAX_LINES).map(|l| label(l, MAX_LINE)).collect(),
            tooltip: d.tooltip.map(|t| cut(t, MAX_LINE)),
        }
    }
}
