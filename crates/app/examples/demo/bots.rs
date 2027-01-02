//! A pretend server with an application on it, since `turbocord-server` has
//! none: commands, buttons, menus, layouts and forms, answered as Discord does.
//! It also stands in for the GIF providers, see `TURBOCORD_DEV_GIFS`.

use super::manage::{self, Manage};
use super::people;
use anyhow::Result;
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
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::{net::TcpListener, sync::broadcast};
use turbocord_core::{Snowflake, clock};

const ME: &str = "1";
const BOT: &str = "50";
/// What the voice message says.
const TONE: &[u8] = include_bytes!("../../../audio/tests/data/tone.ogg");
const GUILD: &str = "10";
const BUTTONS: u64 = 11;
const LAYOUTS: u64 = 12;
const COMMANDS: u64 = 13;
/// The only account, whose token is no secret.
pub const TOKEN: &str = "pretend-token";

struct Lab {
    origin: String,
    messages: Mutex<HashMap<u64, Vec<Value>>>,
    last: Mutex<u64>,
    push: broadcast::Sender<Value>,
    manage: Manage,
}

pub async fn serve(port: u16) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let origin = format!("http://127.0.0.1:{port}");
    let lab = Arc::new(Lab {
        origin: origin.clone(),
        messages: Mutex::default(),
        last: Mutex::default(),
        push: broadcast::channel(64).0,
        manage: Manage::new(),
    });
    for (channel, message) in lab.history() {
        lab.write(channel, BOT, message);
    }
    for (channel, author, message) in people::history() {
        lab.write(channel, author, message);
    }
    println!("ready on {origin}: log in as loic with the token {TOKEN}");
    let app = Router::new().fallback(handle).with_state(lab);
    axum::serve(listener, app).with_graceful_shutdown(async { _ = tokio::signal::ctrl_c().await }).await?;
    Ok(())
}

fn user(id: &str) -> Value {
    let name = match id {
        ME => "loic",
        BOT => "Helper",
        "2" => "ana",
        _ => people::name(id).unwrap_or("omar"),
    };
    people::dress(json!({ "id": id, "username": name, "bot": id == BOT }), GUILD)
}

fn button(style: u8, label: &str, id: &str) -> Value {
    json!({ "type": 2, "style": style, "label": label, "custom_id": id })
}

fn row(components: Value) -> Value {
    json!({ "type": 1, "components": components })
}

fn options(count: usize) -> Value {
    let one = |i: usize| {
        json!({ "label": format!("Choice {i}"), "value": format!("v{i}"),
        "description": (i % 2 == 1).then_some("With a few words about it"), "emoji": { "name": "🍕" } })
    };
    (1..=count).map(one).collect()
}

fn form() -> Value {
    json!([
        row(json!([{ "type": 4, "custom_id": "name", "style": 1, "label": "Your name", "min_length": 2, "max_length": 20, "placeholder": "As your friends call you" }])),
        { "type": 10, "content": "**A few questions**, answered by nobody." },
        { "type": 18, "label": "Why?", "description": "In a few sentences", "component":
            { "type": 4, "custom_id": "why", "style": 2, "required": false, "max_length": 300 } },
        { "type": 18, "label": "Favourite", "component": { "type": 3, "custom_id": "pick", "options": options(4), "placeholder": "Choose" } },
        { "type": 18, "label": "How often?", "component": { "type": 21, "custom_id": "often", "options": [
            { "label": "Every day", "value": "day" }, { "label": "Sometimes", "value": "some", "default": true } ] } },
        { "type": 18, "label": "Toppings", "component": { "type": 22, "custom_id": "tops", "required": false, "options": options(3) } },
        { "type": 18, "label": "I agree with the rules", "component": { "type": 23, "custom_id": "agree" } },
    ])
}

impl Lab {
    fn history(&self) -> Vec<(u64, Value)> {
        let picture = |n: u8| json!({ "url": format!("{}/pictures/{n}.png", self.origin), "proxy_url": format!("{}/pictures/{n}.png", self.origin), "width": 480, "height": 320 });
        let menus = [
            row(json!([{ "type": 3, "custom_id": "one", "placeholder": "One choice", "options": options(5) }])),
            row(
                json!([{ "type": 3, "custom_id": "many", "placeholder": "Up to three", "min_values": 1, "max_values": 3, "options": options(12) }]),
            ),
            row(json!([{ "type": 5, "custom_id": "people", "placeholder": "Someone" }])),
            row(json!([{ "type": 6, "custom_id": "roles", "placeholder": "A role", "max_values": 2 }])),
            row(json!([{ "type": 8, "custom_id": "places", "placeholder": "A channel" }])),
        ];
        let layout = json!({ "type": 17, "accent_color": 0x2ECC71, "components": [
            { "type": 10, "content": "## Release 0.3\nWritten with **components v2**, from <@50>." },
            { "type": 14, "divider": true, "spacing": 1 },
            { "type": 9, "components": [{ "type": 10, "content": "### Notes\nA section with its picture on the right, and a text long enough to need several lines in a narrow window." }],
              "accessory": { "type": 11, "media": picture(1), "description": "Hills" } },
            { "type": 9, "components": [{ "type": 10, "content": "Another one, with a button" }], "accessory": button(2, "Details", "ok") },
            { "type": 12, "items": [{ "media": picture(2) }, { "media": picture(3), "spoiler": true }, { "media": picture(4) }] },
            { "type": 99, "from": "the future" },
            row(json!([button(1, "Install", "ok"), { "type": 2, "style": 5, "label": "Website", "url": "https://example.org" }])),
        ] });
        vec![
            (
                BUTTONS,
                json!({ "content": "Every kind of button:", "components": [
                row(json!([button(1, "Primary", "ok"), button(2, "Secondary", "ok2"), button(3, "Success", "ok3"), button(4, "Danger", "ok4"),
                    { "type": 2, "style": 5, "label": "Link", "url": "https://example.org" }])),
                row(json!([button(2, "Slow answer", "slow"), button(4, "Fails", "fail"), button(1, "Opens a form", "form"),
                    { "type": 2, "style": 2, "emoji": { "name": "🎉" }, "custom_id": "party" },
                    { "type": 2, "style": 1, "label": "Disabled", "custom_id": "no", "disabled": true }])),
            ] }),
            ),
            (BUTTONS, json!({ "content": "And of menu:", "components": menus })),
            (
                BUTTONS,
                json!({ "content": "What nobody understands does no harm:", "components": [
                    { "type": 1, "components": [{ "type": 42 }, button(2, "Still here", "ok")] },
                    { "type": 3, "custom_id": 12, "options": "none" }, 7, { "type": 1, "components": null },
                ] }),
            ),
            (
                LAYOUTS,
                json!({ "flags": 1 << 15, "components": [{ "type": 10, "content": "Before the container" }, layout] }),
            ),
            (
                LAYOUTS,
                json!({ "flags": 1 << 15, "components": [{ "type": 17, "spoiler": true, "components": [{ "type": 10, "content": "A hidden container" }] }] }),
            ),
            (COMMANDS, json!({ "content": "Type `/` to see what I can do." })),
            (
                COMMANDS,
                json!({ "content": "", "flags": 1 << 13, "attachments": [
                { "id": "1", "filename": "voice-message.ogg", "content_type": "audio/ogg", "size": TONE.len(), "duration_secs": 1.0,
                  "url": format!("{}/sounds/tone.ogg", self.origin), "waveform": "AAYQIEBggKDA4P/gwKCAYEBgoP/AgEAgIEBggMD/oGBAIBAgQGCAoMDggEAgEAYA" }] }),
            ),
            (
                COMMANDS,
                json!({ "content": "", "attachments": [
                { "id": "2", "filename": "a-song.mp3", "content_type": "audio/mpeg", "size": 4_800_000, "url": format!("{}/pictures/2.png", self.origin) }] }),
            ),
        ]
    }

    /// Adds a message and announces it.
    fn write(&self, channel: u64, author: &str, mut message: Value) -> Value {
        let id = {
            let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            *last = Snowflake::from_timestamp_ms(clock::now_ms()).0.max(*last + 1);
            *last
        };
        // The private ones are numbered from 20.
        let guild = (channel < 20).then_some(GUILD);
        let fixed = json!({ "id": id.to_string(), "channel_id": channel.to_string(), "guild_id": guild, "type": 0,
            "author": user(author), "timestamp": clock::to_iso(clock::now_ms()) });
        for (key, value) in fixed.as_object().into_iter().flatten() {
            message[key] = value.clone();
        }
        if author == BOT {
            message["application_id"] = BOT.into();
        }
        self.messages.lock().unwrap_or_else(PoisonError::into_inner).entry(channel).or_default().push(message.clone());
        self.dispatch("MESSAGE_CREATE", message.clone());
        message
    }

    fn dispatch(&self, name: &str, data: Value) {
        let _ = self.push.send(json!({ "op": 0, "s": 5, "t": name, "d": data }));
    }

    fn ready(&self) -> Value {
        let channel = |id: u64, name: &str| {
            let messages = self.messages.lock().unwrap_or_else(PoisonError::into_inner);
            let last = messages.get(&id).and_then(|m| m.last()).map(|m| m["id"].clone());
            json!({ "id": id.to_string(), "type": 0, "name": name, "position": id, "last_message_id": last })
        };
        let last = |id: u64| {
            let messages = self.messages.lock().unwrap_or_else(PoisonError::into_inner);
            messages.get(&id).and_then(|m| m.last()).map_or(Value::Null, |m| m["id"].clone())
        };
        let role = |id: &str, name: &str, color: u32, permissions: &str| json!({ "id": id, "name": name, "color": color, "permissions": permissions, "position": 1 });
        let (club, newcomer) = manage::club();
        let mut ready = json!({
            "v": 9, "session_id": "lab", "user": user(ME),
            "guilds": [{
                "stickers": (1..=9).map(|i| json!({ "id": format!("7{i}"), "name": format!("Landscape {i}"), "format_type": 1 })).collect::<Value>(),
                "emojis": [{ "id": "81", "name": "hills" }, { "id": "82", "name": "dunes" }],
                "features": self.manage.features(), "premium_tier": 3,
                "id": GUILD, "name": "Bot lab", "owner_id": ME, "joined_at": "2015-01-01T00:00:00Z", "member_count": 4,
                "roles": [role(GUILD, "@everyone", 0, "0"), role("20", "Cooks", 0xE67E22, "0"), role("21", "Guests", 0x3498DB, "0")],
                "channels": [channel(BUTTONS, "buttons"), channel(LAYOUTS, "layouts"), channel(COMMANDS, "commands")],
            }, club],
            "merged_members": [[{ "user_id": ME, "roles": ["20"] }, { "user_id": BOT, "roles": [] }, { "user_id": "2", "roles": ["21"] }, { "user_id": "3", "roles": [] }], [newcomer]],
            "users": [user(ME), user(BOT), user("2"), user("3")],
            "read_state": [], "user_guild_settings": [], "private_channels": [], "relationships": [],
        });
        people::furnish(&mut ready, user, last);
        ready
    }

    fn commands() -> Value {
        let option = |kind: u8, name: &str, required: bool| json!({ "type": kind, "name": name, "description": format!("The {name}"), "required": required });
        let mut size = option(3, "size", true);
        size["choices"] =
            json!([{ "name": "Small", "value": "s" }, { "name": "Large", "value": "l", "name_localized": "Grande" }]);
        let mut city = option(3, "city", true);
        city["autocomplete"] = true.into();
        let mut count = option(4, "count", false);
        (count["min_value"], count["max_value"]) = (1.into(), 10.into());
        let command = |id: u32, kind: u8, app: &str, name: &str, options: Value| {
            json!({ "id": id.to_string(), "application_id": app, "version": "1", "type": kind, "name": name,
                "description": if kind == 1 { format!("Shows what {name} does") } else { String::new() }, "options": options })
        };
        json!({
            "applications": [{ "id": BOT, "name": "Helper" }, { "id": "60", "name": "Weather" }],
            "application_commands": [
                command(100, 1, BOT, "pizza", json!([size, count, option(5, "delivery", false), option(3, "note", false)])),
                command(101, 1, "60", "weather", json!([city])),
                command(102, 1, BOT, "give", json!([option(6, "person", true), option(8, "role", true), option(7, "channel", false)])),
                command(103, 1, BOT, "form", json!([])),
                command(104, 1, BOT, "upload", json!([option(11, "file", true), option(3, "title", false)])),
                command(105, 1, BOT, "config", json!([
                    { "type": 1, "name": "show", "description": "Shows the settings", "options": [] },
                    { "type": 2, "name": "set", "description": "Changes them", "options": [
                        { "type": 1, "name": "colour", "description": "The colour", "options": [option(3, "value", true)] } ] },
                ])),
                command(106, 1, BOT, "broken", json!([])),
                command(107, 3, BOT, "Translate", json!([])),
                command(108, 2, BOT, "Say hello", json!([])),
            ],
        })
    }

    async fn interact(&self, body: Value) {
        let (nonce, data) = (&body["nonce"], &body["data"]);
        let channel = body["channel_id"].as_str().and_then(|c| c.parse().ok()).unwrap_or(COMMANDS);
        let outcome = |name: &str| self.dispatch(name, json!({ "id": "900", "nonce": nonce }));
        let modal = || {
            self.dispatch(
                "INTERACTION_MODAL_CREATE",
                json!({ "id": "901", "channel_id": channel.to_string(), "application": { "id": BOT, "name": "Helper" },
                "nonce": nonce, "custom_id": "questions", "title": "A few questions", "components": form() }),
            );
        };
        let answer = |content: String| {
            outcome("INTERACTION_SUCCESS");
            self.write(channel, BOT, json!({ "content": content }));
        };
        let name = data["custom_id"].as_str().or(data["name"].as_str()).unwrap_or_default();
        match (body["type"].as_u64(), name) {
            (Some(4), _) => {
                let typed = data["options"][0]["value"].as_str().unwrap_or_default().to_lowercase();
                let cities = ["Paris", "Lyon", "Lille", "Marseille", "Montréal", "Bruxelles"];
                let found = cities.into_iter().filter(|c| c.to_lowercase().contains(&typed));
                let choices: Value = found.map(|c| json!({ "name": c, "value": c })).collect();
                self.dispatch(
                    "APPLICATION_COMMAND_AUTOCOMPLETE_RESPONSE",
                    json!({ "nonce": nonce, "choices": choices }),
                );
            }
            (_, "form") => {
                outcome("INTERACTION_SUCCESS");
                modal();
            }
            (_, "fail" | "broken") => {
                tokio::time::sleep(Duration::from_millis(800)).await;
                outcome("INTERACTION_FAILURE");
            }
            (_, "slow") => {
                tokio::time::sleep(Duration::from_secs(3)).await;
                answer("Sorry for the wait.".to_owned());
            }
            _ => answer(format!("Received:\n```json\n{:#}\n```", without_empty(data.clone()))),
        }
    }
}

/// Keeps the answers short.
fn without_empty(mut data: Value) -> Value {
    if let Some(data) = data.as_object_mut() {
        data.retain(|key, v| {
            !matches!(key.as_str(), "id" | "version") && !v.is_null() && v.as_array().is_none_or(|a| !a.is_empty())
        });
    }
    data
}

async fn gateway(lab: Arc<Lab>, mut socket: WebSocket) {
    let mut pushed = lab.push.subscribe();
    let text = |v: Value| Frame::text(v.to_string());
    let _ = socket.send(text(json!({ "op": 10, "d": { "heartbeat_interval": 45_000 } }))).await;
    loop {
        let reply = tokio::select! {
            frame = socket.recv() => {
                let Some(Ok(frame)) = frame else { return };
                let Frame::Text(frame) = frame else { continue };
                let frame: Value = serde_json::from_str(&frame).unwrap_or_default();
                match frame["op"].as_u64() {
                    Some(1) => json!({ "op": 11 }),
                    Some(2) => json!({ "op": 0, "s": 1, "t": "READY", "d": lab.ready() }),
                    Some(6) => json!({ "op": 9, "d": false }),
                    // Whatever part was asked for: there are few people.
                    Some(14 | 37) => {
                        json!({ "op": 0, "s": 2, "t": "GUILD_MEMBER_LIST_UPDATE", "d": people::members(GUILD, user) })
                    }
                    _ => continue,
                }
            }
            Ok(push) = pushed.recv() => push,
        };
        let _ = socket.send(text(reply)).await;
    }
}

/// Both providers, told apart by the start of their addresses.
fn gifs(lab: &Lab, path: &str, query: &str) -> Option<Value> {
    let parameter = |name: &str| query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
    let picture = |n: usize| format!("{}/pictures/{}.png", lab.origin, n % 200);
    let seed = parameter("q").map_or(0, |q| q.bytes().map(usize::from).sum::<usize>());
    if path.starts_with("/v1/gifs/") {
        let offset: usize = parameter("offset")?.parse().ok()?;
        let size = |url: String| json!({ "url": url, "width": "480", "height": "320" });
        let gif = |i: usize| json!({ "id": format!("g{i}"), "title": format!("Giphy {i}"), "images": { "original": size(picture(seed + i)), "fixed_width": size(picture(seed + i)) } });
        let data: Value = (offset..offset + 25).map(gif).collect();
        return Some(json!({ "data": data, "pagination": { "offset": offset, "count": 25, "total_count": 80 } }));
    }
    if path.starts_with("/api/v1/") && path.contains("/gifs/") {
        let page: usize = parameter("page").and_then(|p| p.parse().ok()).unwrap_or(1);
        let size = |url: String| json!({ "gif": { "url": url, "width": 480, "height": 320 }, "webp": { "url": url, "width": 480, "height": 320 } });
        let gif = |i: usize| json!({ "slug": format!("k{i}"), "title": format!("Klipy {i}"), "file": { "hd": size(picture(seed + i)), "md": size(picture(seed + i)), "sm": size(picture(seed + i)), "xs": size(picture(seed + i)) } });
        let data: Value = (page * 24..page * 24 + 24).map(|i| gif(i + 60)).collect();
        return Some(json!({ "result": true, "data": { "data": data, "current_page": page, "has_next": page < 3 } }));
    }
    None
}

async fn handle(State(lab): State<Arc<Lab>>, request: Request) -> Response {
    let (mut parts, body) = request.into_parts();
    let full = parts.uri.path().to_owned();
    let query = parts.uri.query().unwrap_or_default().to_owned();
    if full.starts_with("/gateway") {
        return match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
            Ok(socket) => socket.on_upgrade(move |socket| gateway(lab, socket)),
            Err(e) => e.into_response(),
        };
    }
    if let Some(picture) = people::picture(&full, &query) {
        return ([("content-type", "image/png")], picture).into_response();
    }
    if full.starts_with("/sounds/") {
        return ([("content-type", "audio/ogg")], TONE).into_response();
    }
    let pictures = ["/pictures/", "/stickers/", "/emojis/"];
    let picture = pictures.iter().find_map(|p| full.strip_prefix(p)).and_then(|n| n.split('.').next());
    if let Some(seed) = picture {
        let seed = seed.parse().unwrap_or(0);
        return ([("content-type", "image/png")], super::picture(seed, 480, 320)).into_response();
    }
    let answer = |status: StatusCode, body: Value| (status, body.to_string()).into_response();
    let based = |url: String| json!({ "baseUrl": url });
    if full == "/.well-known/spacebar/client" {
        let gateway = format!("{}/gateway", lab.origin.replace("http", "ws"));
        return answer(
            StatusCode::OK,
            json!({ "api": based(format!("{}/api/v9", lab.origin)), "cdn": based(lab.origin.clone()), "gateway": based(gateway) }),
        );
    }
    if let Some(found) = gifs(&lab, &full, &query) {
        return answer(StatusCode::OK, found);
    }
    let path = full.trim_start_matches("/api").trim_start_matches("/v9");
    if path == "/policies/instance" {
        return answer(StatusCode::OK, json!({ "instanceName": "Bot lab" }));
    }
    if parts.headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(TOKEN) {
        return answer(StatusCode::UNAUTHORIZED, json!({ "code": 0, "message": "401: Unauthorized" }));
    }
    let raw = to_bytes(body, 64 << 20).await.unwrap_or_default();
    let body: Value = serde_json::from_slice(&raw).unwrap_or_default();
    let segments: Vec<_> = path.split('/').skip(1).collect();
    if let Some((found, told)) = people::change(parts.method.as_str(), &segments, &query, &body, user) {
        for (name, data) in told {
            lab.dispatch(name, data);
        }
        return if found.is_null() { StatusCode::NO_CONTENT.into_response() } else { answer(StatusCode::OK, found) };
    }
    if let Some(outcome) = lab.manage.answer(parts.method.as_str(), &segments, &body) {
        outcome.events.into_iter().for_each(|(name, data)| lab.dispatch(name, data));
        let status = StatusCode::from_u16(outcome.status).unwrap_or(StatusCode::OK);
        return if outcome.body.is_null() { status.into_response() } else { answer(status, outcome.body) };
    }
    let found = match (parts.method.as_str(), segments.as_slice()) {
        ("GET", ["users", "@me"]) => user(ME),
        ("GET", ["users", "@me", "settings"]) => json!({ "status": "online" }),
        ("GET", ["users", id, "profile"]) => json!({ "user": user(id), "user_profile": {} }),
        ("GET", [_, _, "application-command-index"]) => Lab::commands(),
        ("GET", ["channels", channel, "messages"]) => {
            let messages = lab.messages.lock().unwrap_or_else(PoisonError::into_inner);
            let all = channel.parse().ok().and_then(|c| messages.get(&c)).cloned().unwrap_or_default();
            if query.contains("before=") { json!([]) } else { all.into_iter().rev().take(50).collect() }
        }
        ("POST", ["channels", channel, "messages"]) => {
            let stickers = body["sticker_ids"].as_array().into_iter().flatten();
            let stickers: Value =
                stickers.map(|id| json!({ "id": id, "name": "Landscape", "format_type": 1 })).collect();
            let sent = json!({ "sticker_items": stickers, "content": body["content"], "nonce": body["nonce"], "flags": body["flags"].as_u64().unwrap_or(0) });
            lab.write(channel.parse().unwrap_or(COMMANDS), ME, sent)
        }
        ("POST", ["interactions"]) => {
            if body.is_null() {
                lab.write(COMMANDS, BOT, json!({ "content": format!("Received a file: {} bytes in all", raw.len()) }));
            } else {
                tokio::spawn(async move { lab.interact(body).await });
            }
            return StatusCode::NO_CONTENT.into_response();
        }
        ("GET" | "POST", _) => return answer(StatusCode::NOT_FOUND, json!({ "code": 0, "message": "404: Not Found" })),
        _ => return StatusCode::NO_CONTENT.into_response(),
    };
    answer(StatusCode::OK, found)
}
