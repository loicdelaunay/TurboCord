//! The way of the packets: a UDP socket, or the tunnel of our own server where UDP is blocked.
//! Whether something comes back, when to go from one to the other, and what is lost.
//!
//! UDP is always preferred: a tunnel delivers in order, so that one lost packet delays all those
//! behind it. It is only opened after a few seconds without an answer, and UDP is asked again from
//! time to time, for a computer that went from an office to a home.

use super::{
    Route,
    tunnel::{Tunnel, TunnelEvent, Way},
};
use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use tokio::{net::UdpSocket, time::Instant};
use turbocord_rtp::{AUDIO_CLOCK, Unwrapper, discovery, ping};

/// Keeps the path open through routers, which forget it after half a minute or more.
const PING_EVERY: Duration = Duration::from_secs(5);
/// Where there is another way to take, for the silence to be short.
const PING_OFTEN: Duration = Duration::from_secs(2);
/// When an answer is missing.
const PING_AGAIN: Duration = Duration::from_secs(1);
/// Answers missing in a row before trying another way: the network may have changed.
const LOST_AFTER: u32 = 3;
const REBIND_EVERY: Duration = Duration::from_secs(5);
/// Between two tunnels that did not hold.
const TUNNEL_EVERY: Duration = Duration::from_secs(3);
/// From the tunnel, between two attempts to come back to UDP: twice as long each time.
const FIRST_RETURN: Duration = Duration::from_secs(30);
const LAST_RETURN: Duration = Duration::from_secs(300);
/// Answers in a row that show that UDP passes, and how long to wait for each. One could be luck.
const PROOFS: u32 = 5;
const PROOF_WITHIN: Duration = Duration::from_secs(1);
/// Larger datagrams do not travel.
pub(super) const MAX_DATAGRAM: usize = 2048;

pub(super) struct Path {
    server: SocketAddr,
    /// None while packets may not leave by UDP, or when it is not worth listening to.
    socket: Option<UdpSocket>,
    /// Packets may leave by UDP.
    udp: bool,
    way: Option<Way>,
    tunnel: Option<Tunnel>,
    tunnel_is_open: bool,
    next_tunnel: Instant,
    /// Where ours leave.
    route: Route,
    taken: Instant,
    /// Something came back by this route since it was taken.
    settled: bool,
    /// Too many answers are missing, until something comes back.
    lost: bool,
    returning: Returning,
    pub ssrc: u32,
    bound: Instant,
    next_ping: Instant,
    /// The last one sent, until it is answered.
    ping: Option<(u32, Instant)>,
    pings: u32,
    /// Pings without an answer, in a row. Only counts once the server showed that it answers.
    missed: u32,
    answers: bool,
    heard: Instant,
}

/// The attempts to come back to UDP.
struct Returning {
    next: Instant,
    gap: Duration,
    /// Answers of the attempt going on.
    proofs: Option<u32>,
}

/// What came.
pub(super) enum Arrival {
    Datagram(usize, Route),
    /// The tunnel is open, or closed: something may have to be said through it.
    Tunnel,
}

/// Where a server asks us to send, if that makes sense.
pub(super) fn server(ip: &str, port: u16, official: bool) -> Option<SocketAddr> {
    let ip = ip.parse::<IpAddr>().ok()?.to_canonical();
    let bad = match ip {
        IpAddr::V4(ip) => {
            ip.is_broadcast() || (official && (ip.is_private() || ip.is_loopback() || ip.is_link_local()))
        }
        IpAddr::V6(ip) => official && (ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()),
    };
    (!bad && !ip.is_unspecified() && !ip.is_multicast() && port != 0).then(|| SocketAddr::new(ip, port))
}

async fn socket(server: SocketAddr) -> io::Result<UdpSocket> {
    let any: IpAddr = if server.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let socket = UdpSocket::bind((any, 0)).await?;
    // Nothing is received from anybody else.
    socket.connect(server).await?;
    Ok(socket)
}

async fn receive(socket: Option<&UdpSocket>, buffer: &mut [u8]) -> usize {
    let Some(socket) = socket else { return std::future::pending().await };
    loop {
        match socket.recv(buffer).await {
            Ok(length) => return length,
            // Often the answer of a server that is not there. Waits, for an error that
            // comes back at once not to keep a processor busy.
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
}

async fn next(tunnel: Option<&mut Tunnel>) -> TunnelEvent {
    match tunnel {
        Some(tunnel) => tunnel.next().await,
        None => std::future::pending().await,
    }
}

impl Path {
    /// `way` is for our own server only. Without `udp`, there is no other one.
    pub async fn open(server: SocketAddr, ssrc: u32, udp: bool, way: Option<Way>) -> io::Result<Self> {
        let now = Instant::now();
        let socket = if udp { socket(server).await } else { Err(io::ErrorKind::Unsupported.into()) };
        // No address of that family, for example: a tunnel may still do.
        let socket = if way.is_some() { socket.ok() } else { Some(socket?) };
        Ok(Self {
            server,
            udp,
            tunnel: None,
            tunnel_is_open: false,
            next_tunnel: now,
            route: if socket.is_some() { Route::Udp } else { Route::Tunnel },
            socket,
            taken: now,
            settled: false,
            lost: false,
            // Ours always does: a way that is cut before the first answer must be seen too.
            answers: way.is_some(),
            way,
            returning: Returning { next: now + FIRST_RETURN, gap: FIRST_RETURN, proofs: None },
            ssrc,
            bound: now,
            next_ping: now,
            ping: None,
            pings: 0,
            missed: 0,
            heard: now,
        })
    }

    pub fn route(&self) -> Route {
        self.route
    }

    /// Whether the server offers a tunnel.
    pub fn has_tunnel(&self) -> bool {
        self.way.is_some()
    }

    pub fn has_udp(&self) -> bool {
        self.socket.is_some()
    }

    /// Whether the last [`Arrival::Tunnel`] was good news.
    pub fn tunnel_is_open(&self) -> bool {
        self.tunnel_is_open
    }

    pub async fn receive(&mut self, buffer: &mut [u8]) -> Arrival {
        let event = tokio::select! {
            length = receive(self.socket.as_ref(), buffer) => return Arrival::Datagram(length, Route::Udp),
            event = next(self.tunnel.as_mut()) => event,
        };
        self.tunnel_event(event, buffer)
    }

    /// Without waiting, for what came at the same time.
    pub fn receive_now(&mut self, buffer: &mut [u8]) -> Option<Arrival> {
        if let Some(length) = self.socket.as_ref().and_then(|socket| socket.try_recv(buffer).ok()) {
            return Some(Arrival::Datagram(length, Route::Udp));
        }
        let event = self.tunnel.as_mut()?.next_now()?;
        Some(self.tunnel_event(event, buffer))
    }

    fn tunnel_event(&mut self, event: TunnelEvent, buffer: &mut [u8]) -> Arrival {
        match event {
            TunnelEvent::Datagram(datagram) => {
                let length = datagram.len().min(buffer.len());
                buffer[..length].copy_from_slice(&datagram[..length]);
                return Arrival::Datagram(length, Route::Tunnel);
            }
            TunnelEvent::Open => {
                self.tunnel_is_open = true;
                self.next_ping = Instant::now();
                if self.route == Route::Tunnel {
                    // What went unanswered was asked to the former one.
                    (self.missed, self.ping, self.settled) = (0, None, false);
                }
            }
            TunnelEvent::Closed => self.close_tunnel(),
        }
        Arrival::Tunnel
    }

    /// What is refused by the network is lost, like what it loses.
    pub async fn send(&self, datagram: &[u8]) -> bool {
        self.send_by(self.route, datagram).await
    }

    async fn send_by(&self, route: Route, datagram: &[u8]) -> bool {
        match (route, &self.socket, &self.tunnel) {
            (Route::Udp, Some(socket), _) => socket.send(datagram).await.is_ok(),
            (Route::Tunnel, _, Some(tunnel)) if self.tunnel_is_open => {
                tunnel.send(datagram);
                true
            }
            _ => false,
        }
    }

    /// `prove` asks the answer to hold a proof.
    pub async fn discover(&self, by: Route, prove: bool) {
        self.send_by(by, &discovery::request(self.ssrc, prove)).await;
    }

    /// Opens another way, unless there is none or it is already being opened.
    pub fn open_tunnel(&mut self, now: Instant) {
        let Some(way) = self.way.as_ref().filter(|_| self.tunnel.is_none() && self.next_tunnel <= now) else { return };
        tracing::debug!("no voice packet comes back: opening a tunnel");
        self.next_tunnel = now + TUNNEL_EVERY;
        self.tunnel = Some(Tunnel::open(way.clone()));
    }

    fn close_tunnel(&mut self) {
        self.tunnel = None;
        self.tunnel_is_open = false;
        if self.route == Route::Tunnel {
            // Known to be lost: no need to wait for answers.
            self.missed = self.missed.max(LOST_AFTER - 1);
            self.ping = Some((self.pings, self.heard));
            self.next_ping = Instant::now();
        }
    }

    /// Ours leave by that route from now on.
    pub fn take(&mut self, route: Route, now: Instant) {
        if route == Route::Tunnel {
            // UDP that did not hold for long is not worth trying again soon.
            if now - self.taken > LAST_RETURN {
                self.returning.gap = FIRST_RETURN;
            }
            self.returning.next = now + self.returning.gap;
            self.returning.proofs = None;
            self.socket = None;
        }
        if route != self.route {
            tracing::debug!(?route, "voice packets take another way");
        }
        (self.route, self.taken) = (route, now);
        self.settled = false;
        self.missed = 0;
        self.ping = None;
        self.next_ping = now;
    }

    /// Our address is chosen, and the search over: only one way remains.
    pub fn choose(&mut self, route: Route, now: Instant) {
        self.take(route, now);
        if route == Route::Udp {
            self.close_tunnel();
        }
    }

    pub fn deadline(&self) -> Instant {
        if self.route == Route::Tunnel && self.udp { self.next_ping.min(self.returning.next) } else { self.next_ping }
    }

    /// Asks for an answer now, because of a doubt.
    pub fn doubt(&mut self) {
        let now = Instant::now();
        self.next_ping = now;
        self.returning = Returning { next: now, gap: FIRST_RETURN, proofs: None };
    }

    /// Whether the server may not know where we are: a ping alone, which nothing seals, does not
    /// tell it.
    pub fn is_lost(&self) -> bool {
        !self.settled || self.missed > 0 || self.ping.is_some()
    }

    /// Does what is due. `report` is a sealed packet that says nothing, for the server to learn
    /// where we are now.
    pub async fn tick(&mut self, now: Instant, report: Option<&[u8]>) {
        if self.next_ping <= now {
            self.ping(now, report).await;
        }
        if self.route == Route::Tunnel && self.udp && self.returning.next <= now {
            self.try_udp(now).await;
        }
    }

    /// Sends a ping, by another way when the last ones were lost.
    async fn ping(&mut self, now: Instant, report: Option<&[u8]>) {
        if self.ping.is_some() {
            self.missed = self.missed.saturating_add(1);
        }
        if self.answers && self.missed >= LOST_AFTER {
            self.lost = true;
            match self.route {
                Route::Udp if self.tunnel_is_open => self.take(Route::Tunnel, now),
                Route::Udp if now - self.bound >= REBIND_EVERY => self.rebind(now).await,
                Route::Udp => {}
                Route::Tunnel => {
                    // It holds nothing any more, even when nobody closed it.
                    if std::mem::take(&mut self.tunnel_is_open) {
                        self.tunnel = None;
                    }
                    if self.udp {
                        self.route = Route::Udp;
                        self.rebind(now).await;
                    }
                }
            }
            if self.route == Route::Udp || !self.udp {
                self.open_tunnel(now);
            }
        }
        if let Some(report) = report {
            self.send(report).await;
        }
        self.pings = self.pings.wrapping_add(1);
        self.ping = Some((self.pings, now));
        self.send(&ping::request(self.pings)).await;
        self.next_ping = now + if self.answers || self.pings < 4 { PING_AGAIN } else { PING_EVERY };
    }

    async fn rebind(&mut self, now: Instant) {
        self.bound = now;
        if let Ok(socket) = socket(self.server).await {
            tracing::debug!("voice packets lost: trying from another port");
            self.socket = Some(socket);
            // How a server that knows nothing of our seal would learn the new address.
            self.discover(Route::Udp, false).await;
        }
    }

    /// Asks over UDP whether it passes now, while the sound goes on through the tunnel.
    async fn try_udp(&mut self, now: Instant) {
        if self.returning.proofs.take().is_some() {
            self.socket = None;
            self.returning.gap = (self.returning.gap * 2).min(LAST_RETURN);
            self.returning.next = now + self.returning.gap;
            return;
        }
        self.returning.next = now + PROOF_WITHIN;
        self.returning.proofs = Some(0);
        self.socket = socket(self.server).await.ok();
        self.discover(Route::Udp, false).await;
    }

    /// An answer to a discovery, once in the call: UDP passes again if there are enough of them.
    pub async fn found(&mut self, by: Route, now: Instant) {
        let Some(proofs) = self.returning.proofs.filter(|_| by == Route::Udp && self.route == Route::Tunnel) else {
            return;
        };
        if proofs + 1 < PROOFS {
            self.returning.proofs = Some(proofs + 1);
            self.returning.next = now + PROOF_WITHIN;
            self.discover(Route::Udp, false).await;
        } else {
            // The tunnel is kept until something comes back.
            self.returning.gap = (self.returning.gap * 2).min(LAST_RETURN);
            self.bound = now;
            self.take(Route::Udp, now);
        }
    }

    /// Gives the time it took, if it answers the last ping.
    pub fn answered(&mut self, datagram: &[u8], by: Route, now: Instant) -> Option<Duration> {
        let number = ping::read_answer(datagram)?;
        if by != self.route || self.pings.wrapping_sub(number) > 10 {
            return None;
        }
        self.answers = true;
        self.heard(by, now);
        self.settled = true;
        if by == Route::Udp && self.tunnel.is_some() {
            self.close_tunnel();
        }
        self.next_ping = now + if self.way.is_some() { PING_OFTEN } else { PING_EVERY };
        let (last, sent) = self.ping.take()?;
        (last == number).then(|| now - sent)
    }

    /// Whether this server answers pings.
    pub fn answers(&self) -> bool {
        self.answers
    }

    /// Something genuine came.
    pub fn heard(&mut self, by: Route, now: Instant) {
        if by == self.route {
            self.heard = now;
            self.missed = 0;
            self.lost = false;
        }
    }

    /// Since when nothing comes back, if something should.
    pub fn silent_since(&self) -> Option<Instant> {
        self.lost.then_some(self.heard)
    }
}

/// How the packets of one SSRC arrive.
#[derive(Default)]
pub(super) struct Track {
    unwrapper: Unwrapper,
    span: Option<Span>,
    /// Lost before the last long hole.
    lost: u64,
    /// Arrival minus timestamp, in units of the clock of sound.
    transit: Option<u32>,
}

struct Span {
    first: u64,
    highest: u64,
    /// The packets before `highest`, the nearest in the lowest bit, itself included.
    seen: u128,
    received: u64,
}

impl Span {
    fn lost(&self) -> u64 {
        (self.highest - self.first + 1).saturating_sub(self.received)
    }
}

/// A hole of more than this is not loss: the sender started again.
const MAX_HOLE: u64 = 500;

impl Track {
    /// `false` for a packet that came twice, or too late to serve.
    pub fn receive(&mut self, sequence: u16) -> bool {
        let number = self.unwrapper.unwrap(sequence);
        let span = match &mut self.span {
            Some(span) if number.abs_diff(span.highest) <= MAX_HOLE => span,
            span => {
                self.lost += span.as_ref().map_or(0, Span::lost);
                self.transit = None;
                *span = Some(Span { first: number, highest: number, seen: 1, received: 1 });
                return true;
            }
        };
        if let Some(ahead) = number.checked_sub(span.highest).filter(|n| *n > 0) {
            span.seen = u32::try_from(ahead).ok().and_then(|n| span.seen.checked_shl(n)).unwrap_or(0) | 1;
            span.highest = number;
        } else {
            let Some(bit) = u32::try_from(span.highest - number).ok().and_then(|n| 1u128.checked_shl(n)) else {
                return false;
            };
            if span.seen & bit != 0 {
                return false;
            }
            span.seen |= bit;
            span.first = span.first.min(number);
        }
        span.received += 1;
        true
    }

    pub fn lost(&self) -> u64 {
        self.lost + self.span.as_ref().map_or(0, Span::lost)
    }

    /// The packets to come do not follow those before, on purpose.
    pub fn pause(&mut self) {
        self.lost += self.span.take().as_ref().map_or(0, Span::lost);
        self.transit = None;
    }

    /// How much later or earlier than the packet before, in units of the clock of sound.
    pub fn shift(&mut self, timestamp: u32, arrival: Duration) -> Option<u32> {
        let arrival = arrival.as_micros() * u128::from(AUDIO_CLOCK) / 1_000_000;
        let transit = (arrival as u32).wrapping_sub(timestamp);
        let before = self.transit.replace(transit)?;
        // More than a second is another beginning, or a lie.
        Some((transit.wrapping_sub(before) as i32).unsigned_abs()).filter(|shift| *shift < AUDIO_CLOCK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(numbers: &[u16]) -> (Vec<bool>, u64) {
        let mut track = Track::default();
        (numbers.iter().map(|n| track.receive(*n)).collect(), track.lost())
    }

    #[test]
    fn losses_are_counted_once_and_repeats_refused() {
        assert_eq!(track(&[5, 6, 7]), (vec![true; 3], 0));
        assert_eq!(track(&[5, 8]), (vec![true; 2], 2));
        // Late, then twice.
        assert_eq!(track(&[5, 8, 6, 6, 8, 7]), (vec![true, true, true, false, false, true], 0));
        // Before the first one, and around the end of the count.
        assert_eq!(track(&[1, 65535, 0, 65535, 3]), (vec![true, true, true, false, true], 1));
        // Too late to be known as new.
        assert_eq!(track(&[0, 200, 1, 199]), (vec![true, true, false, true], 198));
    }

    #[test]
    fn a_sender_that_starts_again_lost_nothing() {
        assert_eq!(track(&[5, 6, 40_000, 40_001]), (vec![true; 4], 0));
        assert_eq!(track(&[40_000, 5, 6]), (vec![true; 3], 0));
        let hostile: Vec<u16> = (0..u16::MAX).map(|i| i.wrapping_mul(30_011)).collect();
        assert!(track(&hostile).1 < 1000);
    }

    #[test]
    fn the_shift_of_a_regular_sender_is_nothing() {
        let mut track = Track::default();
        let at = |ms| Duration::from_millis(ms);
        assert_eq!(track.shift(u32::MAX - 100, at(1000)), None);
        assert_eq!(track.shift((u32::MAX - 100).wrapping_add(960), at(1020)), Some(0));
        assert_eq!(track.shift((u32::MAX - 100).wrapping_add(1920), at(1045)), Some(240));
        assert_eq!(track.shift(5_000_000, at(1065)), None);
    }

    #[test]
    fn servers_do_not_choose_any_address() {
        assert_eq!(server("203.0.113.9", 443, true), Some("203.0.113.9:443".parse().unwrap()));
        assert_eq!(server("::ffff:203.0.113.9", 443, false), Some("203.0.113.9:443".parse().unwrap()));
        assert_eq!(server("2001:db8::1", 443, true), Some("[2001:db8::1]:443".parse().unwrap()));
        assert!(server("127.0.0.1", 443, false).is_some() && server("192.168.1.4", 443, false).is_some());
        for (ip, port, official) in [
            ("", 443, false),
            ("chat.example.org", 443, false),
            ("0.0.0.0", 443, false),
            ("::", 443, false),
            ("255.255.255.255", 443, false),
            ("224.0.0.1", 443, false),
            ("203.0.113.9", 0, false),
            ("127.0.0.1", 443, true),
            ("192.168.1.4", 443, true),
            ("::1", 443, true),
            ("fe80::1", 443, true),
        ] {
            assert_eq!(server(ip, port, official), None, "{ip}:{port}");
        }
    }
}
