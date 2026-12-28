//! Measures a large account: 200 guilds, 20 000 channels.
//!
//! `cargo run --release -p turbocord-core --example large_account`
//!
//! The server runs in a process of its own, so that only the client is measured.

use axum::{
    Json, Router,
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    routing::{any, get},
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use turbocord_core::{Core, CoreConfig, Hooks, InstanceId, Key, MemoryStore, Snowflake};
use turbocord_model::Event;

const GUILDS: u64 = 200;
const CHANNELS: u64 = 100;
const OVERWRITES: u64 = 4;
const ROLES: u64 = 30;
const EMOJIS: u64 = 50;

fn id(n: u64) -> String {
    (1_200_000_000_000_000_000 + n * 4096).to_string()
}

fn ready() -> String {
    let guild = |g: u64| {
        let base = 1_000_000 * (g + 1);
        let channel = |c: u64| {
            let overwrite = |o: u64| json!({ "id": id(base + 500 + o), "type": 0, "allow": "1024", "deny": "2048" });
            json!({
                "id": id(base + 1000 + c), "type": if c.is_multiple_of(20) { 4 } else { 0 }, "name": format!("channel-{g}-{c}"),
                "topic": if c.is_multiple_of(3) { "Ask anything here, be nice to each other" } else { "" }, "position": c,
                "parent_id": if c.is_multiple_of(20) { Value::Null } else { id(base + 1000 + c / 20 * 20).into() },
                "last_message_id": id(base + 9000 + c), "rate_limit_per_user": 0, "nsfw": false, "flags": 0,
                "permission_overwrites": (0..OVERWRITES).map(overwrite).collect::<Vec<_>>(),
            })
        };
        let role = |r: u64| {
            let id = if r == 0 { id(base) } else { id(base + 500 + r) };
            json!({ "id": id, "name": format!("role {r}"), "color": r * 1000, "hoist": r.is_multiple_of(5), "position": r, "permissions": "2248473465835073" })
        };
        let emoji = |e: u64| json!({ "id": id(base + 700 + e), "name": format!("emoji_{e}"), "animated": e.is_multiple_of(2), "roles": [], "available": true });
        json!({
            "id": id(base), "joined_at": "2024-01-01T00:00:00Z", "member_count": 5000, "large": true, "threads": [], "stickers": [],
            "properties": { "id": id(base), "name": format!("Guild number {g}"), "icon": "a_0123456789abcdef0123456789abcdef", "features": ["COMMUNITY", "NEWS"], "owner_id": "5" },
            "channels": (0..CHANNELS).map(channel).collect::<Vec<_>>(),
            "roles": (0..ROLES).map(role).collect::<Vec<_>>(),
            "emojis": (0..EMOJIS).map(emoji).collect::<Vec<_>>(),
        })
    };
    let member = |g: u64| json!([{ "user_id": "1", "roles": [id(1_000_000 * (g + 1) + 503)], "nick": null }]);
    let user = |u: u64| json!({ "id": id(u), "username": format!("user{u}"), "global_name": format!("User {u}"), "avatar": "0123456789abcdef0123456789abcdef" });
    let read = |n: u64| {
        let base = 1_000_000 * (n / CHANNELS + 1);
        json!({ "id": id(base + 1000 + n % CHANNELS), "last_message_id": id(base + 9000 + n % CHANNELS), "mention_count": 0, "last_viewed": 4000, "flags": 1 })
    };
    let data = json!({
        "v": 9, "session_id": "session", "user": { "id": "1", "username": "loic" },
        "guilds": (0..GUILDS).map(guild).collect::<Vec<_>>(),
        "merged_members": (0..GUILDS).map(member).collect::<Vec<_>>(),
        "users": (0..500).map(user).collect::<Vec<_>>(),
        "relationships": (0..200).map(|u| json!({ "id": id(u), "type": 1, "user_id": id(u) })).collect::<Vec<_>>(),
        "private_channels": (0..300).map(|u| json!({ "id": id(5000 + u), "type": 1, "recipient_ids": [id(u)], "last_message_id": id(6000 + u) })).collect::<Vec<_>>(),
        "read_state": { "entries": (0..GUILDS * CHANNELS / 2).map(|n| read(n * 2)).collect::<Vec<_>>(), "version": 1 },
        "user_guild_settings": { "entries": [] },
    });
    json!({ "op": 0, "s": 1, "t": "READY", "d": data }).to_string()
}

async fn serve() {
    let frame = Arc::new(ready());
    println!("{}", frame.len());
    let gateway = move |mut socket: WebSocket| async move {
        let hello = json!({ "op": 10, "d": { "heartbeat_interval": 45_000 } }).to_string();
        let _ = socket.send(Message::text(hello)).await;
        while let Some(Ok(message)) = socket.recv().await {
            let Message::Text(text) = message else { continue };
            let sent: Value = serde_json::from_str(&text).unwrap_or_default();
            if sent["op"] == 2 {
                let _ = socket.send(Message::text(frame.to_string())).await;
                let rest = json!({ "op": 0, "s": 2, "t": "READY_SUPPLEMENTAL", "d": {} }).to_string();
                let _ = socket.send(Message::text(rest)).await;
            }
        }
    };
    let app = Router::new()
        .route("/gateway/", any(async move |ws: WebSocketUpgrade| ws.max_message_size(1 << 26).on_upgrade(gateway)))
        .route("/api/v9/users/@me", get(|| async { Json(json!({ "id": "1", "username": "loic" })) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
    println!("{}", listener.local_addr().expect("an address"));
    axum::serve(listener, app).await.expect("a server");
}

/// In megabytes.
fn memory(field: &str) -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|l| l.strip_prefix(field)?.split_whitespace().next()?.parse::<f64>().ok());
    line.unwrap_or(f64::NAN) / 1024.0
}

struct Watch(Mutex<Option<Instant>>);
impl Hooks for Watch {
    fn on_event(&self, _: InstanceId, event: &Event) {
        if matches!(event, Event::Ready(_)) {
            *self.0.lock() = Some(Instant::now());
        }
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("serve") {
        return tokio::runtime::Runtime::new().expect("a runtime").block_on(serve());
    }
    let mut server = Command::new(std::env::current_exe().expect("a path"))
        .arg("serve")
        .stdout(Stdio::piped())
        .spawn()
        .expect("a server");
    let mut lines = BufReader::new(server.stdout.take().expect("an output")).lines().map_while(Result::ok);
    let size: f64 = lines.next().and_then(|l| l.parse().ok()).unwrap_or(f64::NAN);
    let address = lines.next().expect("an address");
    println!("READY: {:.1} MB of JSON", size / 1e6);

    let dir = tempfile::tempdir().expect("a directory");
    futures::executor::block_on(measure(&address, dir.path()));
    let _ = server.kill();
    let _ = server.wait();
}

async fn measure(address: &str, dir: &std::path::Path) {
    let endpoints = json!({
        "name": "large", "api": format!("http://{address}/api/v9"), "gateway": format!("ws://{address}/gateway/"),
        "cdn": format!("http://{address}"), "remote_auth": null,
        "quirks": { "official": true, "bulk_subscriptions": true, "cdn_resize": true, "gif_search": false },
    });
    let mut config = CoreConfig::new(dir, "fr");
    config.secrets = Arc::new(MemoryStore::default());
    let hooks = Arc::new(Watch(Mutex::default()));
    let (core, mut changes) = Core::start(config, hooks.clone()).await.expect("a start");
    println!("before: {:.1} MB", memory("VmRSS:"));
    let login = core.log_in(serde_json::from_value(endpoints).expect("endpoints")).expect("a login");
    let start = Instant::now();
    let instance = login.token("token").await.expect("an account");
    while !core.read(|s| s.instance(instance).is_some_and(|i| i.ready)) {
        changes.recv().await;
    }
    let received = hooks.0.lock().expect("READY");
    println!("connected and displayed in {:?}, of which {:?} after parsing READY", start.elapsed(), received.elapsed());
    println!("after: {:.1} MB, peak {:.1} MB", memory("VmRSS:"), memory("VmHWM:"));

    time("guild rail", || _ = core.read(|s| s.rail()));
    let guild = Key::new(instance, core.read(|s| *s.instances[0].guilds.keys().next().unwrap_or(&Snowflake(0))));
    time("channel tree of a guild", || _ = core.read(|s| s.channel_rows(guild, false)));
    time("quick switcher over everything", || _ = core.read(|s| s.quick_switch("chan 42", 20)));
    time("total badge", || _ = core.read(|s| s.total_badge()));
    std::thread::sleep(Duration::from_secs(1));
    println!("one second later: {:.1} MB", memory("VmRSS:"));
    println!("{:?}", core.stats().instances[0]);
    core.shutdown().await;
}

fn time(what: &str, f: impl Fn()) {
    let start = Instant::now();
    (0..20).for_each(|_| f());
    println!("{what}: {:?}", start.elapsed() / 20);
}
