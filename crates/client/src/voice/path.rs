//! The UDP side of a connection: a socket, whether something comes back, and what is lost.

use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use tokio::{net::UdpSocket, time::Instant};
use turbocord_rtp::{AUDIO_CLOCK, Unwrapper, discovery, ping};

/// Keeps the path open through routers, which forget it after half a minute or more.
const PING_EVERY: Duration = Duration::from_secs(5);
/// When an answer is missing.
const PING_AGAIN: Duration = Duration::from_secs(1);
/// Answers missing in a row before trying from another socket: the network may have changed.
const REBIND_AFTER: u32 = 3;
const REBIND_EVERY: Duration = Duration::from_secs(5);
/// Larger datagrams do not travel.
pub(super) const MAX_DATAGRAM: usize = 2048;

pub(super) struct Path {
    socket: UdpSocket,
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

impl Path {
    pub async fn open(server: SocketAddr, ssrc: u32) -> io::Result<Self> {
        let now = Instant::now();
        Ok(Self {
            socket: socket(server).await?,
            ssrc,
            bound: now,
            next_ping: now,
            ping: None,
            pings: 0,
            missed: 0,
            answers: false,
            heard: now,
        })
    }

    pub async fn receive(&self, buffer: &mut [u8]) -> usize {
        loop {
            match self.socket.recv(buffer).await {
                Ok(length) => return length,
                // Often the answer of a server that is not there. Waits, for an error that
                // comes back at once not to keep a processor busy.
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
    }

    /// Without waiting, for what came at the same time.
    pub fn receive_now(&self, buffer: &mut [u8]) -> Option<usize> {
        self.socket.try_recv(buffer).ok()
    }

    /// What is refused by the network is lost, like what it loses.
    pub async fn send(&self, datagram: &[u8]) -> bool {
        self.socket.send(datagram).await.is_ok()
    }

    pub async fn discover(&self) {
        self.send(&discovery::request(self.ssrc)).await;
    }

    pub fn deadline(&self) -> Instant {
        self.next_ping
    }

    /// Asks for an answer now, because of a doubt.
    pub fn doubt(&mut self) {
        self.next_ping = Instant::now();
    }

    /// Sends a ping, from another socket when the last ones were lost.
    pub async fn ping(&mut self, now: Instant) {
        if self.ping.is_some() {
            self.missed = self.missed.saturating_add(1);
        }
        if self.answers && self.missed >= REBIND_AFTER && now - self.bound >= REBIND_EVERY {
            self.rebind(now).await;
        }
        self.pings = self.pings.wrapping_add(1);
        self.ping = Some((self.pings, now));
        let sent = self.send(&ping::request(self.pings)).await;
        let doubtful = if self.answers { !sent || self.missed > 0 } else { self.pings < 4 };
        self.next_ping = now + if doubtful { PING_AGAIN } else { PING_EVERY };
    }

    async fn rebind(&mut self, now: Instant) {
        self.bound = now;
        let Ok(server) = self.socket.peer_addr() else { return };
        if let Ok(socket) = socket(server).await {
            tracing::debug!("voice packets lost: trying from another port");
            self.socket = socket;
            // How a server that knows nothing of our seal would learn the new address.
            self.discover().await;
        }
    }

    /// Gives the time it took, if it answers the last ping.
    pub fn answered(&mut self, datagram: &[u8], now: Instant) -> Option<Duration> {
        let number = ping::read_answer(datagram)?;
        if self.pings.wrapping_sub(number) > 10 {
            return None;
        }
        self.answers = true;
        self.heard(now);
        self.next_ping = now + PING_EVERY;
        let (last, sent) = self.ping.take()?;
        (last == number).then(|| now - sent)
    }

    /// Whether this server answers pings.
    pub fn answers(&self) -> bool {
        self.answers
    }

    /// Something genuine came.
    pub fn heard(&mut self, now: Instant) {
        self.heard = now;
        self.missed = 0;
    }

    /// Since when nothing comes back, if something should.
    pub fn silent_since(&self) -> Option<Instant> {
        (self.answers && self.missed >= REBIND_AFTER).then_some(self.heard)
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
