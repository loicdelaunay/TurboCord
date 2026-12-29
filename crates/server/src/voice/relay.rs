//! The packets of the calls: one UDP port for everybody, one thread that waits for the next
//! datagram and gives it to the others. It opens and seals the envelope that each connection
//! has, never the sound inside, which only the members of the call can decrypt.
//!
//! The other side of this module, the WebSockets, changes the table under its lock. The thread
//! never waits for anything else, and does nothing while nobody talks.

use super::{
    session::Session,
    tunnel::Tunnel,
    video::{Cx, Offer, Types, Videos},
};
use crate::{id::random, limit::address_key, net::listen_on};
use anyhow::{Context, Result};
use aws_lc_rs::hmac;
use parking_lot::{Condvar, Mutex, MutexGuard};
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket},
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use turbocord_model::{
    Snowflake,
    voice::{SpeakingFlags, Wants, close},
};
use turbocord_rtp::{
    Extensions, Header, Kind, MAX_LAYERS, OPUS, OVERHEAD, Opened, Opener, Packet, RENEW_BELOW, Role, Rtcp, Sealer,
    SessionKey, Side, Ssrcs,
    discovery::{self, Proof},
    ping, rtcp,
};

/// Longer than what goes through any usual network in one piece.
pub const MAX_DATAGRAM: usize = 2048;
/// For the pictures of a video, which come as hundreds of packets at once. The system may give less.
pub const SOCKET_BUFFER: usize = 1 << 20;
/// Of the packets of sound, besides the sound: 100 per second at most, with everything around.
const SOUND_OVERHEAD: u64 = 100 * 80;
/// In advance, for one very large picture.
const PICTURE: u64 = 1 << 20;
/// Reports about the network, per second: one every 100 ms, and requests after losses.
const REPORTS: u64 = 200;

/// What someone may do right now.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rules {
    pub talks: bool,
    pub shows: bool,
    pub hears: bool,
    pub priority: bool,
    /// Of the channel, in bits per second.
    pub bitrate: u32,
}

/// Bytes allowed per second, with `burst` in advance.
pub struct Budget {
    rate: u64,
    burst: u64,
    left: u64,
    at: Instant,
}

impl Budget {
    /// One second in advance: a thread that was kept waiting reads as much at once.
    pub fn new(rate: u64, now: Instant) -> Self {
        Self { rate, burst: rate, left: rate, at: now }
    }

    /// For one person who sends video: the pictures and the packets sent again.
    fn for_video(bitrate: u32, now: Instant) -> Self {
        let rate = u64::from(bitrate) * 3 / 2 / 8;
        Self { burst: rate + PICTURE, left: rate + PICTURE, ..Self::new(rate, now) }
    }

    /// The number of these packets. A small one costs as much work as a large one, for each viewer,
    /// and the sound waits meanwhile.
    fn for_video_packets(bitrate: u32, now: Instant) -> Self {
        let rate = u64::from(bitrate) * 3 / 2 / 8 / 500 + 200;
        Self { burst: rate + PICTURE / 1000, left: rate + PICTURE / 1000, ..Self::new(rate, now) }
    }

    pub fn rate(&self) -> u64 {
        self.rate
    }

    pub fn set(&mut self, rate: u64) {
        (self.rate, self.burst, self.left) = (rate, rate, self.left.min(rate));
    }

    fn refill(&mut self, now: Instant) {
        let won = now.saturating_duration_since(self.at).as_micros() as u64 * self.rate / 1_000_000;
        if won > 0 {
            (self.left, self.at) = ((self.left + won).min(self.burst), now);
        }
    }

    pub fn take(&mut self, bytes: usize, now: Instant) -> bool {
        self.refill(now);
        let left = self.left.checked_sub(bytes as u64);
        self.left = left.unwrap_or(self.left);
        left.is_some()
    }

    /// For what must leave a tenth of a second to the others.
    pub fn take_above(&mut self, bytes: usize, now: Instant) -> bool {
        self.refill(now);
        self.left >= self.burst / 10 + bytes as u64 && self.take(bytes, now)
    }

    /// Counts what has to go anyway.
    fn spend(&mut self, bytes: usize, now: Instant) {
        self.refill(now);
        self.left = self.left.saturating_sub(bytes as u64);
    }
}

/// Where packets come from, and go to.
#[derive(Clone)]
pub enum Place {
    Udp(SocketAddr),
    /// The WebSocket of someone whose network blocks UDP.
    Tunnel(Arc<Tunnel>),
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Udp(a), Self::Udp(b)) => a == b,
            (Self::Tunnel(a), Self::Tunnel(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

pub struct Peer {
    pub session: Arc<Session>,
    pub room: Snowflake,
    /// Where its WebSocket comes from: nothing is sent to another network without a proof.
    network: IpAddr,
    /// Where its last discovery came from.
    asked: Option<SocketAddr>,
    /// Where it receives.
    pub place: Option<Place>,
    /// Opened with the token of this call. At most one.
    tunnel: Option<Arc<Tunnel>>,
    /// Once the way to seal was chosen.
    ways: Option<(Opener, Sealer)>,
    rules: Rules,
    /// Has the keys of the others: until then there is nothing to send them.
    pub equipped: bool,
    /// Said, when connecting, to have a use for video. Otherwise anybody could fill their line with it.
    pub watches: bool,
    pub wants: Wants,
    pub types: Types,
    sound: Budget,
    video: Budget,
    video_packets: Budget,
    reports: Budget,
}

struct Table {
    /// By the SSRC of their sound, from which the others follow.
    peers: HashMap<u32, Peer>,
    rooms: HashMap<Snowflake, Vec<u32>>,
    by_address: HashMap<SocketAddr, u32>,
    /// Someone of a call was heard over UDP, or it was already said that nobody was.
    reached: bool,
    /// Everything that leaves. Video is what stops when it runs out.
    total: Budget,
    videos: Videos,
}

/// What goes out, built under the lock and sent after it.
#[derive(Default)]
pub struct Outbox {
    bytes: Vec<u8>,
    packets: Vec<(SocketAddr, Range<usize>)>,
    tunneled: Vec<(Arc<Tunnel>, Range<usize>)>,
    /// The packet being relayed, in clear.
    packet: Vec<u8>,
}

/// A socket for the packets, and what the system gave.
pub struct Bound {
    pub socket: UdpSocket,
    pub ipv6: bool,
    /// Bytes kept until they are read.
    pub buffer: usize,
}

pub fn bind(address: SocketAddr) -> io::Result<Bound> {
    let open = |address| listen_on(address, socket2::Type::DGRAM);
    let socket = open(address).or_else(|e| {
        // No IPv6 on this machine.
        let everywhere = address.ip() == IpAddr::from(Ipv6Addr::UNSPECIFIED);
        if everywhere { open((Ipv4Addr::UNSPECIFIED, address.port()).into()) } else { Err(e) }
    })?;
    let _ = socket.set_recv_buffer_size(SOCKET_BUFFER);
    let _ = socket.set_send_buffer_size(SOCKET_BUFFER);
    // Linux says twice what was asked: it counts what it needs itself.
    let buffer = socket.recv_buffer_size()? / if cfg!(target_os = "linux") { 2 } else { 1 };
    let socket = UdpSocket::from(socket);
    Ok(Bound { ipv6: socket.local_addr()?.is_ipv6(), socket, buffer })
}

pub struct Relay {
    socket: UdpSocket,
    pub port: u16,
    table: Mutex<Table>,
    /// Signs addresses, for clients to prove that they receive there.
    proofs: hmac::Key,
    stopping: AtomicBool,
    /// Something is due for the videos sooner than their thread thinks.
    due: Condvar,
    /// Bits per second of the video of one person.
    video: u32,
}

impl Relay {
    /// `total` and `video` are in bits per second.
    pub fn bind(address: SocketAddr, total: u64, video: u32) -> Result<Arc<Self>> {
        let socket = bind(address).with_context(|| format!("cannot listen on {address} (UDP)"))?.socket;
        let relay = Arc::new(Self {
            port: socket.local_addr()?.port(),
            socket,
            table: Mutex::new(Table {
                peers: HashMap::new(),
                rooms: HashMap::new(),
                by_address: HashMap::new(),
                reached: false,
                total: Budget::new(total / 8, Instant::now()),
                videos: Videos::new(video, Instant::now()),
            }),
            proofs: hmac::Key::new(hmac::HMAC_SHA256, &random::<32>()),
            stopping: AtomicBool::new(false),
            due: Condvar::new(),
            video,
        });
        let thread = |name: &str| std::thread::Builder::new().name(name.into()).stack_size(256 << 10);
        let (packets, videos) = (relay.clone(), relay.clone());
        thread("voice").spawn(move || packets.run())?;
        thread("voice-video").spawn(move || videos.run_videos())?;
        Ok(relay)
    }

    /// Whether clients can come over IPv6.
    pub fn is_ipv6(&self) -> bool {
        self.socket.local_addr().is_ok_and(|a| a.is_ipv6())
    }

    /// Ends the thread, and the tunnels.
    pub fn stop(&self) {
        self.stopping.store(true, Relaxed);
        let table = self.table.lock();
        table.peers.values().flat_map(|peer| &peer.tunnel).for_each(|tunnel| tunnel.close());
        // Under the lock: the thread is waiting, or will look before it does.
        self.due.notify_all();
        drop(table);
        // It only looks when something comes.
        if let Ok(own) = self.socket.local_addr() {
            let ip = match own.ip() {
                ip if !ip.is_unspecified() => ip,
                IpAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
                IpAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
            };
            let _ = self.socket.send_to(&[0], (ip, own.port()));
        }
    }

    // ---- For the WebSockets -----------------------------------------------

    /// Knows someone, who can then look for their address. False if the SSRC is taken.
    pub fn add(&self, session: &Arc<Session>, rules: Rules, watches: bool) -> bool {
        let (mut table, now) = (self.table.lock(), Instant::now());
        let id = session.ssrcs.sound();
        if table.peers.contains_key(&id) {
            return false;
        }
        let peer = Peer {
            session: session.clone(),
            room: session.room,
            network: session.address(),
            asked: None,
            place: None,
            tunnel: None,
            ways: None,
            rules,
            equipped: false,
            watches,
            wants: Wants::default(),
            types: Types::default(),
            sound: Budget::new(sound_rate(rules.bitrate), now),
            video: Budget::for_video(self.video, now),
            video_packets: Budget::for_video_packets(self.video, now),
            reports: Budget::new(REPORTS, now),
        };
        table.peers.insert(id, peer);
        true
    }

    /// Lets someone talk and hear, sealing with `key`. `proof` is what the discovery from
    /// `declared` answered, if they repeated it. No port means their tunnel. Returns whether it is
    /// known where they receive.
    pub fn open(&self, ssrcs: Ssrcs, key: SessionKey, declared: Option<(IpAddr, u16)>, proof: Option<Proof>) -> bool {
        let mut table = self.table.lock();
        let id = ssrcs.sound();
        let Some(peer) = table.peers.get_mut(&id) else { return false };
        peer.ways = Some((Opener::new(key.clone(), Some(Side::Client)), Sealer::new(key, Side::Server)));
        let proven = |from: &SocketAddr| {
            let here =
                declared.is_some_and(|(ip, port)| (ip.to_canonical(), port) == (from.ip().to_canonical(), from.port()));
            here && proof.is_some_and(|p| self.checks(id, *from, p))
        };
        let tunnel = peer.tunnel.clone().filter(|_| declared.is_some_and(|(_, port)| port == 0));
        let asked = || peer.asked.filter(|from| admits(peer.network, from) || proven(from)).map(Place::Udp);
        let place = tunnel.map(Place::Tunnel).or_else(asked);
        let room = peer.room;
        table.rooms.entry(room).or_default().push(id);
        let known = place.is_some();
        if let Some(place) = place {
            table.place(id, place);
        }
        known
    }

    /// Wakes the thread of the videos up if it has to be sooner than it thinks.
    fn notify(&self, mut table: MutexGuard<Table>) {
        let urgent = std::mem::take(&mut table.videos.urgent);
        drop(table);
        if urgent {
            self.due.notify_one();
        }
    }

    /// Changes something about the videos, and sends what follows.
    fn change<T>(&self, change: impl FnOnce(&mut Videos, &mut Cx) -> T) -> T {
        let mut out = Outbox::default();
        let mut table = self.table.lock();
        let done = table.videos(Instant::now(), &mut out, change);
        self.notify(table);
        self.send(&mut out);
        done
    }

    /// What someone says that they send, the best quality first. All `None` for the end of it.
    pub fn show(&self, ssrcs: Ssrcs, offers: [Option<Offer>; MAX_LAYERS as usize]) {
        self.change(|videos, cx| videos.show(cx, ssrcs.sound(), offers));
    }

    /// The types that their packets of video have, both ways.
    pub fn set_types(&self, ssrcs: Ssrcs, types: Types) {
        if let Some(peer) = self.table.lock().peers.get_mut(&ssrcs.sound()) {
            peer.types = types;
        }
    }

    /// Whether one more person can watch something without spoiling it for the others.
    pub fn has_room(&self) -> bool {
        self.change(|videos, cx| videos.has_room(cx.total.rate() * 8))
    }

    pub fn remove(&self, ssrcs: Ssrcs) {
        let id = ssrcs.sound();
        self.change(|videos, cx| {
            if let Some(room) = cx.peers.get(&id).map(|peer| peer.room) {
                videos.leave(cx, id, room);
            }
        });
        let mut table = self.table.lock();
        let Some(peer) = table.peers.remove(&id) else { return };
        peer.tunnel.iter().for_each(|tunnel| tunnel.close());
        table.leave_address(id, peer.place.as_ref());
        if let Some(room) = table.rooms.get_mut(&peer.room) {
            room.retain(|other| *other != id);
            if room.is_empty() {
                table.rooms.remove(&peer.room);
            }
        }
    }

    pub fn set_rules(&self, ssrcs: Ssrcs, rules: Rules) {
        self.change(|videos, cx| {
            let Some(peer) = cx.peers.get_mut(&ssrcs.sound()) else { return };
            if peer.rules.bitrate != rules.bitrate {
                peer.sound.set(sound_rate(rules.bitrate));
            }
            let stops = peer.rules.shows && !rules.shows;
            peer.rules = rules;
            if stops {
                videos.hide(cx, ssrcs.sound());
            }
        });
    }

    pub fn rules(&self, ssrcs: Ssrcs) -> Rules {
        self.table.lock().peers.get(&ssrcs.sound()).map(|p| p.rules).unwrap_or_default()
    }

    pub fn set_equipped(&self, ssrcs: Ssrcs) {
        self.change(|videos, cx| {
            let Some(peer) = cx.peers.get_mut(&ssrcs.sound()) else { return };
            peer.equipped = true;
            videos.refresh(cx, ssrcs.sound());
        });
    }

    pub fn set_wants(&self, ssrcs: Ssrcs, wants: Wants) {
        self.change(|videos, cx| {
            let Some(peer) = cx.peers.get_mut(&ssrcs.sound()) else { return };
            peer.wants = wants;
            videos.refresh(cx, ssrcs.sound());
        });
    }

    /// Their WebSocket came back from somewhere, maybe another network.
    pub fn moved(&self, session: &Session) {
        if let Some(peer) = self.table.lock().peers.get_mut(&session.ssrcs.sound()) {
            peer.network = session.address();
        }
    }

    /// Another way to the same call, for the one it was given to. It takes the place of the former
    /// one, and nothing goes through it until something comes from there.
    pub fn open_tunnel(&self, ssrcs: Ssrcs) -> Option<Arc<Tunnel>> {
        let mut table = self.table.lock();
        let peer = table.peers.get_mut(&ssrcs.sound())?;
        let tunnel = Arc::new(Tunnel::new(ssrcs.sound()));
        if let Some(former) = peer.tunnel.replace(tunnel.clone()) {
            former.close();
            if peer.place == Some(Place::Tunnel(former)) {
                peer.place = None;
            }
        }
        if !std::mem::replace(&mut table.reached, true) {
            tracing::warn!(
                "voice: someone goes through HTTPS, with more delay, and nobody was ever reached over UDP. If it is so \
                 for everybody, port {} is closed in a firewall: `turbocord-server check` tells more",
                self.port
            );
        }
        Some(tunnel)
    }

    /// The WebSocket is gone. Their next packet tells where they are.
    pub fn leave_tunnel(&self, tunnel: &Arc<Tunnel>) {
        let mut table = self.table.lock();
        let Some(peer) = table.peers.get_mut(&tunnel.owner) else { return };
        if peer.tunnel.as_ref().is_some_and(|own| Arc::ptr_eq(own, tunnel)) {
            peer.tunnel = None;
        }
        let place = Place::Tunnel(tunnel.clone());
        peer.place.take_if(|own| *own == place);
    }

    /// A datagram that came through a tunnel.
    pub fn receive_through(&self, tunnel: &Arc<Tunnel>, datagram: &mut [u8], out: &mut Outbox) {
        self.receive(datagram, &Place::Tunnel(tunnel.clone()), out);
        self.send(out);
    }

    fn signed(ssrc: u32, address: SocketAddr) -> [u8; 22] {
        let mut out = [0; 22];
        out[..4].copy_from_slice(&ssrc.to_be_bytes());
        let ip = match address.ip().to_canonical() {
            IpAddr::V4(ip) => ip.to_ipv6_mapped(),
            IpAddr::V6(ip) => ip,
        };
        out[4..20].copy_from_slice(&ip.octets());
        out[20..].copy_from_slice(&address.port().to_be_bytes());
        out
    }

    fn proof(&self, ssrc: u32, address: SocketAddr) -> Proof {
        let tag = hmac::sign(&self.proofs, &Self::signed(ssrc, address));
        let mut proof = [0; 16];
        proof.copy_from_slice(&tag.as_ref()[..16]);
        Proof(proof)
    }

    fn checks(&self, ssrc: u32, address: SocketAddr, proof: Proof) -> bool {
        aws_lc_rs::constant_time::verify_slices_are_equal(&self.proof(ssrc, address).0, &proof.0).is_ok()
    }

    // ---- The thread -------------------------------------------------------

    fn run(&self) {
        let mut buffer = [0; MAX_DATAGRAM];
        let mut outbox = Outbox::default();
        let mut failures = 0u32;
        while !self.stopping.load(Relaxed) {
            let (length, from) = match self.socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(e) if matches!(e.kind(), io::ErrorKind::Interrupted | io::ErrorKind::ConnectionReset) => continue,
                Err(e) => {
                    // Never seen, but it must not turn in circles.
                    if failures == 0 {
                        tracing::error!("voice: cannot receive: {e}");
                    }
                    failures += 1;
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
            };
            failures = 0;
            self.receive(&mut buffer[..length], &Place::Udp(from), &mut outbox);
            self.send(&mut outbox);
        }
    }

    /// What the videos need when nothing comes: spreading what leaves, asking again for what is
    /// missing. Sleeps for as long as nobody shows anything.
    fn run_videos(&self) {
        let mut out = Outbox::default();
        let mut table = self.table.lock();
        while !self.stopping.load(Relaxed) {
            let now = Instant::now();
            match table.videos.deadline {
                None => self.due.wait(&mut table),
                Some(deadline) if deadline > now => _ = self.due.wait_until(&mut table, deadline),
                Some(_) => {
                    table.videos(now, &mut out, |videos, cx| videos.tick(cx));
                    drop(table);
                    self.send(&mut out);
                    table = self.table.lock();
                }
            }
        }
    }

    /// Sends what was prepared, and empties it.
    fn send(&self, out: &mut Outbox) {
        for (tunnel, range) in out.tunneled.drain(..) {
            tunnel.send(out.bytes.get(range).unwrap_or_default());
        }
        if !out.packets.is_empty() {
            self.send_packets(out);
        }
        out.bytes.clear();
        out.packets.clear();
    }

    /// Strangers get no answer, and no answer is longer than the question.
    fn receive(&self, datagram: &mut [u8], from: &Place, out: &mut Outbox) {
        match Kind::of(datagram) {
            Some(Kind::Discovery) => {
                let Some((ssrc, prove)) = discovery::read_request(datagram) else { return };
                // There is no address in a tunnel, and nothing to prove: it had the token.
                let mut answer =
                    discovery::Response { ssrc, address: Ipv4Addr::UNSPECIFIED.into(), port: 0, proof: None };
                match from {
                    Place::Udp(address) => {
                        let mut table = self.table.lock();
                        let Some(peer) = table.peers.get_mut(&ssrc) else { return };
                        peer.asked = Some(*address);
                        table.reached = true;
                        drop(table);
                        (answer.address, answer.port) = (address.ip(), address.port());
                        answer.proof = prove.then(|| self.proof(ssrc, *address));
                    }
                    Place::Tunnel(tunnel) if tunnel.owner != ssrc => return,
                    Place::Tunnel(_) => {}
                }
                out.add(from, &answer.to_bytes());
            }
            Some(Kind::Ping) => {
                // Only where their packets are sent: an answer tells that they arrive.
                let table = self.table.lock();
                let known = match from {
                    Place::Udp(address) => table.by_address.contains_key(address),
                    Place::Tunnel(tunnel) => {
                        table.peers.get(&tunnel.owner).is_some_and(|p| p.place.as_ref() == Some(from))
                    }
                };
                drop(table);
                if known && let Some(answer) = ping::answer(datagram) {
                    out.add(from, &answer);
                }
            }
            Some(Kind::Rtp) => {
                let mut table = self.table.lock();
                table.relay(datagram, from, Instant::now(), out);
                self.notify(table);
            }
            // About the videos. An empty one only shows where they are.
            Some(Kind::Rtcp) => {
                let mut table = self.table.lock();
                table.hear(datagram, from, Instant::now(), out);
                self.notify(table);
            }
            None => {}
        }
    }

    /// One call to the system for all: most of the cost of a call is there. What does not leave at
    /// once is lost, since sound that is late is worth nothing.
    #[cfg(target_os = "linux")]
    fn send_packets(&self, out: &Outbox) {
        use rustix::net::{MMsgHdr, SendAncillaryBuffer, SendFlags, SocketAddrAny, sendmmsg};
        let slice = |range: &Range<usize>| [io::IoSlice::new(out.bytes.get(range.clone()).unwrap_or_default())];
        let to: Vec<SocketAddrAny> = out.packets.iter().map(|(to, _)| (*to).into()).collect();
        let slices: Vec<_> = out.packets.iter().map(|(_, range)| slice(range)).collect();
        let mut control: Vec<_> = to.iter().map(|_| SendAncillaryBuffer::default()).collect();
        let parts = to.iter().zip(&slices).zip(&mut control);
        let mut messages: Vec<_> = parts.map(|((to, data), c)| MMsgHdr::new_with_addr(to, data, c)).collect();
        let mut left = &mut messages[..];
        while !left.is_empty() {
            let sent = match sendmmsg(&self.socket, left, SendFlags::DONTWAIT) {
                Ok(sent) => sent.max(1),
                Err(rustix::io::Errno::INTR) => continue,
                // The first one could not go: the others still can.
                Err(_) => 1,
            };
            left = left.get_mut(sent..).unwrap_or_default();
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn send_packets(&self, out: &Outbox) {
        for (to, range) in &out.packets {
            let _ = self.socket.send_to(out.bytes.get(range.clone()).unwrap_or_default(), to);
        }
    }
}

/// Half as much again as the channel allows, since an encoder only keeps to it on average.
fn sound_rate(bitrate: u32) -> u64 {
    u64::from(bitrate) * 3 / 2 / 8 + SOUND_OVERHEAD
}

impl Outbox {
    fn add(&mut self, to: &Place, datagram: &[u8]) {
        let start = self.bytes.len();
        self.bytes.extend(datagram);
        self.address(to, start);
    }

    /// What was written since `start` is for them.
    fn address(&mut self, to: &Place, start: usize) {
        let range = start..self.bytes.len();
        match to {
            Place::Udp(address) => self.packets.push((*address, range)),
            Place::Tunnel(tunnel) => self.tunneled.push((tunnel.clone(), range)),
        }
    }
}

/// Whether an address is of the network from which someone's WebSocket comes.
fn admits(network: IpAddr, address: &SocketAddr) -> bool {
    address_key(address.ip()) == network
}

impl Peer {
    /// Seals a packet of ours for them.
    pub fn send(&mut self, out: &mut Outbox, write: impl FnOnce(&mut Vec<u8>)) {
        let (Some(place), Some((_, sealer))) = (&self.place, &mut self.ways) else { return };
        let start = out.bytes.len();
        if sealer.append(&mut out.bytes, write).is_err() {
            return;
        }
        out.address(place, start);
        if sealer.left() < RENEW_BELOW {
            self.session.end(close::SESSION_INVALID);
        }
    }

    pub fn report(&mut self, messages: &[Rtcp], out: &mut Outbox) {
        self.send(out, |out| messages.iter().for_each(|message| message.write(out)));
    }

    /// Whether they may be found there because a good packet comes from it. A tunnel is theirs.
    fn may_be_at(&self, place: &Place) -> bool {
        match place {
            Place::Udp(address) => admits(self.network, address),
            Place::Tunnel(tunnel) => self.tunnel.as_ref().is_some_and(|own| Arc::ptr_eq(own, tunnel)),
        }
    }
}

impl Table {
    fn videos<T>(&mut self, now: Instant, out: &mut Outbox, change: impl FnOnce(&mut Videos, &mut Cx) -> T) -> T {
        let Self { peers, rooms, total, videos, .. } = self;
        change(videos, &mut Cx { peers, rooms, total, out, now })
    }

    /// Sends what is for `id` there from now on.
    fn place(&mut self, id: u32, place: Place) {
        let Some(peer) = self.peers.get_mut(&id) else { return };
        let former = peer.place.replace(place.clone());
        if former.is_none() {
            // The videos could not go anywhere until now.
            self.videos.look_soon();
        }
        self.leave_address(id, former.as_ref());
        if let Place::Udp(address) = place {
            self.by_address.insert(address, id);
        }
    }

    fn leave_address(&mut self, id: u32, place: Option<&Place>) {
        if let Some(Place::Udp(address)) = place
            && self.by_address.get(address) == Some(&id)
        {
            self.by_address.remove(address);
        }
    }

    /// Opens what the owner of `ssrc` sealed, and follows them if they moved.
    fn enter<'a>(&mut self, ssrc: u32, datagram: &'a mut [u8], from: &Place) -> Option<(u32, Opened<'a>)> {
        let id = Ssrcs::of(ssrc).sound();
        if matches!(from, Place::Tunnel(tunnel) if tunnel.owner != id) {
            return None;
        }
        let peer = self.peers.get_mut(&id)?;
        let opened = peer.ways.as_mut()?.0.open(datagram).ok()?;
        if opened.counter >= (1 << 31) - RENEW_BELOW {
            peer.session.end(close::SESSION_INVALID);
        }
        if peer.place.as_ref() != Some(from) && opened.newest && peer.may_be_at(from) {
            self.place(id, from.clone());
        }
        Some((id, opened))
    }

    /// Gives a packet to the others.
    fn relay(&mut self, datagram: &mut [u8], from: &Place, now: Instant, out: &mut Outbox) -> Option<()> {
        let ssrc = Header::read(datagram)?.ssrc;
        let (id, opened) = self.enter(ssrc, datagram, from)?;
        let packet = Packet::read(opened.packet)?;
        let peer = self.peers.get_mut(&id)?;
        let size = opened.packet.len() + OVERHEAD;
        let role = peer.session.ssrcs.role(ssrc)?;
        if role != Role::Sound {
            let fits = packet.header.payload_type != OPUS;
            (peer.rules.shows && fits && peer.video.take(size, now) && peer.video_packets.take(1, now)).then_some(())?;
            return self.videos(now, out, |videos, cx| videos.receive(cx, id, role, &packet));
        }
        let fits = packet.header.payload_type == OPUS && !packet.payload.is_empty();
        (peer.rules.talks && fits && peer.sound.take(size, now)).then_some(())?;
        // Written again from what is understood: nothing else gets through.
        let flags = |f: u8| if peer.rules.priority { f } else { f & !(SpeakingFlags::PRIORITY.bits() as u8) };
        let extensions = Extensions {
            speaking: packet.extensions.speaking.map(flags),
            // These two measure the way to us.
            send_time: None,
            transport_sequence: None,
            ..packet.extensions
        };
        out.packet.clear();
        Packet { extensions, ..packet }.write(&mut out.packet);
        let packet = std::mem::take(&mut out.packet);
        for other in self.rooms.get(&peer.room)?.iter().filter(|other| **other != id) {
            let Some(peer) = self.peers.get_mut(other) else { continue };
            if peer.equipped && peer.rules.hears && peer.wants.quality(ssrc) > 0 {
                peer.send(out, |out| out.extend(&packet));
            }
        }
        out.packet = packet;
        self.total.spend(out.bytes.len(), now);
        Some(())
    }

    /// What someone says of the packets, to us only.
    fn hear(&mut self, datagram: &mut [u8], from: &Place, now: Instant, out: &mut Outbox) -> Option<()> {
        let ssrc = u32::from_be_bytes(*datagram.get(4..8)?.first_chunk()?);
        let (id, opened) = self.enter(ssrc, datagram, from)?;
        // Each one may be about thousands of packets.
        for message in rtcp::read(opened.packet) {
            self.peers.get_mut(&id)?.reports.take(1, now).then_some(())?;
            self.videos(now, out, |videos, cx| videos.hear(cx, id, &message));
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_rtp::{H264, H264_REPAIR, Mode, SILENCE, h264};

    const ROOM: Snowflake = Snowflake(7);
    const RULES: Rules = Rules { talks: true, shows: true, hears: true, priority: false, bitrate: 64_000 };

    /// Someone in the call, whose WebSocket comes from `network`.
    struct Caller {
        socket: UdpSocket,
        session: Arc<Session>,
        sealer: Sealer,
        opener: Opener,
        sequence: u16,
    }

    fn relay() -> Arc<Relay> {
        Relay::bind("127.0.0.1:0".parse().unwrap(), 80_000_000, 4_000_000).unwrap()
    }

    fn join(relay: &Relay, number: u32, network: &str) -> Caller {
        let ssrcs = Ssrcs::new(number * 8);
        let session = Arc::new(Session::new(Snowflake(number.into()), ROOM, ssrcs, network.parse().unwrap()));
        assert!(relay.add(&session, RULES, true));
        assert!(!relay.add(&session, RULES, true), "a number for two");
        let key = SessionKey::new(Mode::Aes256Gcm, &[number as u8; 32]);
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(("127.0.0.1", relay.port)).unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let (sealer, opener) = (Sealer::new(key.clone(), Side::Client), Opener::new(key, Some(Side::Server)));
        Caller { socket, session, sealer, opener, sequence: 0 }
    }

    impl Caller {
        fn discover(&self) -> discovery::Response {
            self.socket.send(&discovery::request(self.session.ssrcs.sound(), true)).unwrap();
            let mut buffer = [0; 100];
            let length = self.socket.recv(&mut buffer).unwrap();
            discovery::Response::read(&buffer[..length]).unwrap()
        }

        fn enter(&self, relay: &Relay, declared: Option<(IpAddr, u16)>, proof: Option<Proof>) -> bool {
            let key = SessionKey::new(Mode::Aes256Gcm, &[self.session.user.0 as u8; 32]);
            let known = relay.open(self.session.ssrcs, key, declared, proof);
            relay.set_equipped(self.session.ssrcs);
            known
        }

        fn packet(&mut self, ssrc: u32, payload_type: u8, payload: &[u8]) -> Vec<u8> {
            self.sequence = self.sequence.wrapping_add(1);
            let header = Header { marker: false, payload_type, sequence: self.sequence, timestamp: 0, ssrc };
            let mut out = Vec::new();
            let packet = Packet { header, payload, ..Default::default() };
            self.sealer.append(&mut out, |out| packet.write(out)).unwrap();
            out
        }

        fn say(&mut self, payload: &[u8]) {
            let packet = self.packet(self.session.ssrcs.sound(), OPUS, payload);
            self.socket.send(&packet).unwrap();
        }

        /// The next packet of someone else. What the relay says itself is left aside, with what it
        /// sends again.
        fn hear(&mut self) -> Option<Vec<u8>> {
            loop {
                let (kind, payload) = self.hear_any()?;
                if kind != H264_REPAIR {
                    return Some(payload);
                }
            }
        }

        fn hear_any(&mut self) -> Option<(u8, Vec<u8>)> {
            loop {
                let mut buffer = [0; 2048];
                let length = self.socket.recv(&mut buffer).ok()?;
                let kind = Kind::of(&buffer[..length]);
                let opened = self.opener.open(&mut buffer[..length]).unwrap();
                if kind == Some(Kind::Rtp) {
                    let packet = Packet::read(opened.packet).unwrap();
                    return Some((packet.header.payload_type, packet.payload.to_vec()));
                }
            }
        }

        /// What the relay says of our packets, until this or until it is silent.
        fn told(&mut self, last: impl Fn(&Rtcp) -> bool) -> Vec<Rtcp> {
            let (mut all, mut buffer) = (Vec::new(), [0; 2048]);
            while !all.iter().any(&last)
                && let Ok(length) = self.socket.recv(&mut buffer)
            {
                let kind = Kind::of(&buffer[..length]);
                let opened = self.opener.open(&mut buffer[..length]).unwrap();
                if kind == Some(Kind::Rtcp) {
                    all.extend(rtcp::read(opened.packet));
                }
            }
            all
        }

        fn report(&mut self, message: &Rtcp) {
            let mut out = Vec::new();
            self.sealer.append(&mut out, |out| message.write(out)).unwrap();
            self.socket.send(&out).unwrap();
        }
    }

    #[test]
    fn nothing_is_sent_to_an_address_that_nobody_vouched_for() {
        let relay = relay();
        let mut a = join(&relay, 1, "127.0.0.1");
        a.discover();
        assert!(a.enter(&relay, None, None), "the same network as their WebSocket");
        // From another network: the proof counts, and only for the place it was given to.
        let mut b = join(&relay, 2, "203.0.113.7");
        let found = b.discover();
        let place = Some((found.address, found.port));
        let other = UdpSocket::bind("127.0.0.1:0").unwrap();
        other.send_to(&discovery::request(b.session.ssrcs.sound(), true), ("127.0.0.1", relay.port)).unwrap();
        let mut buffer = [0; 100];
        other.recv(&mut buffer).unwrap();
        assert!(!b.enter(&relay, place, found.proof), "someone else asked since");
        relay.remove(b.session.ssrcs);
        let invented = Some(Proof([1; 16]));
        for (shift, proof) in [(0, Some(None)), (0, Some(invented)), (1, None)] {
            b = join(&relay, 2, "203.0.113.7");
            let found = b.discover();
            let declared = Some((found.address, found.port ^ shift));
            assert!(!b.enter(&relay, declared, proof.unwrap_or(found.proof)));
            // Their packets are good, which says nothing of where they receive.
            b.say(b"hello");
            assert_eq!(a.hear().as_deref(), Some(&b"hello"[..]));
            a.say(b"hello");
            assert_eq!(b.hear(), None);
            relay.remove(b.session.ssrcs);
        }
        b = join(&relay, 2, "203.0.113.7");
        let found = b.discover();
        assert!(b.enter(&relay, Some((found.address, found.port)), found.proof));
        a.say(b"hello");
        assert_eq!(b.hear().as_deref(), Some(&b"hello"[..]));
        relay.stop();
    }

    #[test]
    fn an_old_packet_diverts_nobody() {
        let relay = relay();
        let (mut a, mut b) = (join(&relay, 1, "127.0.0.1"), join(&relay, 2, "127.0.0.1"));
        for one in [&a, &b] {
            one.discover();
            assert!(one.enter(&relay, None, None));
        }
        let sound = b.session.ssrcs.sound();
        let (first, second) = (b.packet(sound, OPUS, b"1"), b.packet(sound, OPUS, b"2"));
        b.socket.send(&second).unwrap();
        assert_eq!(a.hear().as_deref(), Some(&b"2"[..]));
        // Held on the way, then sent from elsewhere: heard, but the call stays where it is.
        let thief = UdpSocket::bind("127.0.0.1:0").unwrap();
        thief.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        for stolen in [&first, &second] {
            thief.send_to(stolen, ("127.0.0.1", relay.port)).unwrap();
        }
        assert_eq!(a.hear().as_deref(), Some(&b"1"[..]));
        assert_eq!(a.hear(), None, "the second one was already received");
        a.say(b"3");
        assert_eq!(b.hear().as_deref(), Some(&b"3"[..]));
        assert!(thief.recv(&mut [0; 100]).is_err());
        // Another room hears nothing.
        relay.remove(b.session.ssrcs);
        b.say(b"4");
        assert_eq!(a.hear(), None);
        relay.stop();
    }

    #[test]
    fn only_what_is_allowed_goes_through() {
        let relay = relay();
        let (mut a, mut b) = (join(&relay, 1, "127.0.0.1"), join(&relay, 2, "127.0.0.1"));
        for one in [&a, &b] {
            one.discover();
            assert!(one.enter(&relay, None, None));
        }
        let (own, others) = (a.session.ssrcs, b.session.ssrcs);
        // The beginning of a whole picture, and the same sent again under its first number.
        const WHOLE: &[u8] = b"\x67x";
        for (ssrc, kind, payload, passes) in [
            (own.sound(), OPUS, &SILENCE[..], true),
            (own.sound(), H264, b"x", false),
            (own.sound(), OPUS, b"", false),
            (own.video(0), H264, WHOLE, true),
            (own.video(0), H264, b"\x41x", true),
            (own.repair(1), H264_REPAIR, b"\x01\x01\x65x", false),
            (own.video(0), H264_REPAIR, WHOLE, false),
            (own.video(0), OPUS, WHOLE, false),
            (own.sound() + 5, OPUS, b"x", false),
            (others.sound(), OPUS, b"x", false),
        ] {
            let packet = a.packet(ssrc, kind, payload);
            a.socket.send(&packet).unwrap();
            assert_eq!(b.hear().is_some(), passes, "{ssrc} {kind}");
        }
        let video = |a: &mut Caller| {
            let packet = a.packet(own.video(0), H264, WHOLE);
            a.socket.send(&packet).unwrap();
        };
        relay.set_rules(own, Rules { shows: false, ..RULES });
        video(&mut a);
        assert_eq!(b.hear(), None);
        relay.set_rules(own, RULES);
        relay.set_wants(others, Wants { streams: [(own.video(0), 0)].into(), ..Default::default() });
        video(&mut a);
        assert_eq!(b.hear(), None);
        relay.set_wants(others, Wants::default());
        video(&mut a);
        assert!(b.hear().is_some());
        // The one before was recent enough to be sent too.
        while b.hear().is_some() {}
        // Someone who did not say, when connecting, that they watch.
        relay.table.lock().peers.get_mut(&others.sound()).unwrap().watches = false;
        relay.set_wants(others, Wants::default());
        video(&mut a);
        assert_eq!(b.hear(), None);
        a.say(b"x");
        assert!(b.hear().is_some());
        // Reports stay with the relay.
        let mut report = Vec::new();
        let pli = Rtcp::Pli { sender: own.sound(), media: others.video(0) };
        a.sealer.append(&mut report, |out| pli.write(out)).unwrap();
        a.socket.send(&report).unwrap();
        assert_eq!(b.hear(), None);
        relay.stop();
    }

    /// Two people, the second one watching.
    fn pair(relay: &Relay) -> (Caller, Caller) {
        let (a, b) = (join(relay, 1, "127.0.0.1"), join(relay, 2, "127.0.0.1"));
        for one in [&a, &b] {
            one.discover();
            assert!(one.enter(relay, None, None));
        }
        (a, b)
    }

    /// Sends a whole picture of `size` bytes.
    fn film(a: &mut Caller, size: usize) -> usize {
        let picture = [&[0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x65, 0x88][..], &vec![7; size]].concat();
        let parts = h264::split(&picture, h264::MAX_PAYLOAD);
        let ssrc = a.session.ssrcs.video(0);
        for part in &parts {
            let packet = a.packet(ssrc, H264, part);
            a.socket.send(&packet).unwrap();
        }
        parts.len()
    }

    #[test]
    fn requests_without_end_cost_neither_the_author_nor_the_server() {
        let relay = relay();
        let (mut a, mut b) = pair(&relay);
        let (own, media) = (b.session.ssrcs.sound(), a.session.ssrcs.video(0));
        let count = film(&mut a, 20_000);
        let mut received = 0;
        while b.hear().is_some() {
            received += 1;
        }
        assert_eq!(received, count);
        a.told(|_| false);
        let start = Instant::now();
        // Each one asks for everything again, which is a hundred times larger.
        for i in 0..5000u16 {
            b.report(&Rtcp::Nack { sender: own, media, lost: (0..count as u16).collect() });
            b.report(&Rtcp::Nack { sender: own, media, lost: (i..i.saturating_add(4000)).collect() });
            b.report(&Rtcp::Pli { sender: own, media });
        }
        let mut again = 0;
        while b.hear_any().is_some() {
            again += 1;
        }
        let elapsed = start.elapsed().as_secs() + 2;
        let asked = a.told(|_| false);
        let wholes = asked.iter().filter(|m| matches!(m, Rtcp::Pli { .. })).count() as u64;
        assert!(wholes <= elapsed, "{wholes} in {elapsed} s");
        // Half of what their line is thought to carry, and the whole picture once a second.
        assert!(again as u64 <= elapsed * (60 + count as u64 * 2) + 200, "{again} packets in {elapsed} s");
        // The sound was never held back.
        a.say(b"still here");
        assert_eq!(b.hear().as_deref(), Some(&b"still here"[..]));
        relay.stop();
    }

    #[test]
    fn what_is_lost_is_asked_from_the_author_and_kept_for_the_others() {
        let relay = relay();
        let (mut a, mut b) = pair(&relay);
        let ssrcs = a.session.ssrcs;
        film(&mut a, 100);
        assert!(b.hear().is_some());
        let lost = a.packet(ssrcs.video(0), H264, b"\x41lost");
        let after = a.packet(ssrcs.video(0), H264, b"\x41after");
        a.socket.send(&after).unwrap();
        let number = a.sequence - 1;
        let is_it =
            |m: &Rtcp| matches!(m, Rtcp::Nack { media, lost, .. } if *media == ssrcs.video(0) && *lost == [number]);
        let asked = a.told(is_it);
        assert!(asked.iter().any(is_it), "{asked:?}");
        // Both ways of sending it again, the second one being of no use.
        let again = a.packet(ssrcs.repair(0), H264_REPAIR, &turbocord_rtp::write_repair(number, b"\x41lost"));
        a.socket.send(&again).unwrap();
        a.socket.send(&lost).unwrap();
        assert_eq!(b.hear().as_deref(), Some(&b"\x41after"[..]));
        assert_eq!(b.hear().as_deref(), Some(&b"\x41lost"[..]));
        assert_eq!(b.hear(), None);
        relay.stop();
    }

    #[test]
    fn nobody_sends_what_was_not_announced_nor_more_than_allowed() {
        let relay = relay();
        let (mut a, mut b) = pair(&relay);
        relay.show(a.session.ssrcs, [None, Some(Offer::default())]);
        film(&mut a, 100);
        assert_eq!(b.hear(), None, "the best quality was not announced");
        relay.show(a.session.ssrcs, [Some(Offer::default()), None]);
        film(&mut a, 100);
        assert!(b.hear().is_some());
        // 4 Mb/s and half as much again, after one very large picture.
        let (start, mut sent) = (Instant::now(), 0);
        while start.elapsed() < Duration::from_secs(2) {
            sent += film(&mut a, 40_000);
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut passed = 0;
        while b.hear().is_some() {
            passed += 1;
        }
        let most = (2 * 6_000_000 / 8 + 2 * PICTURE as usize) / 1000;
        assert!(passed < most, "{passed} of {sent}");
        relay.stop();
    }

    /// Gives a datagram to the relay at an invented instant. Returns what leaves for each address.
    fn give(relay: &Relay, from: &Caller, mut datagram: Vec<u8>, now: Instant) -> Vec<SocketAddr> {
        let (mut out, place) = (Outbox::default(), Place::Udp(from.socket.local_addr().unwrap()));
        let table = &mut *relay.table.lock();
        match Kind::of(&datagram) {
            Some(Kind::Rtp) => table.relay(&mut datagram, &place, now, &mut out),
            _ => table.hear(&mut datagram, &place, now, &mut out),
        };
        out.packets.into_iter().map(|(to, _)| to).collect()
    }

    #[test]
    fn a_dust_of_packets_does_not_become_a_storm() {
        let relay = relay();
        let (mut a, _b) = pair(&relay);
        let (ssrc, start) = (a.session.ssrcs.video(0), Instant::now());
        let mut passed = 0;
        for i in 0..100_000 {
            let packet = a.packet(ssrc, H264, if i == 0 { b"\x67x" } else { b"\x41" });
            passed += give(&relay, &a, packet, start + Duration::from_secs(5) * i / 100_000).len();
        }
        // Each one costs the server as much as a full one, and the sound waits behind it.
        assert!(passed < 25_000, "{passed} in five seconds");
        relay.stop();
    }

    #[test]
    fn a_picture_without_end_is_not_the_beginning_of_anything() {
        let relay = relay();
        let (mut a, b) = pair(&relay);
        let (ssrc, now) = (a.session.ssrcs.video(0), Instant::now());
        relay.set_wants(b.session.ssrcs, Wants { any: Some(0), ..Default::default() });
        let first = a.packet(ssrc, H264, b"\x67x");
        give(&relay, &a, first, now);
        // Always the same picture, whose numbers go as far as one likes at once.
        for _ in 0..10 {
            a.sequence += 500;
            let next = a.packet(ssrc, H264, b"\x41x");
            give(&relay, &a, next, now);
        }
        relay.set_wants(b.session.ssrcs, Wants::default());
        let next = a.packet(ssrc, H264, b"\x41x");
        assert!(give(&relay, &a, next, now).is_empty(), "goes on from what nobody has any more");
        // The next one is another one.
        let header = Header { marker: false, payload_type: H264, sequence: a.sequence + 1, timestamp: 3000, ssrc };
        let mut whole = Vec::new();
        let packet = Packet { header, payload: b"\x67x", ..Default::default() };
        a.sealer.append(&mut whole, |out| packet.write(out)).unwrap();
        assert!(give(&relay, &a, whole, now).contains(&b.socket.local_addr().unwrap()));
        relay.stop();
    }

    #[test]
    fn whoever_boasts_of_their_line_is_not_sent_everything_again_and_again() {
        let relay = relay();
        let (mut a, mut b) = pair(&relay);
        let (own, media, to) = (b.session.ssrcs.sound(), a.session.ssrcs.video(0), b.socket.local_addr().unwrap());
        let start = Instant::now();
        let (mut told, mut sent, mut count, mut again) = (0u16, 0u16, 0u8, 0);
        for i in 0..1500u16 {
            let now = start + Duration::from_millis(10) * u32::from(i);
            let mut came = 0;
            let packet = a.packet(media, H264, &[&[if i == 0 { 0x67 } else { 0x41 }][..], &[7; 1000]].concat());
            came += give(&relay, &a, packet, now).iter().filter(|other| **other == to).count();
            let report = |b: &mut Caller, message: &Rtcp| {
                let mut out = Vec::new();
                b.sealer.append(&mut out, |out| message.write(out)).unwrap();
                give(&relay, b, out, now).iter().filter(|other| **other == to).count()
            };
            // Everything came, all of it at the same instant.
            if i % 10 == 9 {
                let packets = vec![Some(0); usize::from(sent.wrapping_sub(told))];
                let feedback = rtcp::Feedback { sender: own, media, count, first: told, reference: 0, packets };
                (told, count) = (sent, count.wrapping_add(1));
                came += report(&mut b, &Rtcp::Feedback(feedback));
            }
            if i >= 1400 {
                let lost = (i.saturating_sub(200)..i).collect();
                came += report(&mut b, &Rtcp::Nack { sender: own, media, lost });
                let mut out = Outbox::default();
                relay.table.lock().videos(now, &mut out, |videos, cx| videos.tick(cx));
                came += out.packets.iter().filter(|(other, _)| *other == to).count();
                again += came;
            }
            sent = sent.wrapping_add(came as u16);
        }
        // A video of 0.8 Mb/s, whose 100 packets of this second are among them.
        assert!(again < 500, "{again} packets in a second");
        relay.stop();
    }

    #[test]
    fn what_is_asked_again_does_not_pile_up_when_nothing_leaves() {
        // The videos of the others took everything.
        let relay = Relay::bind("127.0.0.1:0".parse().unwrap(), 0, 4_000_000).unwrap();
        let (mut a, mut b) = pair(&relay);
        let (own, media, start) = (b.session.ssrcs.sound(), a.session.ssrcs.video(0), Instant::now());
        let mut now = start;
        for i in 0..200 {
            let packet = a.packet(media, H264, if i == 0 { b"\x67x" } else { b"\x41x" });
            give(&relay, &a, packet, now);
        }
        for i in 0..4000 {
            now += Duration::from_millis(10);
            let lost = Rtcp::Nack { sender: own, media, lost: (0..200).collect() };
            for message in [Rtcp::Pli { sender: own, media }, lost].iter().skip(usize::from(i > 0)) {
                let mut out = Vec::new();
                b.sealer.append(&mut out, |out| message.write(out)).unwrap();
                give(&relay, &b, out, now);
            }
        }
        let waiting = relay.table.lock().videos.waiting(own);
        assert!(waiting <= 2048, "{waiting}");
        relay.stop();
    }

    /// Genuine seals around anything, from someone who holds a key.
    #[test]
    fn whoever_is_in_the_call_cannot_break_it_either() {
        let relay = relay();
        let (mut a, mut b) = (join(&relay, 1, "127.0.0.1"), join(&relay, 2, "127.0.0.1"));
        for one in [&a, &b] {
            one.discover();
            assert!(one.enter(&relay, None, None));
        }
        let mut state = 5u32;
        let mut random = move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state >> 8
        };
        for _ in 0..20_000 {
            let mut inside: Vec<u8> = (0..12 + random() % 60).map(|_| random() as u8).collect();
            inside[0] = 0x80 | inside[0] & 0x3F;
            inside[8..12].copy_from_slice(&(a.session.ssrcs.sound() + random() % 6).to_be_bytes());
            if random() % 3 == 0 {
                // A video, or a report about one.
                inside[1] = [H264, H264 | 0x80, H264_REPAIR, 200, 201, 205, 206][random() as usize % 7];
                if inside[1] >= 200 {
                    // Those say who they are elsewhere.
                    inside[0] = 0x80 | [1, 15][random() as usize % 2];
                    let words = inside.len() as u16 / 4 - 1;
                    inside[2..4].copy_from_slice(&words.to_be_bytes());
                    inside.truncate(inside.len() / 4 * 4);
                    inside[4..8].copy_from_slice(&a.session.ssrcs.sound().to_be_bytes());
                }
            }
            let mut out = Vec::new();
            if a.sealer.append(&mut out, |out| out.extend(&inside)).is_ok() {
                a.socket.send(&out).unwrap();
            }
        }
        while b.hear().is_some() {}
        a.say(b"still here");
        assert_eq!(b.hear().as_deref(), Some(&b"still here"[..]));
        // Reports that hold together, about anything, from someone who watches.
        let (own, theirs, start) = (b.session.ssrcs.sound(), a.session.ssrcs, Instant::now());
        for i in 0..20_000u32 {
            let now = start + Duration::from_millis(5) * i;
            let media = theirs.sound().wrapping_add(random() % 6);
            let role = theirs.role(media);
            if matches!(role, Some(Role::Video(_) | Role::Repair(_))) {
                a.sequence = a.sequence.wrapping_add([0, 0, 1, 40, 600, 40_000][random() as usize % 6]);
                let payload = [&[0, 1, 0x67, 0x41, 24, 28][random() as usize % 6..], &[5; 9]].concat();
                let kind = if matches!(role, Some(Role::Video(_))) { H264 } else { H264_REPAIR };
                let packet = a.packet(media, kind, &payload);
                give(&relay, &a, packet, now);
            }
            let message = match random() % 4 {
                0 => Rtcp::Pli { sender: own, media },
                1 => {
                    let lost = (0..random() % 40).map(|_| (random() % 300) as u16).collect();
                    Rtcp::Nack { sender: own, media, lost }
                }
                2 => Rtcp::Limit { sender: own, bitrate: random().into(), media: vec![media] },
                _ => Rtcp::Feedback(rtcp::Feedback {
                    sender: own,
                    media,
                    count: random() as u8,
                    first: random() as u16 >> (random() % 16),
                    reference: random() as i32 - (1 << 23),
                    packets: (0..random() % 90).map(|_| (random() % 3 > 0).then_some(random() as i32 >> 9)).collect(),
                }),
            };
            let mut out = Vec::new();
            b.sealer.append(&mut out, |out| message.write(out)).unwrap();
            give(&relay, &b, out, now);
            let mut out = Outbox::default();
            relay.table.lock().videos(now, &mut out, |videos, cx| videos.tick(cx));
        }
        relay.stop();
    }

    #[test]
    fn too_much_is_cut_and_the_rest_goes_on() {
        let now = Instant::now();
        let mut budget = Budget::new(1000, now);
        assert!((0..10).all(|_| budget.take(100, now)));
        assert!(!budget.take(100, now));
        // Nothing is lost by asking often.
        assert!(!budget.take(100, now + Duration::from_micros(500)));
        assert!(budget.take(100, now + Duration::from_millis(100)));
        assert!(!budget.take(100, now + Duration::from_millis(101)));
        assert!((0..10).all(|_| budget.take(100, now + Duration::from_secs(9))));
        // Sound may exhaust what video waits for.
        budget.spend(5000, now + Duration::from_secs(20));
        assert!(!budget.take(1, now + Duration::from_secs(20)));
        // What an encoder makes at the usual bitrate, with everything around, fits for ever.
        let mut budget = Budget::new(sound_rate(64_000), now);
        assert!((0..5000).all(|i| budget.take(160 + 60, now + Duration::from_millis(20) * i)));
        assert!(!(0..5000).all(|i| budget.take(700, now + Duration::from_millis(20) * i)));
    }
}
