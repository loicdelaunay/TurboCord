//! A voice server for the tests: the rules of docs/VOICE.md for one channel, and as many ways to
//! misbehave as there are tests. Its network loses, delays and reorders on demand.

use crate::{common::endpoints, mls::Group};
use futures::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    net::SocketAddr,
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream, UdpSocket},
    sync::mpsc,
};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request, Response},
        protocol::CloseFrame,
    },
};
use turbocord_client::Endpoints;
use turbocord_rtp::{Kind, Mode, Opener, Packet, Sealer, SessionKey, Side, Ssrcs, discovery, ping};

pub const GUILD: u64 = 500;
pub const CHANNEL: u64 = 777;

/// What can go wrong, or differ from one server to another. Changed during a test.
pub struct Knobs {
    pub heartbeat: Value,
    /// Replaces fields of operations 2 and 4.
    pub ready: Value,
    pub describe: Value,
    /// Operations that are never sent, or never answered.
    pub silent: HashSet<u8>,
    /// New WebSockets are closed at once.
    pub refusing: bool,
    /// Who receives damaged commits.
    pub damaged: HashSet<u64>,
    pub network: Network,
    /// Whether anything passes by UDP, and through a tunnel, which is only offered to those who
    /// come while it does.
    pub udp: bool,
    pub tunnel: bool,
    /// How long to wait for operation 23.
    pub patience: Duration,
}

/// Always the same draws, in the same order.
#[derive(Clone, Copy)]
pub struct Network {
    pub lost_percent: u64,
    pub delay_ms: (u64, u64),
    seed: u64,
}

impl Network {
    pub fn bad(lost_percent: u64, delay_ms: (u64, u64)) -> Self {
        Self { lost_percent, delay_ms, seed: 0x9E37_79B9_7F4A_7C15 }
    }

    fn draw(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed >> 8
    }

    /// `None` for what is lost.
    fn carry(&mut self) -> Option<Duration> {
        let (from, to) = self.delay_ms;
        let (luck, delay) = (self.draw() % 100, self.draw() % (to - from + 1));
        (luck >= self.lost_percent).then(|| Duration::from_millis(from + delay))
    }
}

enum Out {
    Message(Message),
    /// The connection stops without a word.
    Cut,
}

struct Peer {
    user: u64,
    session: String,
    token: String,
    ssrc: u32,
    out: mpsc::UnboundedSender<Out>,
    sequence: u16,
    kept: VecDeque<(u16, Message)>,
    address: Option<SocketAddr>,
    seal: Option<(Sealer, Opener)>,
    speaking: Option<Value>,
    wants: Value,
    /// Has the key of the encryption, and may send.
    keyed: bool,
}

/// A change of the group on its way.
#[derive(Default)]
struct Transition {
    id: u16,
    waiting: BTreeSet<u64>,
    refused: BTreeSet<u64>,
}

pub struct Room {
    pub knobs: Knobs,
    peers: Vec<Peer>,
    group: Group,
    packages: BTreeMap<u64, Vec<u8>>,
    leaving: BTreeSet<u64>,
    transition: Option<Transition>,
    transitions: u16,
    next: u32,
    port: u16,
    /// Everything received over WebSockets: who, operation, content.
    pub received: Vec<(u64, u8, Value)>,
    pub sound: BTreeMap<u64, u64>,
    /// Sound received from someone who had no key yet.
    pub early: u64,
    /// Datagrams that no seal protects well.
    pub refused: u64,
    /// The codes with which clients closed.
    pub closed: Vec<(u64, Option<u16>)>,
    /// Addresses that the network forgot.
    pub blocked: HashSet<SocketAddr>,
    pub connections: u32,
    /// Datagrams received by UDP.
    pub datagrams: u32,
    /// The tunnels, under addresses that nobody has.
    tunnels: HashMap<SocketAddr, mpsc::UnboundedSender<Vec<u8>>>,
}

#[derive(Clone)]
pub struct Server {
    pub room: Arc<Mutex<Room>>,
    udp: Arc<UdpSocket>,
    port: u16,
}

impl Peer {
    fn send(&self, message: Message) {
        let _ = self.out.send(Out::Message(message));
    }

    fn json(&self, op: u8, d: &Value) {
        self.send(Message::text(json!({ "op": op, "d": d }).to_string()));
    }

    /// Kept for a resume.
    fn numbered(&mut self, make: impl FnOnce(u16) -> Message) {
        self.sequence = self.sequence.wrapping_add(1);
        let message = make(self.sequence);
        self.kept.push_back((self.sequence, message.clone()));
        self.send(message);
    }

    fn event(&mut self, op: u8, d: &Value) {
        self.numbered(|seq| Message::text(json!({ "op": op, "d": d, "seq": seq }).to_string()));
    }

    fn binary(&mut self, op: u8, d: &[u8]) {
        self.numbered(|seq| Message::binary([&seq.to_be_bytes()[..], &[op], d].concat()));
    }
}

impl Room {
    fn peer(&mut self, user: u64) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|p| p.user == user)
    }

    fn event(&mut self, to: u64, op: u8, d: Value) {
        if self.knobs.silent.contains(&op) {
            return;
        }
        if let Some(peer) = self.peer(to) {
            peer.event(op, &d);
        }
    }

    fn binary(&mut self, to: u64, op: u8, d: &[u8]) {
        if self.knobs.silent.contains(&op) {
            return;
        }
        if let Some(peer) = self.peer(to) {
            peer.binary(op, d);
        }
    }

    fn connected(&self) -> Vec<u64> {
        self.peers.iter().filter(|p| p.seal.is_some()).map(|p| p.user).collect()
    }

    fn others(&self, user: u64) -> Vec<u64> {
        self.connected().into_iter().filter(|u| *u != user).collect()
    }

    pub fn count(&self, user: u64, op: u8) -> usize {
        self.received.iter().filter(|(u, o, _)| (*u, *o) == (user, op)).count()
    }

    pub fn addresses(&self) -> Vec<SocketAddr> {
        self.peers.iter().filter_map(|p| p.address).collect()
    }

    fn proposals(&mut self, to: u64) {
        let list = [&[0][..], &self.group.proposals(to)].concat();
        if list.len() > 2 {
            self.binary(to, 27, &list);
        }
    }

    /// Proposes what waited, one change at a time.
    fn go_on(&mut self) {
        if self.transition.is_some() || self.group.is_open() {
            return;
        }
        let connected = self.connected();
        if !self.group.exists() {
            let ready: Vec<u64> = self.packages.keys().copied().collect();
            if ready.len() < 2 {
                return;
            }
            for user in &ready {
                let package = self.packages.remove(user).unwrap();
                self.group.add(*user, &package);
            }
            ready.into_iter().for_each(|user| self.proposals(user));
            return;
        }
        for user in std::mem::take(&mut self.leaving) {
            self.group.remove(user);
        }
        let mut coming = Vec::new();
        for (user, package) in std::mem::take(&mut self.packages) {
            // Someone who could not follow is taken out, then added again.
            self.group.remove(user);
            self.group.add(user, &package);
            coming.push(user);
        }
        for member in self.group.members() {
            if connected.contains(&member) && !coming.contains(&member) {
                self.proposals(member);
            }
        }
    }

    fn package(&mut self, user: u64, package: &[u8]) {
        self.packages.insert(user, package.to_vec());
        self.go_on();
    }

    /// A new group for all.
    fn renew(&mut self) {
        self.group.reset();
        self.packages.clear();
        self.leaving.clear();
        self.transition = None;
        for user in self.connected() {
            self.event(user, 24, json!({ "protocol_version": 1, "epoch": 1 }));
        }
    }

    fn commit(&mut self, author: u64, bytes: &[u8]) -> Option<u16> {
        let won = self.group.commit(author, bytes)?;
        self.transitions += 1;
        let id = self.transitions;
        let with = |content: &[u8]| [&id.to_be_bytes()[..], content].concat();
        let waiting = won.members.iter().chain(&won.added).copied().collect();
        for member in won.members {
            let mut commit = won.commit.clone();
            if self.knobs.damaged.remove(&member) {
                let at = commit.len() - 40;
                commit[at] ^= 1;
            }
            self.binary(member, 29, &with(&commit));
        }
        for user in won.added {
            self.binary(user, 30, &with(&won.welcome));
        }
        self.transition = Some(Transition { id, waiting, refused: BTreeSet::new() });
        Some(id)
    }

    fn answered(&mut self, user: u64, id: u64, refused: bool) {
        let Some(transition) = self.transition.as_mut().filter(|t| u64::from(t.id) == id) else { return };
        transition.waiting.remove(&user);
        if refused {
            transition.refused.insert(user);
        }
        if transition.waiting.is_empty() {
            self.execute(id as u16);
        }
    }

    fn execute(&mut self, id: u16) {
        let Some(transition) = self.transition.take_if(|t| t.id == id) else { return };
        if transition.refused.len() * 2 >= self.group.members().len() {
            return self.renew();
        }
        for user in self.connected() {
            self.event(user, 22, json!({ "transition_id": id }));
            let keyed = self.group.members().contains(&user) && !transition.refused.contains(&user);
            if let Some(peer) = self.peer(user) {
                peer.keyed |= keyed;
            }
        }
        self.go_on();
    }

    fn gone(&mut self, user: u64) {
        let was_there = self.peer(user).is_some_and(|p| p.seal.is_some());
        self.peers.retain(|p| p.user != user);
        self.packages.remove(&user);
        if !was_there {
            return;
        }
        let rest = self.connected();
        for other in &rest {
            self.event(*other, 13, json!({ "user_id": user.to_string() }));
        }
        if let [last] = rest[..] {
            self.renew();
            self.event(last, 21, json!({ "protocol_version": 1, "transition_id": 0 }));
            return;
        }
        if let Some(references) = self.group.revoke(user) {
            for other in rest {
                self.binary(other, 27, &[&[1], &references[..]].concat());
            }
        }
        self.leaving.insert(user);
        if let Some(id) = self.transition.as_ref().map(|t| t.id) {
            self.answered(user, id.into(), false);
        }
        self.go_on();
    }

    /// Whether to close, and with what.
    fn json(&mut self, me: &mut u64, out: &mpsc::UnboundedSender<Out>, message: &Value) -> Result<(), u16> {
        let (op, d) = (message["op"].as_u64().unwrap() as u8, &message["d"]);
        let id = |v: &Value| v.as_str().expect("identifiers are text").parse::<u64>().unwrap();
        if op == 0 {
            *me = id(&d["user_id"]);
        }
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        if op == 7 {
            let known =
                self.peers.iter_mut().find(|p| json!([p.session, p.token]) == json!([d["session_id"], d["token"]]));
            let peer = known.ok_or(4006u16)?;
            *me = peer.user;
            peer.out = out.clone();
            peer.json(9, &Value::Null);
            let seen = d["seq_ack"].as_i64().unwrap();
            peer.kept.iter().filter(|(n, _)| i64::from(*n) > seen).for_each(|(_, m)| peer.send(m.clone()));
        }
        self.received.push((*me, op, d.clone()));
        if self.knobs.silent.contains(&op) && matches!(op, 1 | 3) {
            return Ok(());
        }
        let merge = |mut to: Value, from: &Value| {
            for (key, value) in from.as_object().into_iter().flatten() {
                to[key] = value.clone();
            }
            to
        };
        match op {
            0 => {
                assert_eq!(d["max_dave_protocol_version"], 1);
                assert_eq!(id(&d["server_id"]), GUILD);
                assert!(self.peer(*me).is_none(), "identified twice");
                self.next += 8;
                let ssrc = Ssrcs::new(self.next).sound();
                self.peers.push(Peer {
                    user: *me,
                    session: text(&d["session_id"]),
                    token: text(&d["token"]),
                    ssrc,
                    out: out.clone(),
                    sequence: 0,
                    kept: VecDeque::new(),
                    address: None,
                    seal: None,
                    speaking: None,
                    wants: json!({}),
                    keyed: false,
                });
                let ready = json!({
                    "ssrc": ssrc,
                    "ip": "127.0.0.1",
                    "port": self.port,
                    "modes": ["aead_aes256_gcm_rtpsize", "aead_xchacha20_poly1305_rtpsize"],
                    "turbocord": { "proof": true },
                });
                let mut ready = merge(ready, &self.knobs.ready);
                if self.knobs.tunnel {
                    ready["turbocord"]["tunnel_token"] = json!(format!("hush-tunnel-{ssrc}"));
                }
                self.peer(*me).unwrap().json(2, &ready);
            }
            1 => self.select(*me, d, merge)?,
            3 => _ = out.send(Out::Message(Message::text(json!({ "op": 6, "d": { "t": d["t"] } }).to_string()))),
            5 => {
                let me = *me;
                let peer = self.peer(me).unwrap();
                assert_eq!((&d["ssrc"], &d["delay"]), (&json!(peer.ssrc), &json!(0)));
                let speaking = json!({ "speaking": d["speaking"], "ssrc": d["ssrc"], "user_id": me.to_string() });
                peer.speaking = Some(speaking.clone());
                self.others(me).into_iter().for_each(|other| self.event(other, 5, speaking.clone()));
            }
            15 => self.peer(*me).unwrap().wants = d.clone(),
            23 | 31 => self.answered(*me, d["transition_id"].as_u64().unwrap(), op == 31),
            _ => {}
        }
        Ok(())
    }

    fn select(&mut self, me: u64, d: &Value, merge: impl Fn(Value, &Value) -> Value) -> Result<(), u16> {
        // A server that is not ours says nothing of it, and must not hear of it either.
        let ours = self.knobs.ready.get("turbocord") != Some(&Value::Null);
        let sender = self.group.external_sender();
        let others = self.others(me);
        let speaking: Vec<Value> = self.peers.iter().filter_map(|p| p.speaking.clone()).collect();
        let address = self.peer(me).unwrap().address;
        let tunneled = address.is_some_and(|address| self.tunnels.contains_key(&address));
        let peer = self.peer(me).unwrap();
        assert!(peer.seal.is_none(), "selected twice");
        assert_eq!(d["protocol"], "udp");
        // There is nothing to prove through a tunnel.
        let proof = (ours && !tunneled).then(|| discovery::Proof([7; 16]).to_string());
        assert_eq!(d["data"]["proof"], json!(proof), "the proof of the discovery");
        let address = format!("{}:{}", d["data"]["address"].as_str().unwrap(), d["data"]["port"]);
        assert_eq!(peer.address, address.parse().ok(), "as discovery told it");
        let mode = Mode::from_name(d["data"]["mode"].as_str().unwrap()).ok_or(4016u16)?;
        let secret = [me as u8; 32];
        let key = SessionKey::new(mode, &secret);
        peer.seal = Some((Sealer::new(key.clone(), Side::Server), Opener::new(key, Some(Side::Client))));
        let session = json!({ "mode": mode.name(), "secret_key": secret, "dave_protocol_version": 1 });
        let session = merge(session, &self.knobs.describe);
        self.peer(me).unwrap().json(4, &session);
        if !others.is_empty() {
            let ids: Vec<String> = others.iter().map(u64::to_string).collect();
            self.event(me, 11, json!({ "user_ids": ids }));
        }
        self.binary(me, 25, &sender);
        speaking.into_iter().for_each(|s| self.event(me, 5, s));
        others.into_iter().for_each(|other| self.event(other, 11, json!({ "user_ids": [me.to_string()] })));
        Ok(())
    }

    /// What to send, and where.
    fn datagram(&mut self, datagram: &mut [u8], from: SocketAddr) -> Vec<(SocketAddr, Vec<u8>)> {
        match Kind::of(datagram) {
            Some(Kind::Discovery) => {
                let (ssrc, prove) = discovery::read_request(datagram).unwrap();
                assert!(!prove || self.knobs.ready.get("turbocord") != Some(&Value::Null), "asked of a stranger");
                let Some(peer) = self.peers.iter_mut().find(|p| p.ssrc == ssrc) else { return vec![] };
                peer.address = Some(from);
                let proof = prove.then_some(discovery::Proof([7; 16]));
                let answer = discovery::Response { ssrc, address: from.ip(), port: from.port(), proof };
                vec![(from, answer.to_bytes().to_vec())]
            }
            Some(Kind::Ping) => vec![(from, ping::answer(datagram).unwrap().to_vec())],
            Some(Kind::Rtp) => self.relay(datagram, from),
            _ => vec![],
        }
    }

    fn relay(&mut self, datagram: &mut [u8], from: SocketAddr) -> Vec<(SocketAddr, Vec<u8>)> {
        let ssrc = turbocord_rtp::Header::read(datagram).unwrap().ssrc;
        let Some(peer) = self.peers.iter_mut().find(|p| p.ssrc == ssrc) else { return vec![] };
        let (user, keyed) = (peer.user, peer.keyed);
        let opened = match peer.seal.as_mut().map(|(_, opener)| opener.open(datagram)) {
            Some(Ok(opened)) => opened,
            _ => {
                self.refused += 1;
                return vec![];
            }
        };
        if opened.newest {
            peer.address = Some(from);
        }
        assert!(peer.speaking.is_some(), "sound before operation 5");
        self.early += u64::from(!keyed);
        *self.sound.entry(user).or_default() += 1;
        let packet = Packet::read(opened.packet).unwrap();
        let mut out = Vec::new();
        for peer in self.peers.iter_mut().filter(|p| p.user != user) {
            let wanted = |key: &str| peer.wants.get(key).and_then(Value::as_u64);
            if wanted(&ssrc.to_string()).or(wanted("any")) == Some(0) {
                continue;
            }
            let (Some(address), Some((sealer, _))) = (peer.address, &mut peer.seal) else { continue };
            let mut sealed = Vec::new();
            sealer.append(&mut sealed, |out| packet.write(out)).unwrap();
            out.push((address, sealed));
        }
        out
    }
}

impl Server {
    pub async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let udp = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let knobs = Knobs {
            heartbeat: json!(5000),
            ready: json!({}),
            describe: json!({}),
            silent: HashSet::new(),
            refusing: false,
            damaged: HashSet::new(),
            network: Network::bad(0, (0, 0)),
            udp: true,
            tunnel: false,
            patience: Duration::from_secs(2),
        };
        let room = Room {
            knobs,
            peers: vec![],
            group: Group::new(CHANNEL),
            packages: BTreeMap::new(),
            leaving: BTreeSet::new(),
            transition: None,
            transitions: 0,
            next: 1000,
            port: udp.local_addr().unwrap().port(),
            received: vec![],
            sound: BTreeMap::new(),
            early: 0,
            refused: 0,
            closed: vec![],
            blocked: HashSet::new(),
            connections: 0,
            datagrams: 0,
            tunnels: HashMap::new(),
        };
        let server =
            Self { port: listener.local_addr().unwrap().port(), room: Arc::new(Mutex::new(room)), udp: udp.clone() };
        let this = server.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                this.room.lock().connections += 1;
                if !this.room.lock().knobs.refusing {
                    tokio::spawn(this.clone().serve(stream));
                }
            }
        });
        let this = server.clone();
        tokio::spawn(async move {
            let mut buffer = [0; 2048];
            loop {
                // Windows reports here that a former client is gone.
                let Ok((length, from)) = this.udp.recv_from(&mut buffer).await else { continue };
                this.room.lock().datagrams += 1;
                if this.room.lock().knobs.udp {
                    this.receive(buffer[..length].to_vec(), from);
                }
            }
        });
        server
    }

    pub fn endpoint(&self) -> String {
        format!("127.0.0.1:{}/voice", self.port)
    }

    pub fn endpoints(&self) -> Endpoints {
        endpoints("http://127.0.0.1:9", &format!("ws://127.0.0.1:{}/", self.port))
    }

    fn receive(&self, mut datagram: Vec<u8>, from: SocketAddr) {
        let delay = {
            let mut room = self.room.lock();
            if room.blocked.contains(&from) {
                return;
            }
            room.knobs.network.carry()
        };
        let this = self.clone();
        let mut deliver = move || {
            let out = this.room.lock().datagram(&mut datagram, from);
            out.into_iter().for_each(|(to, sealed)| this.send(to, sealed));
        };
        match delay {
            None => {}
            Some(Duration::ZERO) => deliver(),
            Some(delay) => {
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    deliver();
                });
            }
        }
    }

    fn send(&self, to: SocketAddr, datagram: Vec<u8>) {
        let delay = {
            let mut room = self.room.lock();
            if room.blocked.contains(&to) {
                return;
            }
            if let Some(tunnel) = room.tunnels.get(&to) {
                let _ = tunnel.send(datagram);
                return;
            }
            if !room.knobs.udp {
                return;
            }
            room.knobs.network.carry()
        };
        let udp = self.udp.clone();
        if let Some(delay) = delay {
            if delay.is_zero() && udp.try_send_to(&datagram, to).is_ok() {
                return;
            }
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                let _ = udp.send_to(&datagram, to).await;
            });
        }
    }

    async fn serve(self, stream: TcpStream) {
        let mut through = false;
        let check = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
            through = request.uri() == "/voice/tunnel";
            assert!(through || request.uri() == "/voice?v=8", "{}", request.uri());
            Ok(response)
        };
        let Ok(mut socket) = accept_hdr_async(stream, check).await else { return };
        if through {
            return self.carry(socket).await;
        }
        let (out, mut outgoing) = mpsc::unbounded_channel();
        let hello = json!({ "op": 8, "d": { "v": 8, "heartbeat_interval": self.room.lock().knobs.heartbeat } });
        socket.send(Message::text(hello.to_string())).await.unwrap();
        let mut me = 0;
        let code = loop {
            let message = tokio::select! {
                Some(message) = outgoing.recv() => match message {
                    Out::Cut => return,
                    Out::Message(message) => {
                        let last = message.is_close();
                        if socket.send(message).await.is_err() {
                            break None;
                        }
                        if last {
                            // To the end of what the client says: gone with something left to
                            // read, the system would throw the code away.
                            while let Some(Ok(_)) = socket.next().await {}
                            break None;
                        }
                        continue;
                    }
                },
                message = socket.next() => message,
            };
            match message {
                Some(Ok(Message::Text(text))) => {
                    let answer = self.room.lock().json(&mut me, &out, &serde_json::from_str(&text).unwrap());
                    if let Err(code) = answer {
                        let _ = out.send(Out::Message(close(code)));
                    }
                }
                Some(Ok(Message::Binary(bytes))) => self.dave(me, &bytes),
                Some(Ok(Message::Close(frame))) => {
                    break frame.map(|f| f.code.into());
                }
                Some(Ok(_)) => {}
                Some(Err(_)) | None => break None,
            }
        };
        let mut room = self.room.lock();
        room.closed.push((me, code));
        if code == Some(1000) {
            room.gone(me);
        }
    }

    async fn carry(self, mut socket: WebSocketStream<TcpStream>) {
        let token = socket.next().await.unwrap().unwrap();
        let ssrc = token.to_text().unwrap().strip_prefix("hush-tunnel-").unwrap().parse::<u32>().unwrap();
        // Of a range kept for nothing.
        let here = SocketAddr::from((0xF000_0000u32.to_be_bytes(), ssrc as u16));
        let (out, mut outgoing) = mpsc::unbounded_channel();
        self.room.lock().tunnels.insert(here, out);
        while self.room.lock().knobs.tunnel {
            tokio::select! {
                Some(datagram) = outgoing.recv() => {
                    let _ = socket.send(Message::binary(datagram)).await;
                }
                message = socket.next() => match message {
                    Some(Ok(Message::Binary(datagram))) => self.receive(datagram.to_vec(), here),
                    Some(Ok(Message::Ping(_))) => {}
                    _ => break,
                },
                () = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
        self.room.lock().tunnels.remove(&here);
    }

    fn dave(&self, me: u64, bytes: &[u8]) {
        let mut room = self.room.lock();
        room.received.push((me, bytes[0], json!(bytes.len())));
        match bytes[0] {
            26 if room.knobs.silent.contains(&26) => {}
            26 => room.package(me, &bytes[1..]),
            28 if room.knobs.silent.contains(&28) => {}
            28 => {
                if let Some(id) = room.commit(me, &bytes[1..]) {
                    let (this, patience) = (self.clone(), room.knobs.patience);
                    tokio::spawn(async move {
                        tokio::time::sleep(patience).await;
                        this.room.lock().execute(id);
                    });
                }
            }
            op => panic!("operation {op}"),
        }
    }

    // ---- What the tests do to it ----

    pub fn set(&self, f: impl FnOnce(&mut Knobs)) {
        f(&mut self.room.lock().knobs);
    }

    pub fn cut(&self, user: u64) {
        let _ = self.room.lock().peer(user).unwrap().out.send(Out::Cut);
    }

    pub fn close(&self, user: u64, code: u16) {
        let _ = self.room.lock().peer(user).unwrap().out.send(Out::Message(close(code)));
    }

    pub fn say(&self, user: u64, op: u8, d: Value) {
        self.room.lock().peer(user).unwrap().event(op, &d);
    }

    /// As it is, without a number.
    pub fn raw(&self, user: u64, message: Message) {
        self.room.lock().peer(user).unwrap().send(message);
    }

    /// A packet well sealed, as if it came from the owner of `ssrc`.
    pub fn sealed(&self, user: u64, packet: &Packet) -> Vec<u8> {
        let mut room = self.room.lock();
        let mut out = Vec::new();
        let (sealer, _) = room.peer(user).unwrap().seal.as_mut().unwrap();
        sealer.append(&mut out, |out| packet.write(out)).unwrap();
        out
    }

    pub fn datagram(&self, user: u64, datagram: &[u8]) {
        let to = self.room.lock().peer(user).unwrap().address.unwrap();
        self.udp.try_send_to(datagram, to).unwrap();
    }

    pub fn ssrc(&self, user: u64) -> u32 {
        self.room.lock().peer(user).unwrap().ssrc
    }

    /// Everybody of the encryption group starts again.
    pub fn renew(&self) {
        self.room.lock().renew();
    }
}

fn close(code: u16) -> Message {
    Message::Close(Some(CloseFrame { code: code.into(), reason: "".into() }))
}
