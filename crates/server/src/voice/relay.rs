//! The packets of the calls: one UDP port for everybody, one thread that waits for the next
//! datagram and gives it to the others. It opens and seals the envelope that each connection
//! has, never the sound inside, which only the members of the call can decrypt.
//!
//! The other side of this module, the WebSockets, changes the table under its lock. The thread
//! never waits for anything else, and does nothing while nobody talks.

use super::{session::Session, tunnel::Tunnel};
use crate::{id::random, limit::address_key, net::listen_on};
use anyhow::{Context, Result};
use aws_lc_rs::hmac;
use parking_lot::Mutex;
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
    Extensions, Header, Kind, MAX_LAYERS, OPUS, OVERHEAD, Opened, Opener, Packet, RENEW_BELOW, Role, Sealer,
    SessionKey, Side, Ssrcs,
    discovery::{self, Proof},
    ping,
};

/// Longer than what goes through any usual network in one piece.
pub const MAX_DATAGRAM: usize = 2048;
/// For the pictures of a video, which come as hundreds of packets at once. The system may give less.
pub const SOCKET_BUFFER: usize = 1 << 20;
/// Of the packets of sound, besides the sound: 100 per second at most, with everything around.
const SOUND_OVERHEAD: u64 = 100 * 80;
/// 1080p at 30 pictures per second, and the packets sent again.
const VIDEO_BITRATE: u64 = 6_000_000;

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
struct Budget {
    rate: u64,
    burst: u64,
    left: u64,
    at: Instant,
}

impl Budget {
    /// One second in advance: a thread that was kept waiting reads as much at once.
    fn new(rate: u64, now: Instant) -> Self {
        Self { rate, burst: rate, left: rate, at: now }
    }

    fn set(&mut self, rate: u64) {
        (self.rate, self.burst, self.left) = (rate, rate, self.left.min(rate));
    }

    fn refill(&mut self, now: Instant) {
        let won = now.saturating_duration_since(self.at).as_micros() as u64 * self.rate / 1_000_000;
        if won > 0 {
            (self.left, self.at) = ((self.left + won).min(self.burst), now);
        }
    }

    fn take(&mut self, bytes: usize, now: Instant) -> bool {
        self.refill(now);
        let left = self.left.checked_sub(bytes as u64);
        self.left = left.unwrap_or(self.left);
        left.is_some()
    }

    /// Counts what has to go anyway.
    fn spend(&mut self, bytes: usize, now: Instant) {
        self.refill(now);
        self.left = self.left.saturating_sub(bytes as u64);
    }
}

/// Where packets come from, and go to.
#[derive(Clone)]
enum Place {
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

struct Peer {
    session: Arc<Session>,
    room: Snowflake,
    /// Where its WebSocket comes from: nothing is sent to another network without a proof.
    network: IpAddr,
    /// Where its last discovery came from.
    asked: Option<SocketAddr>,
    /// Where it receives.
    place: Option<Place>,
    /// Opened with the token of this call. At most one.
    tunnel: Option<Arc<Tunnel>>,
    /// Once the way to seal was chosen.
    ways: Option<(Opener, Sealer)>,
    rules: Rules,
    /// Has the keys of the others: until then there is nothing to send them.
    equipped: bool,
    /// Said, when connecting, to have a use for video. Otherwise anybody could fill their line with it.
    watches: bool,
    wants: Wants,
    sound: Budget,
    video: Budget,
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
}

impl Relay {
    /// `total` is in bits per second.
    pub fn bind(address: SocketAddr, total: u64) -> Result<Arc<Self>> {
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
            }),
            proofs: hmac::Key::new(hmac::HMAC_SHA256, &random::<32>()),
            stopping: AtomicBool::new(false),
        });
        let thread = std::thread::Builder::new().name("voice".into()).stack_size(256 << 10);
        thread.spawn({
            let relay = relay.clone();
            move || relay.run()
        })?;
        Ok(relay)
    }

    /// Whether clients can come over IPv6.
    pub fn is_ipv6(&self) -> bool {
        self.socket.local_addr().is_ok_and(|a| a.is_ipv6())
    }

    /// Ends the thread, and the tunnels.
    pub fn stop(&self) {
        self.stopping.store(true, Relaxed);
        for peer in self.table.lock().peers.values() {
            peer.tunnel.iter().for_each(|tunnel| tunnel.close());
        }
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
            sound: Budget::new(sound_rate(rules.bitrate), now),
            video: Budget::new(VIDEO_BITRATE / 8, now),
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

    pub fn remove(&self, ssrcs: Ssrcs) {
        let mut table = self.table.lock();
        let id = ssrcs.sound();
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
        if let Some(peer) = self.table.lock().peers.get_mut(&ssrcs.sound()) {
            if peer.rules.bitrate != rules.bitrate {
                peer.sound.set(sound_rate(rules.bitrate));
            }
            peer.rules = rules;
        }
    }

    pub fn rules(&self, ssrcs: Ssrcs) -> Rules {
        self.table.lock().peers.get(&ssrcs.sound()).map(|p| p.rules).unwrap_or_default()
    }

    pub fn set_equipped(&self, ssrcs: Ssrcs) {
        if let Some(peer) = self.table.lock().peers.get_mut(&ssrcs.sound()) {
            peer.equipped = true;
        }
    }

    pub fn set_wants(&self, ssrcs: Ssrcs, wants: Wants) {
        if let Some(peer) = self.table.lock().peers.get_mut(&ssrcs.sound()) {
            peer.wants = wants;
        }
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
            }
            // What they say of the network matters once there is video. Until then it only shows
            // where they are.
            Some(Kind::Rtcp) => {
                let Some(ssrc) = datagram.get(4..8).and_then(|b| b.first_chunk()).map(|b| u32::from_be_bytes(*b))
                else {
                    return;
                };
                _ = self.table.lock().enter(ssrc, datagram, from);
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
    /// Whether they may be found there because a good packet comes from it. A tunnel is theirs.
    fn may_be_at(&self, place: &Place) -> bool {
        match place {
            Place::Udp(address) => admits(self.network, address),
            Place::Tunnel(tunnel) => self.tunnel.as_ref().is_some_and(|own| Arc::ptr_eq(own, tunnel)),
        }
    }
}

impl Table {
    /// Sends what is for `id` there from now on.
    fn place(&mut self, id: u32, place: Place) {
        let Some(peer) = self.peers.get_mut(&id) else { return };
        let former = peer.place.replace(place.clone());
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

    fn relay(&mut self, datagram: &mut [u8], from: &Place, now: Instant, out: &mut Outbox) -> Option<()> {
        let ssrc = Header::read(datagram)?.ssrc;
        let (id, opened) = self.enter(ssrc, datagram, from)?;
        let packet = Packet::read(opened.packet)?;
        let peer = self.peers.get_mut(&id)?;
        let size = opened.packet.len() + OVERHEAD;
        let is_sound = match peer.session.ssrcs.role(ssrc)? {
            Role::Sound => {
                let fits = packet.header.payload_type == OPUS && !packet.payload.is_empty();
                (peer.rules.talks && fits && peer.sound.take(size, now)).then_some(true)?
            }
            Role::Video(layer) | Role::Repair(layer) => {
                let fits = packet.header.payload_type != OPUS && layer < MAX_LAYERS;
                (peer.rules.shows && fits && peer.video.take(size, now)).then_some(false)?
            }
        };
        // Written again from what is understood: nothing else gets through.
        let flags = |f: u8| if peer.rules.priority { f } else { f & !(SpeakingFlags::PRIORITY.bits() as u8) };
        let extensions = Extensions {
            speaking: packet.extensions.speaking.map(flags),
            // These two measure the way to us.
            send_time: None,
            transport_sequence: None,
            ..packet.extensions
        };
        let room = self.rooms.get(&peer.room)?;
        out.packet.clear();
        Packet { extensions, ..packet }.write(&mut out.packet);
        let size = out.packet.len() + OVERHEAD;
        if !is_sound && !self.total.take(size * (room.len() - 1), now) {
            return None;
        }
        for other in room.iter().filter(|other| **other != id) {
            let Some(peer) = self.peers.get_mut(other) else { continue };
            let (Some(place), Some((_, sealer))) = (&peer.place, &mut peer.ways) else { continue };
            let useful = if is_sound { peer.rules.hears } else { peer.watches };
            if !peer.equipped || !useful || peer.wants.quality(ssrc) == 0 {
                continue;
            }
            let start = out.bytes.len();
            let Outbox { bytes, packet, .. } = out;
            if sealer.append(bytes, |bytes| bytes.extend(&*packet)).is_err() {
                continue;
            }
            out.address(place, start);
            if sealer.left() < RENEW_BELOW {
                peer.session.end(close::SESSION_INVALID);
            }
        }
        if is_sound {
            self.total.spend(out.bytes.len(), now);
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_rtp::{H264, Mode, SILENCE, rtcp::Rtcp};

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
        Relay::bind("127.0.0.1:0".parse().unwrap(), 80_000_000).unwrap()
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
            self.sequence += 1;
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

        fn hear(&mut self) -> Option<Vec<u8>> {
            let mut buffer = [0; 2048];
            let length = self.socket.recv(&mut buffer).ok()?;
            let opened = self.opener.open(&mut buffer[..length]).unwrap();
            Some(Packet::read(opened.packet).unwrap().payload.to_vec())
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
        for (ssrc, kind, payload, passes) in [
            (own.sound(), OPUS, &SILENCE[..], true),
            (own.sound(), H264, b"x", false),
            (own.sound(), OPUS, b"", false),
            (own.video(0), H264, b"x", true),
            (own.repair(1), H264, b"x", true),
            (own.video(0), OPUS, b"x", false),
            (own.sound() + 5, OPUS, b"x", false),
            (others.sound(), OPUS, b"x", false),
        ] {
            let packet = a.packet(ssrc, kind, payload);
            a.socket.send(&packet).unwrap();
            assert_eq!(b.hear().is_some(), passes, "{ssrc} {kind}");
        }
        let video = |a: &mut Caller| {
            let packet = a.packet(own.video(0), H264, b"x");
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
        // Someone who did not say, when connecting, that they watch.
        relay.table.lock().peers.get_mut(&others.sound()).unwrap().watches = false;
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
            let mut out = Vec::new();
            if a.sealer.append(&mut out, |out| out.extend(&inside)).is_ok() {
                a.socket.send(&out).unwrap();
            }
        }
        while b.hear().is_some() {}
        a.say(b"still here");
        assert_eq!(b.hear().as_deref(), Some(&b"still here"[..]));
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
