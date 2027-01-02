//! A small instance running inside the tests, on this computer only.
#![allow(dead_code, reason = "each test file uses a part of it")]

use axum::{
    Router,
    body::to_bytes,
    extract::{
        FromRequestParts, Request, State,
        ws::{Message as Frame, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::broadcast};
use turbocord_core::{
    Change, ChangeReceiver, Core, CoreConfig, Hooks, InstanceId, Key, Location, MemoryStore, NoHooks, Notice,
    Snowflake, audio::synthetic::Synthetic, client::Endpoints,
};

pub const ME: u64 = 1;
pub const GUILD: u64 = 10;
pub const GENERAL: u64 = 11;
pub const OTHER: u64 = 12;
pub const ANA: u64 = 2;

pub struct Seen {
    pub line: String,
    pub token: Option<String>,
    pub body: Value,
}

struct Shared {
    name: String,
    token: String,
    seen: Mutex<Vec<Seen>>,
    /// By channel, oldest first.
    messages: Mutex<HashMap<u64, Vec<Value>>>,
    /// What clients said on the gateway.
    commands: Mutex<Vec<Value>>,
    push: broadcast::Sender<Option<Value>>,
    /// Status to answer to the next message sent.
    refuse: Mutex<Option<(u16, Value)>>,
    /// Requests that fail, by the start of their line.
    broken: Mutex<Option<String>>,
    slow_settings: Mutex<std::time::Duration>,
}

#[derive(Clone)]
pub struct Server {
    shared: Arc<Shared>,
    pub origin: String,
}

impl Server {
    /// Every server has the same identifiers, and only its name to tell it apart.
    pub async fn start(name: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let shared = Arc::new(Shared {
            name: name.into(),
            token: format!("token-of-{name}"),
            seen: Mutex::default(),
            messages: Mutex::default(),
            commands: Mutex::default(),
            push: broadcast::channel(64).0,
            refuse: Mutex::default(),
            broken: Mutex::default(),
            slow_settings: Mutex::default(),
        });
        let app = Router::new().fallback(handle).with_state(shared.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { shared, origin }
    }

    pub fn endpoints(&self) -> Endpoints {
        serde_json::from_value(json!({
            "name": self.shared.name,
            "api": format!("{}/api/v9", self.origin),
            "gateway": format!("{}/gateway", self.origin.replace("http", "ws")),
            "cdn": self.origin,
            "quirks": { "official": false, "bulk_subscriptions": true, "cdn_resize": false, "gif_search": false },
            "remote_auth": null,
        }))
        .unwrap()
    }

    /// Takes its time to give the settings of the account.
    pub fn slow_settings(&self, wait: std::time::Duration) {
        *self.shared.slow_settings.lock() = wait;
    }

    pub fn token(&self) -> &str {
        &self.shared.token
    }

    pub fn lines(&self) -> Vec<String> {
        self.shared.seen.lock().iter().map(|s| s.line.clone()).collect()
    }

    pub fn count(&self, line: &str) -> usize {
        self.lines().iter().filter(|l| l.starts_with(line)).count()
    }

    pub fn body(&self, line: &str) -> Value {
        self.shared.seen.lock().iter().rfind(|s| s.line.starts_with(line)).map(|s| s.body.clone()).unwrap_or_default()
    }

    /// Every token received, on any route and on the gateway.
    pub fn tokens(&self) -> Vec<String> {
        let mut tokens: Vec<_> = self.shared.seen.lock().iter().filter_map(|s| s.token.clone()).collect();
        let identified = |c: &Value| c["d"]["token"].as_str().map(str::to_owned);
        tokens.extend(self.shared.commands.lock().iter().filter_map(identified));
        tokens.sort();
        tokens.dedup();
        tokens
    }

    pub fn commands(&self, op: u64) -> Vec<Value> {
        self.shared.commands.lock().iter().filter(|c| c["op"] == op).map(|c| c["d"].clone()).collect()
    }

    pub fn write(&self, channel: u64, id: u64, author: u64, content: &str) -> Value {
        let message = message(channel, id, author, content);
        self.shared.messages.lock().entry(channel).or_default().push(message.clone());
        message
    }

    pub fn remove(&self, channel: u64, id: u64) {
        let mut messages = self.shared.messages.lock();
        messages.entry(channel).or_default().retain(|m| m["id"].as_str() != Some(&id.to_string()));
    }

    pub fn dispatch(&self, name: &str, data: Value) {
        let _ = self.shared.push.send(Some(json!({ "op": 0, "s": 5, "t": name, "d": data })));
    }

    /// Closes the connections, which cannot be resumed.
    pub fn drop_clients(&self) {
        let _ = self.shared.push.send(None);
    }

    pub fn break_down(&self, line: Option<&str>) {
        *self.shared.broken.lock() = line.map(Into::into);
    }

    pub fn refuse_next(&self, status: u16, body: Value) {
        *self.shared.refuse.lock() = Some((status, body));
    }
}

pub fn message(channel: u64, id: u64, author: u64, content: &str) -> Value {
    json!({
        "id": id.to_string(), "channel_id": channel.to_string(), "content": content, "type": 0,
        "author": { "id": author.to_string(), "username": if author == ME { "loic" } else { "ana" } },
        "timestamp": "2026-01-01T00:00:00Z",
    })
}

fn ready(shared: &Shared) -> Value {
    let last = |channel: u64| {
        shared.messages.lock().get(&channel).and_then(|m| m.last()).map(|m| m["id"].clone()).unwrap_or_default()
    };
    json!({
        "v": 9, "session_id": format!("session-of-{}", shared.name),
        "user": { "id": ME.to_string(), "username": "loic" },
        "guilds": [{
            "id": GUILD.to_string(), "name": shared.name, "owner_id": ME.to_string(), "joined_at": "2015-01-01T00:00:00Z",
            "roles": [{ "id": GUILD.to_string(), "name": "@everyone", "permissions": "0" }],
            "channels": [
                { "id": GENERAL.to_string(), "type": 0, "name": format!("general-{}", shared.name), "last_message_id": last(GENERAL) },
                { "id": OTHER.to_string(), "type": 0, "name": "other", "position": 1 },
            ],
        }],
        "merged_members": [[{ "user_id": ME.to_string(), "roles": [] }]],
        "read_state": [], "user_guild_settings": [], "private_channels": [], "relationships": [], "users": [],
    })
}

async fn handle(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let (mut parts, body) = request.into_parts();
    let path = parts.uri.path_and_query().map(ToString::to_string).unwrap_or_default();
    if path.starts_with("/gateway") {
        let socket = WebSocketUpgrade::from_request_parts(&mut parts, &()).await.unwrap();
        return socket.on_upgrade(move |socket| gateway(shared, socket));
    }
    let body = to_bytes(body, usize::MAX).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let path = path.strip_prefix("/api/v9").unwrap_or(&path).to_owned();
    let line = format!("{} {path}", parts.method);
    let token = parts.headers.get("authorization").map(|v| v.to_str().unwrap().to_owned());
    let allowed = token.as_deref() == Some(&shared.token);
    shared.seen.lock().push(Seen { line: line.clone(), token, body: body.clone() });
    let answer = |status: u16, body: Value| (StatusCode::from_u16(status).unwrap(), body.to_string()).into_response();
    if !allowed {
        return answer(401, json!({ "code": 0, "message": "401: Unauthorized" }));
    }
    if shared.broken.lock().as_ref().is_some_and(|b| line.starts_with(b)) {
        return answer(500, json!({ "code": 0, "message": "500: Internal Server Error" }));
    }
    let segments: Vec<_> = path.split(['/', '?']).skip(1).collect();
    match (parts.method.as_str(), segments.as_slice()) {
        ("GET", ["users", "@me"]) => answer(200, json!({ "id": ME.to_string(), "username": "loic" })),
        ("GET", ["users", "@me", "settings"]) => {
            let wait = *shared.slow_settings.lock();
            tokio::time::sleep(wait).await;
            answer(200, json!({ "status": "online", "locale": "fr" }))
        }
        ("GET", ["channels", channel, "messages", query]) => {
            let messages = shared.messages.lock();
            let bound = |name: &str| {
                query
                    .split('&')
                    .find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
                    .and_then(|v| v.parse::<u64>().ok())
            };
            let id = |m: &Value| m["id"].as_str().unwrap().parse::<u64>().unwrap();
            let all = messages.get(&channel.parse().unwrap()).cloned().unwrap_or_default();
            let before = bound("before").unwrap_or(u64::MAX);
            let page: Vec<_> = all.into_iter().rev().filter(|m| id(m) < before).take(50).collect();
            answer(200, page.into())
        }
        ("POST", ["channels", channel, "messages"]) => {
            if let Some((status, body)) = shared.refuse.lock().take() {
                return answer(status, body);
            }
            let mut messages = shared.messages.lock();
            let list = messages.entry(channel.parse().unwrap()).or_default();
            let id = 5_000_000 + list.len() as u64;
            let mut sent = message(channel.parse().unwrap(), id, ME, body["content"].as_str().unwrap_or_default());
            sent["nonce"] = body["nonce"].clone();
            list.push(sent.clone());
            let _ = shared.push.send(Some(json!({ "op": 0, "s": 6, "t": "MESSAGE_CREATE", "d": sent.clone() })));
            answer(200, sent)
        }
        ("PUT", ["channels", channel, "recipients", "@me"]) => answer(200, json!({ "id": channel, "type": 1 })),
        ("PUT", ["guilds", guild, "requests", "@me"]) => {
            answer(200, json!({ "guild_id": guild, "application_status": "APPROVED" }))
        }
        // An archived thread, which no event mentions.
        ("GET", ["channels", "77"]) => {
            let (guild, parent) = (GUILD.to_string(), GENERAL.to_string());
            answer(200, json!({ "id": "77", "type": 11, "name": "old", "guild_id": guild, "parent_id": parent }))
        }
        ("PATCH", ["users", "@me", "guilds", guild, "settings"]) => {
            let mut overrides = Vec::new();
            for (channel, o) in body["channel_overrides"].as_object().into_iter().flatten() {
                overrides.push(json!({ "channel_id": channel, "muted": o["muted"], "mute_config": o["mute_config"] }));
            }
            answer(200, json!({ "guild_id": guild, "muted": body["muted"], "channel_overrides": overrides }))
        }
        _ => StatusCode::NO_CONTENT.into_response(),
    }
}

async fn gateway(shared: Arc<Shared>, mut socket: WebSocket) {
    let mut pushed = shared.push.subscribe();
    let text = |v: Value| Frame::text(v.to_string());
    let _ = socket.send(text(json!({ "op": 10, "d": { "heartbeat_interval": 45_000 } }))).await;
    loop {
        tokio::select! {
            frame = socket.recv() => {
                let Some(Ok(frame)) = frame else { return };
                let Frame::Text(frame) = frame else { continue };
                let frame: Value = serde_json::from_str(&frame).unwrap();
                shared.commands.lock().push(frame.clone());
                let reply = match frame["op"].as_u64() {
                    Some(1) => json!({ "op": 11 }),
                    Some(2) => json!({ "op": 0, "s": 1, "t": "READY", "d": ready(&shared) }),
                    Some(6) => json!({ "op": 9, "d": false }),
                    _ => continue,
                };
                let _ = socket.send(text(reply)).await;
            }
            Ok(push) = pushed.recv() => match push {
                Some(frame) => _ = socket.send(text(frame)).await,
                None => return,
            },
        }
    }
}

/// The application with its data directory.
pub struct App {
    pub core: Core,
    pub changes: ChangeReceiver,
    pub dir: tempfile::TempDir,
    pub secrets: Arc<MemoryStore>,
}

impl App {
    pub async fn start(hooks: Arc<dyn Hooks>) -> Self {
        Self::open(tempfile::tempdir().unwrap(), Arc::default(), hooks).await
    }

    pub async fn plain() -> Self {
        Self::start(Arc::new(NoHooks)).await
    }

    pub async fn open(dir: tempfile::TempDir, secrets: Arc<MemoryStore>, hooks: Arc<dyn Hooks>) -> Self {
        let mut config = CoreConfig::new(dir.path(), "fr");
        config.runtime = Some(tokio::runtime::Handle::current());
        config.secrets = secrets.clone();
        config.backends = Arc::new(|| Box::new(Synthetic::new(None).0));
        let (core, changes) = Core::start(config, hooks).await.unwrap();
        Self { core, changes, dir, secrets }
    }

    /// Logs in and waits for the state of the server.
    pub async fn join(&self, server: &Server) -> InstanceId {
        let login = self.core.log_in(server.endpoints()).unwrap();
        let id = login.token(server.token()).await.unwrap();
        self.until(|core| core.read(|s| s.instance(id).is_some_and(|i| i.ready))).await;
        id
    }

    pub async fn until(&self, what: impl Fn(&Core) -> bool) {
        for _ in 0..1000 {
            if what(&self.core) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("never happened");
    }

    /// Opens a channel and waits for its messages.
    pub async fn show(&self, channel: Key) {
        self.core.go(Location::Channel(channel));
        self.until(|core| core.read(|s| s.messages(channel).is_some_and(|w| w.ready))).await;
    }

    pub fn texts(&self, channel: Key) -> Vec<String> {
        self.core.read(|s| {
            let window = s.messages(channel).into_iter().flat_map(|w| w.iter());
            window.map(|i| i.message.content.clone()).collect()
        })
    }

    /// What changed since the last call.
    pub async fn drain(&mut self) -> (Vec<Change>, Vec<Notice>) {
        tokio::time::sleep(Duration::from_millis(30)).await;
        let changes = self.changes.try_recv().unwrap_or_default();
        (changes.set.into_iter().collect(), changes.notices)
    }
}

pub fn key(instance: InstanceId, id: u64) -> Key {
    Key::new(instance, Snowflake(id))
}
