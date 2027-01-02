mod common;

use common::*;
use flate2::{Compress, Compression, FlushCompress};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::{Instant, timeout},
};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request, Response},
        protocol::CloseFrame,
    },
};
use turbocord_client::*;
use turbocord_model::{
    Event, Snowflake, Status as Presence,
    gateway::{StreamKey, UpdateVoiceState},
};
use zstd::stream::raw::{Encoder, InBuffer, Operation, OutBuffer};

struct Server(TcpListener);

enum Packer {
    None,
    Zlib(Compress),
    Zstd(Encoder<'static>),
}

/// The server's side of one connection.
struct Peer {
    socket: WebSocketStream<TcpStream>,
    query: String,
    packer: Packer,
}

impl Server {
    async fn new() -> Self {
        Self(TcpListener::bind("127.0.0.1:0").await.unwrap())
    }

    fn url(&self) -> String {
        format!("ws://{}/", self.0.local_addr().unwrap())
    }

    fn endpoints(&self) -> Endpoints {
        endpoints("http://127.0.0.1:9", &self.url())
    }

    async fn connect(&self, options: GatewayOptions) -> (GatewayHandle, mpsc::Receiver<GatewayEvent>) {
        let token = Token::new(TOKEN).unwrap();
        GatewayHandle::spawn(&tokio::runtime::Handle::current(), &self.endpoints(), token, options)
    }

    /// Accepts a connection without saying anything.
    async fn silent(&self) -> Peer {
        let (stream, _) = timeout(Duration::from_secs(10), self.0.accept()).await.expect("no connection").unwrap();
        let mut query = String::new();
        let read = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
            query = request.uri().query().unwrap_or_default().to_owned();
            assert_eq!(request.headers()["user-agent"], USER_AGENT);
            assert!(!request.headers().contains_key("origin"));
            Ok(response)
        };
        let socket = accept_hdr_async(stream, read).await.unwrap();
        Peer { socket, query, packer: Packer::None }
    }

    async fn accept(&self, heartbeat: u64) -> Peer {
        let mut peer = self.silent().await;
        peer.hello(heartbeat).await;
        peer
    }
}

impl Peer {
    async fn hello(&mut self, heartbeat: u64) {
        self.send(json!({ "op": 10, "d": { "heartbeat_interval": heartbeat } })).await;
    }

    async fn send(&mut self, frame: Value) {
        let text = frame.to_string();
        let message = match &mut self.packer {
            Packer::None => Message::text(text),
            Packer::Zlib(context) => {
                let mut out = Vec::with_capacity(text.len() + 1024);
                context.compress_vec(text.as_bytes(), &mut out, FlushCompress::Sync).unwrap();
                Message::binary(out)
            }
            Packer::Zstd(context) => {
                let mut out = Vec::with_capacity(text.len() + 1024);
                context.run(&mut InBuffer::around(text.as_bytes()), &mut OutBuffer::around(&mut out)).unwrap();
                let filled = out.len();
                context.flush(&mut OutBuffer::around_pos(&mut out, filled)).unwrap();
                Message::binary(out)
            }
        };
        self.socket.send(message).await.unwrap();
    }

    async fn dispatch(&mut self, sequence: u64, name: &str, data: Value) {
        self.send(json!({ "op": 0, "s": sequence, "t": name, "d": data })).await;
    }

    /// The next frame with this operation, acknowledging heartbeats met on the way.
    async fn expect(&mut self, op: u8) -> Value {
        loop {
            let frame = self.read().await;
            if frame["op"] == 1 {
                self.send(json!({ "op": 11 })).await;
            }
            if frame["op"] == op {
                return frame["d"].clone();
            }
        }
    }

    /// The same, leaving heartbeats without an answer.
    async fn next(&mut self, op: u8) -> Value {
        loop {
            let frame = self.read().await;
            if frame["op"] == op {
                return frame["d"].clone();
            }
        }
    }

    async fn read(&mut self) -> Value {
        loop {
            let message = timeout(Duration::from_secs(10), self.socket.next()).await.expect("nothing received");
            if let Message::Text(text) = message.expect("connection closed").unwrap() {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }

    async fn ready(&mut self, extra: Value) -> Value {
        let identify = self.expect(2).await;
        let mut ready = json!({ "v": 9, "session_id": "the-session", "user": { "id": "1", "username": "loic" } });
        ready.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        self.dispatch(1, "READY", ready).await;
        identify
    }

    async fn close(mut self, code: u16) {
        self.socket.close(Some(CloseFrame { code: code.into(), reason: "".into() })).await.unwrap();
        while let Some(Ok(_)) = self.socket.next().await {}
    }

    /// The code the client left with.
    async fn left(&mut self) -> Option<u16> {
        loop {
            match timeout(Duration::from_secs(10), self.socket.next()).await.expect("still connected") {
                Some(Ok(Message::Close(frame))) => return frame.map(|f| f.code.into()),
                Some(Ok(_)) => {}
                _ => return None,
            }
        }
    }
}

type Events = mpsc::Receiver<GatewayEvent>;

async fn next(events: &mut Events) -> GatewayEvent {
    timeout(Duration::from_secs(10), events.recv()).await.expect("no event").expect("no more events")
}

/// Skips everything until `pick` recognizes something.
async fn until<T>(events: &mut Events, pick: impl Fn(GatewayEvent) -> Option<T>) -> T {
    loop {
        if let Some(found) = pick(next(events).await) {
            return found;
        }
    }
}

async fn online(events: &mut Events) -> bool {
    until(events, |e| if let GatewayEvent::Status(Status::Online { resumed }) = e { Some(resumed) } else { None }).await
}

async fn dropped(events: &mut Events) -> DropReason {
    until(events, |e| if let GatewayEvent::Status(Status::Waiting { reason, .. }) = e { Some(reason) } else { None })
        .await
}

async fn content(events: &mut Events) -> String {
    until(events, |e| if let GatewayEvent::Event(Event::MessageCreate(m)) = e { Some(m.content) } else { None }).await
}

#[tokio::test]
async fn identifies_honestly_and_hands_over_events() {
    let server = Server::new().await;
    let records = Arc::new(Records::default());
    let options = GatewayOptions { inspector: Some(records.clone()), locale: Some("fr".into()), presence: None };
    let (handle, mut events) = server.connect(options).await;
    assert!(matches!(next(&mut events).await, GatewayEvent::Status(Status::Connecting)));
    let mut peer = server.accept(200).await;
    assert_eq!(peer.query, "v=9&encoding=json&compress=zstd-stream");
    let identify = peer.ready(json!({ "auth_token": "rotated" })).await;
    assert_eq!(identify["token"], TOKEN);
    assert_eq!(identify["properties"]["browser"], "TurboCord");
    assert_eq!(identify["properties"]["system_locale"], "fr");

    let GatewayEvent::TokenRotated(token) = next(&mut events).await else { panic!() };
    assert_eq!(token.expose(), "rotated");
    assert!(matches!(next(&mut events).await, GatewayEvent::Status(Status::Online { resumed: false })));
    let GatewayEvent::Event(Event::Ready(ready)) = next(&mut events).await else { panic!() };
    assert_eq!((ready.user.username.as_str(), ready.auth_token), ("loic", None));
    assert_eq!(handle.session_id().as_deref(), Some("the-session"));

    // A malformed event is skipped, the connection stays.
    peer.dispatch(2, "MESSAGE_CREATE", json!({ "id": "not a number" })).await;
    peer.dispatch(3, "MESSAGE_CREATE", message(9, "hello")).await;
    assert_eq!(content(&mut events).await, "hello");
    // The heartbeat carries the last sequence.
    while peer.expect(1).await != 3 {}
    tokio::time::sleep(Duration::from_millis(50)).await;
    let counters = handle.counters();
    assert!(counters.latency.is_some() && counters.frames_received >= 4 && counters.bytes_sent > 100);

    let text = format!("{:?}", records.0.lock());
    assert!(text.contains("MESSAGE_CREATE") && text.contains("TurboCord"));
    assert!(!text.contains(TOKEN) && !text.contains("rotated") && !text.contains("the-session"), "{text}");

    drop(handle);
    assert_eq!(peer.left().await, Some(1000));
    let closed = until(&mut events, |e| match e {
        GatewayEvent::Status(Status::Closed(reason)) => Some(reason),
        _ => None,
    });
    assert_eq!(closed.await, CloseReason::Requested);
    assert!(events.recv().await.is_none());
}

#[tokio::test]
async fn compressed_streams() {
    let packers = [Packer::Zstd(Encoder::new(6).unwrap()), Packer::Zlib(Compress::new(Compression::default(), true))];
    for packer in packers {
        let server = Server::new().await;
        let (handle, mut events) = server.connect(GatewayOptions::default()).await;
        let mut peer = server.silent().await;
        peer.packer = packer;
        peer.hello(30_000).await;
        peer.ready(json!({})).await;
        assert!(!online(&mut events).await);
        let long = "é".repeat(100_000);
        for (i, text) in ["one", &long, "three"].into_iter().enumerate() {
            peer.dispatch(i as u64 + 2, "MESSAGE_CREATE", message(9, text)).await;
            assert_eq!(content(&mut events).await, text);
        }
        let counters = handle.counters();
        assert!(counters.bytes_received * 10 < counters.bytes_decompressed, "{counters:?}");
    }
}

#[tokio::test]
async fn another_compression_is_tried_when_one_is_refused() {
    let server = Server::new().await;
    let (_handle, mut events) = server.connect(GatewayOptions::default()).await;
    let peer = server.silent().await;
    assert!(peer.query.ends_with("zstd-stream"));
    peer.close(4002).await;
    let mut peer = server.silent().await;
    assert!(peer.query.ends_with("zlib-stream"));
    peer.packer = Packer::Zlib(Compress::new(Compression::default(), true));
    peer.hello(30_000).await;
    peer.ready(json!({})).await;
    online(&mut events).await;
}

#[tokio::test]
async fn resumes_where_told_from_the_last_sequence() {
    let (server, elsewhere) = (Server::new().await, Server::new().await);
    let (handle, mut events) = server.connect(GatewayOptions::default()).await;
    let mut peer = server.accept(30_000).await;
    peer.ready(json!({ "resume_gateway_url": elsewhere.url() })).await;
    peer.dispatch(7, "MESSAGE_CREATE", message(9, "before")).await;
    assert_eq!(content(&mut events).await, "before");
    // Renewed meanwhile, by changing the password for instance.
    handle.set_token(Token::new("renewed").unwrap());
    peer.send(json!({ "op": 7, "d": null })).await;
    // Leaving with 1000 or 1001 would end the session.
    assert_eq!(peer.left().await, Some(4000));
    assert_eq!(dropped(&mut events).await, DropReason::Moved);

    let mut peer = elsewhere.accept(30_000).await;
    assert_eq!(peer.expect(6).await, json!({ "token": "renewed", "session_id": "the-session", "seq": 7 }));
    peer.dispatch(8, "MESSAGE_CREATE", message(10, "missed")).await;
    peer.dispatch(9, "RESUMED", json!({})).await;
    assert_eq!(content(&mut events).await, "missed");
    assert!(online(&mut events).await);
}

#[tokio::test]
async fn a_refused_resume_becomes_a_new_session() {
    let server = Server::new().await;
    let (_handle, mut events) = server.connect(GatewayOptions::default()).await;
    let mut peer = server.accept(30_000).await;
    peer.ready(json!({})).await;
    online(&mut events).await;
    drop(peer);
    assert_eq!(dropped(&mut events).await, DropReason::Network);
    // What Spacebar always does: same connection, no session.
    let mut peer = server.accept(30_000).await;
    peer.expect(6).await;
    peer.send(json!({ "op": 9, "d": false })).await;
    peer.ready(json!({ "session_id": "another" })).await;
    assert!(!online(&mut events).await);

    // Codes ending the session have the same effect.
    peer.close(4009).await;
    assert_eq!(dropped(&mut events).await, DropReason::Closed(4009));
    let mut peer = server.accept(30_000).await;
    peer.ready(json!({})).await;
    assert!(!online(&mut events).await);
}

#[tokio::test]
async fn a_dead_token_is_not_insisted_on() {
    for (code, expected) in [(4004, CloseReason::TokenRefused), (4012, CloseReason::Incompatible(4012))] {
        let server = Server::new().await;
        let (_handle, mut events) = server.connect(GatewayOptions::default()).await;
        let mut peer = server.accept(30_000).await;
        peer.expect(2).await;
        peer.close(code).await;
        let closed = until(&mut events, |e| match e {
            GatewayEvent::Status(Status::Closed(reason)) => Some(reason),
            _ => None,
        });
        assert_eq!(closed.await, expected);
        assert!(events.recv().await.is_none());
        assert!(timeout(Duration::from_millis(300), server.0.accept()).await.is_err());
    }
}

#[tokio::test]
async fn silent_connections_are_abandoned_and_resumed() {
    let server = Server::new().await;
    let (_handle, mut events) = server.connect(GatewayOptions::default()).await;
    let mut peer = server.accept(200).await;
    peer.ready(json!({})).await;
    online(&mut events).await;
    // From here on nothing is acknowledged.
    assert_eq!(peer.left().await, Some(4000));
    assert_eq!(dropped(&mut events).await, DropReason::Silent);
    server.accept(30_000).await.expect(6).await;
}

#[tokio::test]
async fn a_busy_application_does_not_lose_the_connection() {
    let server = Server::new().await;
    let (_handle, mut events) = server.connect(GatewayOptions::default()).await;
    let mut peer = server.accept(400).await;
    peer.ready(json!({})).await;
    // More than the queue holds, while nobody reads.
    for i in 0..1000 {
        peer.dispatch(i + 2, "MESSAGE_CREATE", message(9, &i.to_string())).await;
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(2000) {
        peer.expect(1).await;
    }
    for i in 0..1000 {
        assert_eq!(content(&mut events).await, i.to_string());
    }
    peer.expect(1).await;
}

#[tokio::test]
async fn an_answer_behind_unread_events_is_not_silence() {
    let server = Server::new().await;
    let (_handle, mut events) = server.connect(GatewayOptions::default()).await;
    let mut peer = server.accept(500).await;
    peer.ready(json!({})).await;
    // The application gets busy between a heartbeat and its answer.
    peer.next(1).await;
    for i in 0..1000 {
        peer.dispatch(i + 2, "MESSAGE_CREATE", message(9, &i.to_string())).await;
    }
    for _ in 0..3 {
        peer.expect(1).await;
    }
    for i in 0..1000 {
        assert_eq!(content(&mut events).await, i.to_string());
    }
    peer.expect(1).await;
}

#[tokio::test]
async fn commands_survive_reconnections_and_are_grouped() {
    let server = Server::new().await;
    let presence = PresenceUpdate { status: Presence::Idle, ..Default::default() };
    let options = GatewayOptions { presence: Some(presence), ..Default::default() };
    let (handle, mut events) = server.connect(options).await;
    // Asked before being connected.
    let subscription =
        GuildSubscription { typing: true, channels: [(Snowflake(5), vec![[0, 99]])].into(), ..Default::default() };
    handle.subscribe(Snowflake(3), GuildSubscription::default());
    handle.subscribe(Snowflake(3), subscription.clone());
    handle.subscribe(Snowflake(4), GuildSubscription { threads: true, ..Default::default() });
    let mut peer = server.accept(30_000).await;
    assert_eq!(peer.ready(json!({})).await["presence"]["status"], "idle");
    let expected = json!({
        "3": { "typing": true, "threads": false, "activities": false, "channels": { "5": [[0, 99]] } },
        "4": { "typing": false, "threads": true, "activities": false, "channels": {} },
    });
    assert_eq!(peer.expect(37).await["subscriptions"], expected);
    online(&mut events).await;

    let mut request = MemberRequest::search(Snowflake(3), "lo", 10);
    request.nonce = Some("n".into());
    handle.request_members(request);
    let expected = json!({ "guild_id": "3", "query": "lo", "limit": 10, "presences": true, "nonce": "n" });
    assert_eq!(peer.expect(8).await, expected);

    let custom = CustomStatus { text: Some("busy".into()), ..Default::default() };
    let presence = PresenceUpdate { status: Presence::Dnd, custom_status: Some(custom), ..Default::default() };
    handle.set_presence(presence);
    let expected = json!({
        "status": "dnd", "since": 0, "afk": false,
        "activities": [{ "name": "Custom Status", "type": 4, "state": "busy" }],
    });
    assert_eq!(peer.expect(3).await, expected);

    let game = Game { name: "Chess".into(), application: Some(Snowflake(77)), since: 1_000 };
    let presence = PresenceUpdate { status: Presence::Dnd, game: Some(game), ..Default::default() };
    handle.set_presence(presence);
    let playing = json!([{ "name": "Chess", "type": 0, "application_id": "77", "timestamps": { "start": 1000 } }]);
    assert_eq!(peer.expect(3).await["activities"], playing);

    handle.unsubscribe(Snowflake(4));
    let nothing = json!({ "typing": false, "threads": false, "activities": false, "channels": {} });
    assert_eq!(peer.expect(37).await, json!({ "subscriptions": { "4": nothing } }));

    peer.close(4009).await;
    let mut peer = server.accept(30_000).await;
    assert_eq!(peer.ready(json!({})).await["presence"]["status"], "dnd");
    assert_eq!(peer.expect(37).await["subscriptions"].as_object().unwrap().keys().collect::<Vec<_>>(), ["3"]);
}

#[tokio::test]
async fn joining_a_call_goes_both_ways_without_showing_its_token() {
    let server = Server::new().await;
    let records = Arc::new(Records::default());
    let options = GatewayOptions { inspector: Some(records.clone()), ..Default::default() };
    let (handle, mut events) = server.connect(options).await;
    let state = |channel: Option<u64>, self_mute| UpdateVoiceState {
        guild_id: Some(Snowflake(5)),
        channel_id: channel.map(Snowflake),
        self_mute,
        ..Default::default()
    };
    // Asked before the connection is there: only the last word counts.
    handle.set_voice_state(state(Some(6), false));
    handle.set_voice_state(state(Some(7), true));
    let mut peer = server.accept(30_000).await;
    peer.ready(json!({})).await;
    let sent = peer.expect(4).await;
    let expected =
        json!({ "guild_id": "5", "channel_id": "7", "self_mute": true, "self_deaf": false, "self_video": false });
    assert_eq!(sent, expected);

    let place = json!({ "guild_id": "5", "channel_id": "7", "user_id": "1", "session_id": "hush-session" });
    peer.dispatch(2, "VOICE_STATE_UPDATE", place).await;
    let to = json!({ "token": "hush-token", "guild_id": "5", "endpoint": "chat.example.org/voice" });
    peer.dispatch(3, "VOICE_SERVER_UPDATE", to).await;
    peer.dispatch(4, "VOICE_SERVER_UPDATE", json!({ "token": "hush-token", "guild_id": "5", "endpoint": null })).await;
    let mut server_update = async || {
        until(&mut events, |e| if let GatewayEvent::Event(Event::VoiceServerUpdate(v)) = e { Some(v) } else { None })
            .await
    };
    let update = server_update().await;
    assert_eq!((update.token.expose(), update.endpoint.as_deref()), ("hush-token", Some("chat.example.org/voice")));
    assert!(!format!("{update:?}").contains("hush"));
    assert_eq!(server_update().await.endpoint, None);
    // Screens, in the order asked, after the place they belong to.
    let key: StreamKey = "guild:5:7:1".parse().unwrap();
    for request in [
        StreamRequest::Create { guild: Some(Snowflake(5)), channel: Snowflake(7) },
        StreamRequest::Watch(key),
        StreamRequest::Pause(key, true),
        StreamRequest::Stop(key),
    ] {
        handle.stream(request);
    }
    let create = json!({ "type": "guild", "guild_id": "5", "channel_id": "7", "preferred_region": null });
    assert_eq!(peer.expect(18).await, create);
    assert_eq!(peer.expect(20).await, json!({ "stream_key": "guild:5:7:1" }));
    assert_eq!(peer.expect(22).await, json!({ "stream_key": "guild:5:7:1", "paused": true }));
    assert_eq!(peer.expect(19).await, json!({ "stream_key": "guild:5:7:1" }));
    handle.set_voice_state(state(None, true));
    assert_eq!(peer.expect(4).await["channel_id"], json!(null));
    assert!(!format!("{:?}", records.0.lock()).contains("hush"));

    // Nothing is said again in a new session.
    peer.close(4009).await;
    let mut peer = server.accept(200).await;
    peer.ready(json!({})).await;
    for _ in 0..3 {
        assert_ne!(peer.read().await["op"], 4);
        peer.send(json!({ "op": 11 })).await;
    }
}

#[tokio::test]
async fn a_guild_is_asked_for_its_statuses_and_its_sounds() {
    let server = Server::new().await;
    let (handle, mut events) = server.connect(GatewayOptions::default()).await;
    let mut peer = server.accept(200).await;
    peer.ready(json!({})).await;
    assert!(!online(&mut events).await);
    handle.request_statuses(Snowflake(5));
    handle.request_sounds(&(1..=150).map(Snowflake).collect::<Vec<_>>());
    assert_eq!(peer.expect(43).await, json!({ "guild_id": "5", "fields": ["status"] }));
    assert_eq!(peer.expect(31).await["guild_ids"].as_array().unwrap().len(), 100);
    assert_eq!(peer.expect(31).await["guild_ids"][49], json!("150"));
}

#[tokio::test]
async fn older_servers_get_one_subscription_per_frame() {
    let server = Server::new().await;
    let mut endpoints = server.endpoints();
    endpoints.quirks.bulk_subscriptions = false;
    let rt = tokio::runtime::Handle::current();
    let (handle, _events) =
        GatewayHandle::spawn(&rt, &endpoints, Token::new(TOKEN).unwrap(), GatewayOptions::default());
    for guild in [3, 4] {
        handle.subscribe(Snowflake(guild), GuildSubscription { typing: true, ..Default::default() });
    }
    let mut peer = server.accept(30_000).await;
    peer.ready(json!({})).await;
    for guild in ["3", "4"] {
        let sent = peer.expect(14).await;
        assert_eq!((&sent["guild_id"], &sent["typing"]), (&json!(guild), &json!(true)));
    }
}

#[tokio::test]
async fn large_subscriptions_are_split() {
    let server = Server::new().await;
    let (handle, _events) = server.connect(GatewayOptions::default()).await;
    for guild in 0..400 {
        handle.subscribe(
            Snowflake(1_000_000_000_000_000_000 + guild),
            GuildSubscription { typing: true, ..Default::default() },
        );
    }
    let mut peer = server.accept(30_000).await;
    peer.ready(json!({})).await;
    let (mut guilds, mut frames) = (0, 0);
    while guilds < 400 {
        let sent = peer.expect(37).await;
        assert!(sent.to_string().len() < 15 * 1024);
        guilds += sent["subscriptions"].as_object().unwrap().len();
        frames += 1;
    }
    assert!((2..=6).contains(&frames), "{frames}");
}

#[tokio::test]
async fn the_outgoing_limit_is_respected() {
    let server = Server::new().await;
    let (handle, mut events) = server.connect(GatewayOptions::default()).await;
    let mut peer = server.accept(30_000).await;
    peer.ready(json!({})).await;
    online(&mut events).await;
    let mut received = 0;
    for i in 0..4 {
        for j in 0..50 {
            handle.request_members(MemberRequest::users(Snowflake(i * 50 + j), vec![Snowflake(1)]));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    while let Ok(Some(Ok(message))) = timeout(Duration::from_millis(500), peer.socket.next()).await {
        received += usize::from(message.is_text());
    }
    // The identification counts too.
    assert!((100..=110).contains(&received), "{received}");
}

#[tokio::test]
async fn poking_reconnects_at_once() {
    let server = Server::new().await;
    let (handle, mut events) = server.connect(GatewayOptions::default()).await;
    for _ in 0..4 {
        server.silent().await.close(4000).await;
        dropped(&mut events).await;
        handle.poke();
    }
    let start = Instant::now();
    let mut peer = server.accept(30_000).await;
    assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
    peer.ready(json!({})).await;
    online(&mut events).await;
    // And checks a connection believed to be fine.
    handle.poke();
    peer.expect(1).await;
}

#[tokio::test]
async fn a_renewed_token_survives_the_end_of_the_former_one() {
    let server = Server::new().await;
    let (handle, mut events) = server.connect(GatewayOptions::default()).await;
    let mut peer = server.accept(45_000).await;
    peer.ready(json!({})).await;
    online(&mut events).await;
    // The password was changed: a new token came by REST, then the server ends the
    // sessions of the former one.
    handle.set_token(Token::new("renewed").unwrap());
    tokio::time::sleep(Duration::from_millis(50)).await;
    peer.close(4004).await;
    let ended = |e| match e {
        GatewayEvent::Status(s @ (Status::Closed(_) | Status::Waiting { .. })) => Some(s),
        _ => None,
    };
    let status = until(&mut events, ended).await;
    assert!(matches!(status, Status::Waiting { .. }), "{status:?}");
    handle.poke();
    let mut peer = server.accept(45_000).await;
    assert_eq!(peer.expect(2).await["token"], "renewed");
    // Refused in its turn: there is no other.
    peer.close(4004).await;
    assert_eq!(until(&mut events, ended).await, Status::Closed(CloseReason::TokenRefused));
}
