//! A small client of calls, with the encryption library that ours uses. It can misbehave.

use crate::harness::{Client, Gateway};
use davey::{DaveSession, MediaType, ProposalsOperationType as Operation};
use futures::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::SocketAddr,
    num::NonZeroU16,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    net::{TcpStream, UdpSocket},
    sync::mpsc,
    time::{MissedTickBehavior, interval, timeout},
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};
use turbocord_model::{Secret, Snowflake, voice::*};
use turbocord_rtp::{self as rtp, Header, Kind, Mode, Opener, Packet, Sealer, SessionKey, Side, discovery};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// What the main gateway answers to someone who joins.
#[derive(Clone)]
pub struct Way {
    pub user: u64,
    pub server: u64,
    pub channel: u64,
    pub session: String,
    pub token: String,
    pub endpoint: String,
}

impl Way {
    pub fn identify(&self) -> Identify {
        Identify {
            server_id: Snowflake(self.server),
            user_id: Snowflake(self.user),
            session_id: Secret::new(&*self.session),
            token: Secret::new(&*self.token),
            max_dave_protocol_version: 1,
            ..Default::default()
        }
    }

    pub async fn open(&self) -> Socket {
        let (mut socket, _) = connect_async(format!("ws://{}?v=8", self.endpoint)).await.unwrap();
        let Some((ServerMessage::Hello(hello), None)) = next_json(&mut socket).await else { panic!("no hello") };
        assert!(hello.heartbeat_interval > 5_000);
        socket
    }

    pub async fn open_tunnel(&self, token: &str) -> Socket {
        let (mut socket, _) = connect_async(format!("ws://{}/tunnel", self.endpoint)).await.unwrap();
        if let MaybeTlsStream::Plain(stream) = socket.get_ref() {
            stream.set_nodelay(true).unwrap();
        }
        socket.send(Message::text(token)).await.unwrap();
        socket
    }
}

/// The next message, which must be in JSON. `None` once the connection is closed.
pub async fn next_json(socket: &mut Socket) -> Option<(ServerMessage, Option<u32>)> {
    match timeout(Duration::from_secs(10), socket.next()).await.expect("nothing received") {
        Some(Ok(Message::Text(text))) => Some(ServerMessage::parse(&text).unwrap()),
        _ => None,
    }
}

/// The code with which the server closes, whatever comes before.
pub async fn closed(socket: &mut Socket) -> u16 {
    loop {
        match timeout(Duration::from_secs(10), socket.next()).await.expect("still open") {
            Some(Ok(Message::Close(f))) => return f.map_or(0, |f| f.code.into()),
            Some(Ok(_)) => {}
            _ => return 0,
        }
    }
}

pub async fn send(socket: &mut Socket, message: ClientMessage) {
    socket.send(Message::text(message.to_json().unwrap())).await.unwrap();
}

/// Asks to join, and returns how to.
pub async fn ask(client: &Client, gateway: &mut Gateway, guild: &str, channel: &str) -> Way {
    ask_with(client, gateway, guild, channel, json!({})).await
}

pub async fn ask_with(client: &Client, gateway: &mut Gateway, guild: &str, channel: &str, more: Value) -> Way {
    let mut wanted = json!({"guild_id": guild, "channel_id": channel, "self_mute": false, "self_deaf": false});
    wanted.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    gateway.send(4, wanted).await;
    told(client, gateway).await
}

/// The same in a private conversation.
pub async fn ask_private(client: &Client, gateway: &mut Gateway, channel: &str) -> Way {
    gateway.send(4, json!({"guild_id": null, "channel_id": channel, "self_mute": false, "self_deaf": false})).await;
    let way = told(client, gateway).await;
    assert_eq!((way.server.to_string(), way.channel.to_string()), (channel.to_owned(), channel.to_owned()));
    way
}

/// Reads how to join, in the order that clients expect.
pub async fn told(client: &Client, gateway: &mut Gateway) -> Way {
    let own = gateway.ready["session_id"].as_str().unwrap().to_owned();
    let mut channel = None;
    loop {
        let frame = gateway.frame().await.unwrap();
        let d = &frame["d"];
        if frame["t"] == "VOICE_STATE_UPDATE" && d["user_id"] == json!(client.id) {
            assert_eq!(d["session_id"], json!(own));
            channel = d["channel_id"].as_str().map(str::to_owned);
        }
        if frame["t"] == "VOICE_SERVER_UPDATE" {
            let text = |v: &Value| v.as_str().unwrap().to_owned();
            return Way {
                user: client.id.parse().unwrap(),
                // A private call is named after its channel.
                server: d["guild_id"].as_str().unwrap_or(d["channel_id"].as_str().unwrap_or("")).parse().unwrap(),
                channel: channel.expect("the state comes first").parse().unwrap(),
                session: own,
                token: text(&d["token"]),
                endpoint: text(&d["endpoint"]),
            };
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Manner {
    Honest,
    /// Answers nothing about the encryption.
    Silent,
    /// Leaves it to others to commit.
    Shy,
    /// Its commits are damaged where only members can see it.
    Forger,
    /// Says that every commit is bad.
    Liar,
}

/// What a caller noticed.
#[derive(Default)]
pub struct Seen {
    /// Numbers of the frames heard from each person, in order.
    pub heard: BTreeMap<u64, Vec<u32>>,
    pub undecryptable: u32,
    /// Those that say hello and goodbye.
    pub people: BTreeSet<u64>,
    pub speaking: BTreeMap<u64, Speaking>,
    /// The code of the encryption, the same for everyone.
    pub code: Option<String>,
    pub members: BTreeSet<u64>,
    pub executed: u32,
    /// New groups for all.
    pub resets: u32,
    pub resumed: u32,
    pub replayed: u32,
    pub sent: u32,
    /// Between someone else's mouth and here, for each frame heard.
    pub delays: Vec<Duration>,
    pub closed: Option<u16>,
}

pub enum Order {
    /// So many frames, one every 20 ms.
    Talk(u32),
    Manner(Manner),
    /// Loses the WebSocket, and resumes after a while.
    Cut(Duration),
    /// Another UDP socket, as when a router forgets the first one.
    Rebind,
    /// Goes through a tunnel from now on, or by UDP again.
    Tunnel(bool),
    HangUp,
}

pub struct Caller {
    pub user: u64,
    pub way: Way,
    pub ssrc: u32,
    /// Of the tunnel.
    pub token: String,
    seen: Arc<Mutex<Seen>>,
    orders: mpsc::UnboundedSender<Order>,
}

/// When each frame was said, by whom and with its number: everybody is in this process.
static SAID: Mutex<BTreeMap<(u64, u32), Instant>> = Mutex::new(BTreeMap::new());

struct Running {
    way: Way,
    socket: Option<Socket>,
    udp: UdpSocket,
    tunnel: Option<Socket>,
    token: String,
    server: SocketAddr,
    ssrc: u32,
    sealer: Sealer,
    opener: Opener,
    dave: DaveSession,
    manner: Manner,
    last: i64,
    /// Numbers are only checked once: what comes again after a cut is counted.
    highest: i64,
    left: u32,
    sequence: u16,
    seen: Arc<Mutex<Seen>>,
}

/// The sound of someone, which nobody else could have made.
fn frame(user: u64, number: u32) -> Vec<u8> {
    let mut out = vec![0xFC];
    out.extend(user.to_be_bytes());
    out.extend(number.to_be_bytes());
    out.extend((0..100u32).map(|i| (number.wrapping_mul(31).wrapping_add(i) ^ user as u32) as u8));
    out
}

impl Caller {
    pub async fn join(client: &Client, gateway: &mut Gateway, guild: &str, channel: &str) -> Self {
        Self::connect(ask(client, gateway, guild, channel).await, Mode::Aes256Gcm, Manner::Honest).await
    }

    pub async fn connect(way: Way, mode: Mode, manner: Manner) -> Self {
        Self::connect_by(way, mode, manner, false).await
    }

    /// Someone who never sends anything over UDP.
    pub async fn tunneled(way: Way) -> Self {
        Self::connect_by(way, Mode::Aes256Gcm, Manner::Honest, true).await
    }

    async fn connect_by(way: Way, mode: Mode, manner: Manner, tunneled: bool) -> Self {
        let mut socket = way.open().await;
        send(&mut socket, ClientMessage::Identify(way.identify())).await;
        let Some((ServerMessage::Ready(ready), None)) = next_json(&mut socket).await else { panic!("not ready") };
        assert_eq!(Mode::choose(&ready.modes), Some(Mode::Aes256Gcm));
        let server = SocketAddr::new(ready.ip.parse().unwrap(), ready.port);
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let token = ready.turbocord.unwrap().tunnel_token.unwrap().expose().to_owned();
        let mut tunnel = None;
        let found = if tunneled {
            let tunnel = tunnel.insert(way.open_tunnel(&token).await);
            tunnel.send(Message::binary(discovery::request(ready.ssrc, false).to_vec())).await.unwrap();
            let Some(Ok(Message::Binary(answer))) = tunnel.next().await else { panic!("no answer") };
            discovery::Response::read(&answer).unwrap()
        } else {
            discover(&udp, server, ready.ssrc).await
        };
        assert_eq!(found.port, if tunneled { 0 } else { udp.local_addr().unwrap().port() });
        let data = ProtocolData {
            address: found.address.to_string(),
            port: found.port,
            mode: mode.name().into(),
            proof: found.proof.map(|p| p.to_string()),
        };
        let chosen = SelectProtocol { protocol: "udp".into(), data, codecs: Vec::new() };
        send(&mut socket, ClientMessage::SelectProtocol(chosen)).await;
        let Some((ServerMessage::SessionDescription(session), None)) = next_json(&mut socket).await else {
            panic!("no description")
        };
        assert_eq!((&*session.mode, session.dave_protocol_version), (mode.name(), 1));
        let key = SessionKey::new(mode, &session.secret_key.unwrap().0);
        let seen = Arc::new(Mutex::new(Seen::default()));
        let dave = DaveSession::new(NonZeroU16::MIN, way.user, way.channel, None).unwrap();
        let mut running = Running {
            socket: Some(socket),
            udp,
            tunnel,
            token: token.clone(),
            server,
            ssrc: ready.ssrc,
            sealer: Sealer::new(key.clone(), Side::Client),
            opener: Opener::new(key, Some(Side::Server)),
            dave,
            manner,
            last: -1,
            highest: 0,
            left: 0,
            sequence: 0,
            seen: seen.clone(),
            way: way.clone(),
        };
        // Not everybody may ask for the priority.
        let speaking = SpeakingFlags::MICROPHONE | SpeakingFlags::PRIORITY;
        let flags = Speaking { speaking, ssrc: ready.ssrc, delay: Some(0), user_id: None };
        running.say(ClientMessage::Speaking(flags)).await;
        running.send_package().await;
        let (orders, received) = mpsc::unbounded_channel();
        tokio::spawn(running.run(received));
        Self { user: way.user, way, ssrc: ready.ssrc, token, seen, orders }
    }

    pub fn order(&self, order: Order) {
        self.orders.send(order).unwrap_or_default();
    }

    pub fn seen<T>(&self, look: impl FnOnce(&Seen) -> T) -> T {
        look(&self.seen.lock())
    }

    /// Waits until something is seen.
    #[track_caller]
    pub fn until(&self, what: &str, mut look: impl FnMut(&Seen) -> bool) -> impl Future<Output = ()> {
        let (seen, user) = (self.seen.clone(), self.user);
        let place = std::panic::Location::caller();
        let what = what.to_owned();
        async move {
            let limit = Instant::now() + Duration::from_secs(15);
            while !look(&seen.lock()) {
                assert!(Instant::now() < limit, "{user} never saw: {what} ({place})");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }

    pub fn heard(&self, from: u64) -> usize {
        self.seen(|s| s.heard.get(&from).map_or(0, Vec::len))
    }

    pub async fn closed(&self) -> u16 {
        self.until("the end", |s| s.closed.is_some()).await;
        self.seen(|s| s.closed.unwrap())
    }
}

pub async fn discover(udp: &UdpSocket, server: SocketAddr, ssrc: u32) -> discovery::Response {
    udp.send_to(&discovery::request(ssrc, true), server).await.unwrap();
    let mut buffer = [0; 200];
    let (length, _) = timeout(Duration::from_secs(5), udp.recv_from(&mut buffer)).await.expect("no answer").unwrap();
    let answer = discovery::Response::read(&buffer[..length]).unwrap();
    assert_eq!(answer.ssrc, ssrc);
    answer
}

/// All of them are in the same group, and nobody else.
#[track_caller]
pub fn together<'a>(callers: &'a [&'a Caller]) -> impl Future<Output = ()> + 'a {
    let place = std::panic::Location::caller();
    async move {
        let everyone: BTreeSet<u64> = callers.iter().map(|c| c.user).collect();
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            let codes: BTreeSet<_> = callers.iter().map(|c| c.seen(|s| s.code.clone())).collect();
            let same = callers.iter().all(|c| c.seen(|s| s.members == everyone));
            if same && codes.len() == 1 && !codes.contains(&None) {
                return;
            }
            let members: Vec<_> = callers.iter().map(|c| (c.user, c.seen(|s| s.members.clone()))).collect();
            assert!(Instant::now() < limit, "not together ({place}): {members:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// Each one talks, and is heard entirely and in order by all the others.
#[track_caller]
pub fn all_hear<'a>(callers: &'a [&'a Caller], frames: u32) -> impl Future<Output = ()> + 'a {
    let place = std::panic::Location::caller();
    async move {
        let before: Vec<Vec<usize>> =
            callers.iter().map(|to| callers.iter().map(|from| to.heard(from.user)).collect()).collect();
        callers.iter().for_each(|c| c.order(Order::Talk(frames)));
        for (to, before) in callers.iter().zip(before) {
            for (from, before) in callers.iter().zip(before).filter(|(from, _)| from.user != to.user) {
                let limit = Instant::now() + Duration::from_secs(15);
                while to.heard(from.user) < before + frames as usize {
                    let heard = to.heard(from.user) - before;
                    assert!(
                        Instant::now() < limit,
                        "{} heard {heard} of {frames} from {} ({place})",
                        to.user,
                        from.user
                    );
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                to.seen(|s| assert!(s.heard[&from.user][before..].is_sorted()));
            }
        }
    }
}

impl Running {
    async fn say(&mut self, message: ClientMessage) {
        if let Some(socket) = &mut self.socket {
            let _ = socket.send(Message::text(message.to_json().unwrap())).await;
        }
    }

    async fn command(&mut self, command: DaveCommand<'_>) {
        if let Some(socket) = &mut self.socket {
            let _ = socket.send(Message::binary(command.to_bytes())).await;
        }
    }

    async fn send_package(&mut self) {
        self.dave.reinit(NonZeroU16::MIN, self.way.user, self.way.channel, None).unwrap();
        let package = self.dave.create_key_package().unwrap();
        self.command(DaveCommand::KeyPackage(package.into())).await;
    }

    async fn run(mut self, mut orders: mpsc::UnboundedReceiver<Order>) {
        let mut pace = interval(Duration::from_millis(20));
        pace.set_missed_tick_behavior(MissedTickBehavior::Burst);
        let mut beat = interval(Duration::from_secs(2));
        let mut buffer = [0; 2048];
        loop {
            let received = async {
                match &mut self.socket {
                    Some(socket) => socket.next().await,
                    None => std::future::pending().await,
                }
            };
            let through = async {
                match &mut self.tunnel {
                    Some(tunnel) => tunnel.next().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                message = through => match message {
                    Some(Ok(Message::Binary(datagram))) => self.receive(&mut Vec::from(datagram)),
                    Some(Ok(Message::Ping(_))) => {}
                    other => {
                        assert!(matches!(other, Some(Ok(Message::Close(_))) | None), "{other:?}");
                        self.tunnel = None;
                    }
                },
                order = orders.recv() => match order {
                    None | Some(Order::HangUp) => {
                        if let Some(mut socket) = self.socket.take() {
                            let _ = socket.close(None).await;
                        }
                        return;
                    }
                    Some(Order::Talk(frames)) => {
                        self.left += frames;
                        pace.reset();
                    }
                    Some(Order::Manner(manner)) => self.manner = manner,
                    Some(Order::Rebind) => self.udp = UdpSocket::bind("127.0.0.1:0").await.unwrap(),
                    Some(Order::Tunnel(true)) => self.tunnel = Some(self.way.open_tunnel(&self.token).await),
                    Some(Order::Tunnel(false)) => self.tunnel = None,
                    Some(Order::Cut(pause)) => {
                        // Without a word, as when the network goes.
                        self.socket = None;
                        tokio::time::sleep(pause).await;
                        self.resume().await;
                    }
                },
                message = received => match message {
                    Some(Ok(Message::Text(text))) => {
                        let (message, number) = ServerMessage::parse(&text).unwrap();
                        self.note(number.map(i64::from));
                        self.hear(message).await;
                    }
                    Some(Ok(Message::Binary(bytes))) => {
                        let (number, event) = DaveEvent::read(&bytes).unwrap();
                        self.note(Some(number.into()));
                        if self.manner != Manner::Silent {
                            self.hear_dave(event).await;
                        }
                    }
                    Some(Ok(Message::Close(f))) => {
                        self.seen.lock().closed = Some(f.map_or(0, |f| f.code.into()));
                        return;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => {
                        self.seen.lock().closed.get_or_insert(0);
                        return;
                    }
                },
                Ok((length, from)) = self.udp.recv_from(&mut buffer) => {
                    assert_eq!(from, self.server);
                    self.receive(&mut buffer[..length]);
                }
                _ = pace.tick(), if self.left > 0 => {
                    self.left -= 1;
                    self.talk().await;
                }
                _ = beat.tick() => {
                    let beat = Heartbeat { t: 7, seq_ack: Some(self.last) };
                    self.say(ClientMessage::Heartbeat(beat)).await;
                }
            }
        }
    }

    fn note(&mut self, number: Option<i64>) {
        let Some(number) = number else { return };
        assert_eq!(number, self.last.max(0) + 1, "a message is missing");
        self.last = number;
        if number <= self.highest {
            self.seen.lock().replayed += 1;
        }
        self.highest = self.highest.max(number);
    }

    async fn resume(&mut self) {
        let mut socket = self.way.open().await;
        let back = Resume {
            server_id: Snowflake(self.way.server),
            channel_id: None,
            session_id: Secret::new(&*self.way.session),
            token: Secret::new(&*self.way.token),
            seq_ack: Some(self.last),
        };
        send(&mut socket, ClientMessage::Resume(back)).await;
        self.socket = Some(socket);
    }

    async fn hear(&mut self, message: ServerMessage) {
        if let ServerMessage::PrepareEpoch(e) = message {
            assert_eq!(e.epoch, 1);
            {
                let mut seen = self.seen.lock();
                seen.resets += 1;
                (seen.code, seen.members) = (None, BTreeSet::new());
            }
            if self.manner != Manner::Silent {
                self.send_package().await;
            }
            return;
        }
        let mut seen = self.seen.lock();
        match message {
            ServerMessage::ClientsConnect(c) => seen.people.extend(c.user_ids.iter().map(|u| u.0)),
            ServerMessage::ClientDisconnect(c) => {
                assert!(seen.people.remove(&c.user_id.0), "nobody said that they had come");
                seen.speaking.remove(&c.user_id.0);
            }
            ServerMessage::Speaking(s) => _ = seen.speaking.insert(s.user_id.unwrap().0, s),
            ServerMessage::Resumed(_) => seen.resumed += 1,
            ServerMessage::ExecuteTransition(t) => {
                seen.executed += 1;
                drop(seen);
                self.dave.execute_transition(t.transition_id).unwrap();
                self.look_at_group();
            }
            ServerMessage::PrepareTransition(t) => {
                self.dave.prepare_transition(t.transition_id, t.protocol_version).unwrap();
            }
            ServerMessage::HeartbeatAck(a) => assert_eq!(a.t, 7),
            ServerMessage::Video(_) => {}
            other => panic!("{other:?}"),
        }
    }

    fn look_at_group(&mut self) {
        let mut seen = self.seen.lock();
        seen.code = self.dave.voice_privacy_code().map(str::to_owned);
        seen.members = self.dave.get_user_ids().unwrap_or_default().into_iter().collect();
    }

    async fn hear_dave(&mut self, event: DaveEvent<'_>) {
        match event {
            DaveEvent::ExternalSender(sender) => self.dave.set_external_sender(sender).unwrap(),
            DaveEvent::Proposals { revoke, list } => {
                let operation = if revoke { Operation::REVOKE } else { Operation::APPEND };
                let known: Vec<u64> = self.seen.lock().people.iter().copied().collect();
                // As discord.js does: only those who were announced are expected.
                let made = match self.dave.process_proposals(operation, list, Some(&known)) {
                    // It lost itself, by saying that it was ready.
                    Err(_) if self.manner == Manner::Forger => None,
                    made => made.unwrap(),
                };
                let Some(made) = made else { return };
                if self.manner == Manner::Shy {
                    return;
                }
                let mut commit = made.commit;
                if self.manner == Manner::Forger {
                    *commit.last_mut().unwrap() ^= 1;
                }
                self.command(DaveCommand::commit(&commit, made.welcome.as_deref())).await;
            }
            DaveEvent::Commit { transition, commit } => {
                let used = self.dave.process_commit(commit).is_ok_and(|done| done);
                self.answer(transition, used).await;
            }
            DaveEvent::Welcome { transition, welcome } => {
                let used = self.dave.process_welcome(welcome, None).is_ok();
                self.answer(transition, used).await;
            }
            DaveEvent::Unknown(op) => panic!("operation {op}"),
        }
    }

    async fn answer(&mut self, transition_id: u16, used: bool) {
        let id = Transition { transition_id };
        if self.manner == Manner::Forger || (used && self.manner != Manner::Liar) {
            if used {
                self.dave.prepare_transition(transition_id, 1).unwrap();
            }
            return self.say(ClientMessage::TransitionReady(id)).await;
        }
        self.say(ClientMessage::InvalidCommit(id)).await;
        self.send_package().await;
    }

    async fn talk(&mut self) {
        let number = self.seen.lock().sent;
        self.seen.lock().sent += 1;
        let sound = frame(self.way.user, number);
        SAID.lock().insert((self.way.user, number), Instant::now());
        let Ok(payload) = self.dave.encrypt_opus(&sound) else { return };
        assert_ne!(*payload, sound);
        self.sequence = self.sequence.wrapping_add(1);
        let header = Header {
            marker: false,
            payload_type: rtp::OPUS,
            sequence: self.sequence,
            timestamp: number * 960,
            ssrc: self.ssrc,
        };
        let extensions = rtp::Extensions { speaking: Some(5), transport_sequence: Some(9), ..Default::default() };
        let packet = Packet { header, extensions, payload: &payload };
        let mut out = Vec::new();
        self.sealer.append(&mut out, |out| packet.write(out)).unwrap();
        match &mut self.tunnel {
            Some(tunnel) => tunnel.send(Message::binary(out)).await.unwrap(),
            None => _ = self.udp.send_to(&out, self.server).await.unwrap(),
        }
    }

    fn receive(&mut self, datagram: &mut [u8]) {
        assert_eq!(Kind::of(datagram), Some(Kind::Rtp));
        let opened = self.opener.open(datagram).expect("sealed for someone else, or twice");
        let packet = Packet::read(opened.packet).unwrap();
        let mut seen = self.seen.lock();
        let from = seen.speaking.iter().find(|(_, s)| s.ssrc == packet.header.ssrc);
        let (from, flags) = from.map(|(user, s)| (*user, s.speaking)).expect("nobody said whose this is");
        // Only what the relay understands and allows.
        let expected = rtp::Extensions { speaking: Some(flags.bits() as u8), ..Default::default() };
        assert_eq!(packet.extensions, expected);
        match self.dave.decrypt(from, MediaType::AUDIO, packet.payload) {
            Ok(sound) => {
                let number = u32::from_be_bytes(sound[9..13].try_into().unwrap());
                assert_eq!(sound, frame(from, number));
                assert_eq!(packet.header.timestamp, number * 960);
                seen.heard.entry(from).or_default().push(number);
                let said = SAID.lock().get(&(from, number)).copied();
                seen.delays.extend(said.map(|at| at.elapsed()));
            }
            Err(_) => seen.undecryptable += 1,
        }
    }
}
