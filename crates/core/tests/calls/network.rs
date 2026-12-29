//! What stands between the applications and the server: it can be cut, and it loses packets.

use parking_lot::Mutex;
use std::{
    collections::{HashMap, hash_map::Entry},
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, UdpSocket, tcp},
    sync::watch,
};

/// Forwards the web and the packets of one server. It loses, delays and disorders the packets, always
/// the same way for a same seed.
#[derive(Clone)]
pub struct Network {
    /// Of the web.
    pub port: u16,
    shared: Arc<Shared>,
}

struct Shared {
    /// Raised at each cut. Odd while it lasts.
    cuts: watch::Sender<u32>,
    faults: Mutex<Faults>,
    /// Only what goes over UDP is lost: a firewall that knows nothing but the web.
    blocked: AtomicBool,
    forwarded: AtomicU64,
    /// Where the server listens to packets, and where we do.
    server: AtomicU16,
    ours: u16,
}

#[derive(Clone, Copy, Default)]
struct Faults {
    /// Packets lost, in thousandths, and the longest delay.
    lost: u64,
    delay: u64,
    noise: u64,
    /// Bits per second towards the server, then towards the clients. 0 for no limit.
    rates: [u64; 2],
    /// When the line will have carried all it was given, both ways.
    free: [Option<Instant>; 2],
}

/// What a narrow line keeps waiting. The rest is lost.
const QUEUE: Duration = Duration::from_millis(300);

impl Faults {
    /// Xorshift: the same numbers each time.
    fn next(&mut self) -> u64 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 7;
        self.noise ^= self.noise << 17;
        self.noise
    }

    /// How long a packet waits for those before it on a narrow line. `None` when too many do.
    fn queue(&mut self, way: usize, size: usize) -> Option<Duration> {
        let now = Instant::now();
        if self.rates[way] == 0 {
            return Some(Duration::ZERO);
        }
        let begin = self.free[way].map_or(now, |free| free.max(now));
        if begin - now > QUEUE {
            return None;
        }
        // With the headers of UDP and IP.
        let end = begin + Duration::from_micros((size as u64 + 28) * 8_000_000 / self.rates[way]);
        self.free[way] = Some(end);
        Some(end - now)
    }
}

impl Network {
    /// Between a new port and that of a server.
    pub async fn start(web: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let packets = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared {
            cuts: watch::Sender::new(0),
            faults: Mutex::new(Faults { noise: 0x9E37_79B9_7F4A_7C15, ..Faults::default() }),
            blocked: AtomicBool::new(false),
            forwarded: AtomicU64::new(0),
            server: AtomicU16::new(0),
            ours: packets.local_addr().unwrap().port(),
        });
        let network = Self { port, shared };
        tokio::spawn(network.clone().web(listener, web));
        tokio::spawn(network.clone().packets(packets));
        network
    }

    /// Where the server listens to packets from now on: a restarted one takes another port, since
    /// the former one may not be free yet.
    pub fn lead_to(&self, voice: u16) {
        self.shared.server.store(voice, Relaxed);
    }

    async fn web(self, listener: TcpListener, server: u16) {
        while let Ok((client, _)) = listener.accept().await {
            let (mut cuts, shared) = (self.shared.cuts.subscribe(), self.shared.clone());
            tokio::spawn(async move {
                if *cuts.borrow_and_update() % 2 == 1 {
                    return;
                }
                let Ok(server) = TcpStream::connect(("127.0.0.1", server)).await else { return };
                // Sound may go this way: nothing is to wait for more here.
                let _ = (client.set_nodelay(true), server.set_nodelay(true));
                let ((from_client, to_client), (from_server, to_server)) = (client.into_split(), server.into_split());
                tokio::select! {
                    _ = async { tokio::join!(copy(from_client, to_server, None), copy(from_server, to_client, Some(shared))) } => {}
                    _ = cuts.changed() => {}
                }
            });
        }
    }

    async fn packets(self, socket: Arc<UdpSocket>) {
        // With the server too: the system may give a port of a former client to a new one.
        let mut paths: HashMap<(SocketAddr, u16), Arc<UdpSocket>> = HashMap::new();
        let mut buffer = [0; 2048];
        loop {
            // Windows reports here that a former client is gone.
            let Ok((length, client)) = socket.recv_from(&mut buffer).await else { continue };
            let server = self.shared.server.load(Relaxed);
            let path = match paths.entry((client, server)) {
                Entry::Occupied(path) => path.get().clone(),
                Entry::Vacant(place) => {
                    let path = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
                    path.connect(("127.0.0.1", server)).await.unwrap();
                    tokio::spawn(self.clone().answers(path.clone(), socket.clone(), client));
                    place.insert(path).clone()
                }
            };
            let datagram = buffer[..length].to_vec();
            self.pass(0, length, async move { _ = path.send(&datagram).await });
        }
    }

    async fn answers(self, path: Arc<UdpSocket>, socket: Arc<UdpSocket>, client: SocketAddr) {
        let mut buffer = [0; 2048];
        loop {
            // Nobody may be listening at the other end for a while.
            let Ok(length) = path.recv(&mut buffer).await else {
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            };
            let (datagram, socket) = (buffer[..length].to_vec(), socket.clone());
            self.pass(1, length, async move { _ = socket.send_to(&datagram, client).await });
        }
    }

    fn pass(&self, way: usize, size: usize, send: impl Future<Output = ()> + Send + 'static) {
        let (lost, delay) = {
            let mut faults = self.shared.faults.lock();
            let (chance, wait) = (faults.next() % 1000, faults.next());
            let queue = faults.queue(way, size);
            let delay = Duration::from_millis(wait % (faults.delay + 1)) + queue.unwrap_or_default();
            (chance < faults.lost || queue.is_none(), delay)
        };
        if lost || self.shared.blocked.load(Relaxed) || *self.shared.cuts.borrow() % 2 == 1 {
            return;
        }
        self.shared.forwarded.fetch_add(1, Relaxed);
        tokio::spawn(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            send.await;
        });
    }

    /// Of a hundred packets, how many are lost, and how late the others are, in milliseconds.
    pub fn disturb(&self, lost: u64, delay: u64) {
        let faults = &mut *self.shared.faults.lock();
        (faults.lost, faults.delay) = (lost * 10, delay);
    }

    /// How many bits per second pass, towards the server and towards the clients. 0 for no limit.
    #[allow(dead_code, reason = "the tests of videos use it")]
    pub fn narrow(&self, up: u64, down: u64) {
        self.shared.faults.lock().rates = [up, down];
    }

    /// UDP passes no more, or again. The web does not change.
    pub fn block_packets(&self, blocked: bool) {
        self.shared.blocked.store(blocked, Relaxed);
    }

    /// Nothing passes any more, or everything again.
    pub fn cut(&self, cut: bool) {
        self.shared.cuts.send_modify(|cuts| {
            if (*cuts % 2 == 1) != cut {
                *cuts += 1;
            }
        });
    }

    /// Packets forwarded so far, both ways.
    pub fn forwarded(&self) -> u64 {
        self.shared.forwarded.load(Relaxed)
    }
}

async fn copy(mut from: tcp::OwnedReadHalf, mut to: tcp::OwnedWriteHalf, server: Option<Arc<Shared>>) {
    let mut buffer = vec![0; 64 * 1024];
    while let Ok(length @ 1..) = from.read(&mut buffer).await {
        let part = &mut buffer[..length];
        // The server tells its own port, which would go round us. As many digits: the message keeps
        // its length.
        if let Some(server) = &server {
            let [theirs, ours] = [server.server.load(Relaxed), server.ours].map(|port| format!("\"port\":{port}"));
            assert_eq!(theirs.len(), ours.len());
            if let Some(at) = part.windows(theirs.len()).position(|w| w == theirs.as_bytes()) {
                part[at..at + ours.len()].copy_from_slice(ours.as_bytes());
            }
        }
        if to.write_all(part).await.is_err() {
            break;
        }
    }
    let _ = to.shutdown().await;
}
