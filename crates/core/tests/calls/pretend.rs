//! Gives our server what only official Discord has: a soundboard and stages. It stands in front of the
//! real server, passes everything on, and answers the rest as the documentation says Discord does.
//! Calls are real. Also used by `crates/app/examples/demo.rs`.

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{
        FromRequestParts, Request, State,
        ws::{Message as Frame, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::{net::TcpListener, sync::broadcast};
use tokio_tungstenite::tungstenite::Message as Passed;

/// A tone of 440 Hz, one second long.
const TONE: &[u8] = include_bytes!("../../../audio/tests/data/tone.mp3");

#[derive(Default)]
struct World {
    /// The accounts behind the tokens.
    users: HashMap<String, String>,
    /// The voice channels that are stages.
    stages: Vec<String>,
    /// The last place of each person, as our server tells it.
    places: HashMap<String, Value>,
    /// Who may speak on a stage, and since when they ask.
    parts: HashMap<String, (bool, Value)>,
    live: Vec<Value>,
    sounds: HashMap<String, Vec<Value>>,
    /// What was asked, as `METHOD path body`.
    seen: Vec<String>,
    next: u64,
}

struct Shared {
    upstream: u16,
    origin: String,
    world: Mutex<World>,
    /// To every connection.
    push: broadcast::Sender<Value>,
    http: reqwest::Client,
}

#[derive(Clone)]
pub struct Pretend {
    shared: Arc<Shared>,
    pub port: u16,
}

impl Pretend {
    /// In front of the server of that port, on `port`, or any if it is 0.
    pub async fn start(upstream: u16, port: u16) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared {
            upstream,
            origin: format!("http://127.0.0.1:{port}"),
            world: Mutex::default(),
            push: broadcast::channel(256).0,
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
        });
        let app = Router::new().fallback(handle).with_state(shared.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { shared, port }
    }

    /// Makes a voice channel a stage, for who connects from now on.
    pub fn stage(&self, channel: &str) {
        self.shared.world().stages.push(channel.to_owned());
    }

    pub fn sounds(&self, guild: &str, sounds: Value) {
        let mut sounds: Vec<_> = sounds.as_array().cloned().unwrap_or_default();
        sounds.iter_mut().for_each(|sound| sound["guild_id"] = guild.into());
        self.shared.world().sounds.insert(guild.to_owned(), sounds);
    }

    #[allow(dead_code, reason = "the demonstration asks nothing")]
    pub fn seen(&self, line: &str) -> usize {
        self.shared.world().seen.iter().filter(|seen| seen.starts_with(line)).count()
    }
}

pub fn default_sounds() -> Value {
    let sound = |(i, (name, emoji)): (usize, (&str, &str))| {
        json!({ "sound_id": (i + 1).to_string(), "name": name, "emoji_name": emoji, "emoji_id": null,
            "volume": 1.0, "available": true })
    };
    let all = [
        ("quack", "🦆"),
        ("airhorn", "📢"),
        ("cricket", "🦗"),
        ("golf clap", "👏"),
        ("sad horn", "🎺"),
        ("ba dum tss", "🥁"),
    ];
    all.into_iter().enumerate().map(sound).collect()
}

impl Shared {
    fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, name: &str, data: Value) {
        let _ = self.push.send(json!({ "op": 0, "s": 1, "t": name, "d": data }));
    }

    /// Our own addresses instead of those of the server, and what it does not know.
    fn rewrite(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for scheme in ["http", "ws"] {
            text =
                text.replace(&format!("{scheme}://127.0.0.1:{}", self.upstream), &self.origin.replace("http", scheme));
        }
        text
    }

    /// An event of the server, as Discord would have told it. Places on a stage begin in the audience.
    fn event(&self, mut frame: Value, token: &str) -> Value {
        let name = frame["t"].as_str().unwrap_or_default().to_owned();
        let mut world = self.world();
        if name == "READY" {
            let user = frame["d"]["user"]["id"].as_str().unwrap_or_default().to_owned();
            world.users.insert(token.to_owned(), user);
        }
        let d = &mut frame["d"];
        match name.as_str() {
            "READY" => {
                for guild in d["guilds"].as_array_mut().into_iter().flatten() {
                    world.guild(guild);
                }
            }
            "GUILD_CREATE" => world.guild(d),
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => world.channel(d),
            "VOICE_STATE_UPDATE" => world.place(d),
            _ => {}
        }
        frame
    }
}

impl World {
    fn guild(&mut self, guild: &mut Value) {
        for channel in guild["channels"].as_array_mut().into_iter().flatten() {
            self.channel(channel);
        }
        let id = guild["id"].clone();
        for state in guild["voice_states"].as_array_mut().into_iter().flatten() {
            state["guild_id"] = id.clone();
            self.place(state);
        }
        let live = self.live.iter().filter(|stage| stage["guild_id"] == id).cloned();
        guild["stage_instances"] = live.collect();
    }

    fn channel(&self, channel: &mut Value) {
        if self.stages.iter().any(|stage| channel["id"] == stage.as_str()) {
            channel["type"] = 13.into();
        }
    }

    fn place(&mut self, state: &mut Value) {
        let user = state["user_id"].as_str().unwrap_or_default().to_owned();
        if !self.stages.iter().any(|stage| state["channel_id"] == stage.as_str()) {
            self.parts.remove(&user);
            self.places.remove(&user);
            return;
        }
        let (suppress, asks) = self.parts.entry(user.clone()).or_insert((true, Value::Null));
        (state["suppress"], state["request_to_speak_timestamp"]) = ((*suppress).into(), asks.clone());
        self.places.insert(user, state.clone());
    }

    /// Everybody is told of a change of part.
    fn change(&mut self, user: &str, part: (bool, Value)) -> Option<Value> {
        let mut state = self.places.get(user)?.clone();
        self.parts.insert(user.to_owned(), part);
        self.place(&mut state);
        Some(state)
    }
}

async fn handle(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let (mut parts, body) = request.into_parts();
    let path = parts.uri.path().to_owned();
    if parts.headers.contains_key("upgrade") {
        let query = parts.uri.query().unwrap_or_default();
        // Calls go to the server itself, and compressed events could not be read here.
        let query: Vec<_> = query.split('&').filter(|part| !part.starts_with("compress")).collect();
        let address = format!("ws://127.0.0.1:{}{path}?{}", shared.upstream, query.join("&"));
        return match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
            Ok(socket) => socket.on_upgrade(move |socket| gateway(shared, socket, address)),
            Err(error) => error.into_response(),
        };
    }
    let body = to_bytes(body, 64 << 20).await.unwrap_or_default();
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    match answer(&shared, &parts, &path, &asked) {
        Some(answer) => answer,
        None => pass(&shared, parts, body.into()).await,
    }
}

/// What the server does not know. `None` for the rest.
fn answer(shared: &Shared, parts: &Parts, path: &str, asked: &Value) -> Option<Response> {
    let path = path.trim_start_matches("/api").trim_start_matches("/v9").to_owned();
    let segments: Vec<_> = path.split('/').skip(1).collect();
    let said = |value: Value| Some((StatusCode::OK, value.to_string()).into_response());
    let done = || Some(StatusCode::NO_CONTENT.into_response());
    let refused = |status: u16, code: u32, message: &str| {
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);
        Some((status, json!({ "code": code, "message": message }).to_string()).into_response())
    };
    let mut world = shared.world();
    let token = header(&parts.headers, "authorization");
    let me = world.users.get(&token).cloned().unwrap_or_default();
    let method = parts.method.as_str();
    let known = ["soundboard", "stage-instances", "voice-states"].iter().any(|known| path.contains(known));
    if known {
        world.seen.push(format!("{method} {path} {asked}"));
    }
    match (method, segments.as_slice()) {
        // Like a CDN: whoever asks.
        ("GET", ["soundboard-sounds", _]) => {
            assert!(token.is_empty(), "the token went to the CDN");
            Some(([("content-type", "audio/mpeg")], TONE).into_response())
        }
        _ if known && me.is_empty() => refused(401, 0, "401: Unauthorized"),
        ("GET", ["soundboard-default-sounds"]) => said(default_sounds()),
        ("GET", ["guilds", guild, "soundboard-sounds"]) => {
            let mut sounds = world.sounds.get(*guild).cloned().unwrap_or_default();
            let user = json!({ "id": me, "username": "somebody" });
            sounds.iter_mut().for_each(|sound| sound["user"] = user.clone());
            said(json!({ "items": sounds }))
        }
        ("POST", ["guilds", guild, "soundboard-sounds"]) => {
            world.next += 1;
            let mut sound = asked.clone();
            sound.as_object_mut()?.remove("sound");
            (sound["sound_id"], sound["guild_id"]) = ((9000 + world.next).to_string().into(), (*guild).into());
            world.sounds.entry((*guild).to_owned()).or_default().push(sound.clone());
            shared.tell("GUILD_SOUNDBOARD_SOUND_CREATE", sound.clone());
            said(sound)
        }
        ("PATCH", ["guilds", guild, "soundboard-sounds", id]) => {
            let sound = world.sounds.get_mut(*guild)?.iter_mut().find(|sound| sound["sound_id"] == *id)?;
            for (name, value) in asked.as_object()? {
                sound[name] = value.clone();
            }
            shared.tell("GUILD_SOUNDBOARD_SOUND_UPDATE", sound.clone());
            said(sound.clone())
        }
        ("DELETE", ["guilds", guild, "soundboard-sounds", id]) => {
            world.sounds.get_mut(*guild)?.retain(|sound| sound["sound_id"] != *id);
            shared.tell("GUILD_SOUNDBOARD_SOUND_DELETE", json!({ "guild_id": guild, "sound_id": id }));
            done()
        }
        ("POST", ["channels", channel, "send-soundboard-sound"]) => {
            shared.tell(
                "VOICE_CHANNEL_EFFECT_SEND",
                json!({ "channel_id": channel, "guild_id": null, "user_id": me,
                    "sound_id": asked["sound_id"], "sound_volume": 1, "emoji": null, "animation_type": null }),
            );
            done()
        }
        ("PATCH", ["guilds", _, "voice-states", user]) => {
            let own = *user == "@me";
            let user = if own { me } else { (*user).to_owned() };
            let (mut suppress, mut asks) = world.parts.get(&user).cloned()?;
            if let Some(to) = asked["suppress"].as_bool() {
                // Invited by someone else, a person still has to accept.
                let invited = !own && !to;
                (suppress, asks) = (to, if invited { "2027-01-01T00:00:00.000000+00:00".into() } else { Value::Null });
            }
            if let Some(when) = asked.get("request_to_speak_timestamp") {
                asks = when.clone();
            }
            match world.change(&user, (suppress, asks)) {
                Some(state) => shared.tell("VOICE_STATE_UPDATE", state),
                None => return refused(400, 40032, "Target user is not connected to voice."),
            }
            done()
        }
        ("POST", ["stage-instances"]) => {
            let guild = world.places.values().find(|state| state["channel_id"] == asked["channel_id"]);
            let guild = guild.map(|state| state["guild_id"].clone()).unwrap_or_default();
            let stage = json!({ "id": "77", "guild_id": guild, "channel_id": asked["channel_id"],
                "topic": asked["topic"], "privacy_level": asked["privacy_level"] });
            world.live.push(stage.clone());
            shared.tell("STAGE_INSTANCE_CREATE", stage.clone());
            said(stage)
        }
        ("PATCH", ["stage-instances", channel]) => {
            let stage = world.live.iter_mut().find(|stage| stage["channel_id"] == *channel)?;
            stage["topic"] = asked["topic"].clone();
            shared.tell("STAGE_INSTANCE_UPDATE", stage.clone());
            said(stage.clone())
        }
        ("DELETE", ["stage-instances", channel]) => {
            let index = world.live.iter().position(|stage| stage["channel_id"] == *channel)?;
            shared.tell("STAGE_INSTANCE_DELETE", world.live.remove(index));
            done()
        }
        _ => None,
    }
}

fn header(headers: &HeaderMap, name: &str) -> String {
    headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default().to_owned()
}

async fn pass(shared: &Shared, mut parts: Parts, body: Body) -> Response {
    let path = parts.uri.path_and_query().map(ToString::to_string).unwrap_or_default();
    parts.headers.remove("host");
    parts.headers.remove("accept-encoding");
    let body = to_bytes(body, 64 << 20).await.unwrap_or_default();
    let address = format!("http://127.0.0.1:{}{path}", shared.upstream);
    let asked = shared.http.request(parts.method, address).headers(parts.headers).body(body).send().await;
    let Ok(answered) = asked else { return StatusCode::BAD_GATEWAY.into_response() };
    let (status, headers) = (answered.status(), answered.headers().clone());
    let body = answered.bytes().await.unwrap_or_default();
    let words = header(&headers, "content-type").contains("json");
    let body = match std::str::from_utf8(&body) {
        Ok(text) if words => shared.rewrite(text).into(),
        _ => body,
    };
    let mut response = (status, body).into_response();
    for (name, value) in &headers {
        if name != "content-length" && name != "transfer-encoding" {
            response.headers_mut().insert(name, value.clone());
        }
    }
    response
}

async fn gateway(shared: Arc<Shared>, mut client: WebSocket, address: String) {
    let Ok((mut server, _)) = tokio_tungstenite::connect_async(address).await else { return };
    let mut pushed = shared.push.subscribe();
    let mut token = String::new();
    loop {
        tokio::select! {
            frame = client.recv() => {
                let Some(Ok(frame)) = frame else { break };
                let Frame::Text(text) = frame else { continue };
                let frame: Value = serde_json::from_str(&text).unwrap_or_default();
                if let Some(given) = frame["d"]["token"].as_str() {
                    token = given.to_owned();
                }
                // The server does not know this one.
                if frame["op"] == 31 {
                    for guild in frame["d"]["guild_ids"].as_array().into_iter().flatten() {
                        let sounds = guild.as_str().and_then(|guild| shared.world().sounds.get(guild).cloned());
                        let told = json!({ "guild_id": guild, "soundboard_sounds": sounds.unwrap_or_default() });
                        let told = json!({ "op": 0, "s": 1, "t": "SOUNDBOARD_SOUNDS", "d": told });
                        if client.send(Frame::text(told.to_string())).await.is_err() {
                            return;
                        }
                    }
                    continue;
                }
                if server.send(Passed::text(text.as_str())).await.is_err() {
                    break;
                }
            }
            frame = server.next() => {
                let Some(Ok(frame)) = frame else { break };
                let Passed::Text(text) = frame else { continue };
                let text = shared.rewrite(&text);
                let frame: Value = serde_json::from_str(&text).unwrap_or_default();
                let frame = shared.event(frame, &token);
                if client.send(Frame::text(frame.to_string())).await.is_err() {
                    break;
                }
            }
            Ok(frame) = pushed.recv() => {
                // Before who they are is known, nothing is for them.
                if shared.world().users.contains_key(&token)
                    && client.send(Frame::text(frame.to_string())).await.is_err()
                {
                    break;
                }
            }
        }
    }
}
