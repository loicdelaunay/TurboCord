//! Listening sockets, HTTPS certificates and client addresses.

use crate::{app::App, config::Config, error::Error, limit::address_key, rest, voice::Relay};
use anyhow::{Context, Result};
use axum::{
    Router,
    extract::{
        ConnectInfo, FromRequestParts, Request,
        ws::{CloseFrame, Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, header::HOST, request::Parts},
    response::{IntoResponse, Redirect},
};
use axum_server::{
    Handle, Server,
    accept::{Accept, DefaultAcceptor},
};
use futures::{StreamExt, future::BoxFuture};
use parking_lot::Mutex;
use rustls_acme::{
    AcmeConfig,
    caches::DirCache,
    rustls::{
        self, ClientConfig, RootCertStore,
        pki_types::{CertificateDer, pem::PemObject},
    },
};
use std::{
    collections::HashMap,
    io::{self, IoSlice},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener},
    path::Path,
    pin::Pin,
    sync::Arc,
    task::{self, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use turbocord_model::gateway::close;

/// Ends a WebSocket and says why. A connection dropped with something left to read is reset by the
/// system, which may throw the reason away before it is read: what still comes is read for a while.
pub async fn say_why(socket: &mut WebSocket, code: u16, reason: &'static str, within: Duration) {
    let message = Message::Close(Some(CloseFrame { code, reason: reason.into() }));
    if let Ok(Ok(())) = tokio::time::timeout(within, socket.send(message)).await {
        let rest = async { while let Some(Ok(_)) = socket.recv().await {} };
        let _ = tokio::time::timeout(Duration::from_secs(2), rest).await;
    }
}

const HANDSHAKE_WITHIN: Duration = Duration::from_secs(10);
const FIRST_REQUEST_WITHIN: Duration = Duration::from_secs(30);
/// How long a connection may stay open between two requests. Longer than clients
/// and proxies keep theirs, for them to be the ones that close.
const IDLE_WITHIN: Duration = Duration::from_secs(75);
/// Each connection takes one of the few files a process may open. Generous all the
/// same: a client opens one for each picture of a page, and a household shares an address.
const MAX_CONNECTIONS: usize = 256;
const STOP_WITHIN: Duration = Duration::from_secs(5);

/// The address of the client, reduced to its network for IPv6. A header is only
/// believed when it comes from a trusted proxy.
pub struct ClientIp(pub IpAddr);

impl FromRequestParts<Arc<App>> for ClientIp {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Error> {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>();
        let peer = peer.map_or(IpAddr::from(Ipv4Addr::UNSPECIFIED), |c| c.0.ip().to_canonical());
        Ok(Self(address_key(client_address(peer, &parts.headers, &app.config))))
    }
}

fn client_address(peer: IpAddr, headers: &HeaderMap, config: &Config) -> IpAddr {
    let trusted = |ip: &IpAddr| config.trusted_proxies.iter().any(|net| net.contains(ip));
    let mut address = peer;
    // Each proxy appends who it heard from: go back until one is not ours.
    let forwarded = headers.get_all("x-forwarded-for").iter().filter_map(|v| v.to_str().ok());
    let hops: Vec<&str> = forwarded.flat_map(|v| v.split(',')).collect();
    for hop in hops.iter().rev() {
        if !trusted(&address) {
            break;
        }
        let Ok(ip) = hop.trim().parse::<IpAddr>() else { break };
        address = ip.to_canonical();
    }
    address
}

/// Every address means both families: Windows only gives IPv6 unless asked.
pub fn listen_on(address: SocketAddr, kind: socket2::Type) -> io::Result<socket2::Socket> {
    let socket = socket2::Socket::new(socket2::Domain::for_address(address), kind, None)?;
    if address.ip() == IpAddr::from(Ipv6Addr::UNSPECIFIED) {
        socket.set_only_v6(false)?;
    }
    if kind == socket2::Type::STREAM {
        // A server that starts again finds its port still kept for its former connections. On
        // Windows this option means something else: anybody could take the port.
        #[cfg(unix)]
        socket.set_reuse_address(true)?;
        socket.bind(&address.into())?;
        socket.listen(1024)?;
    } else {
        socket.bind(&address.into())?;
    }
    Ok(socket)
}

fn listen_for_http(address: SocketAddr) -> io::Result<TcpListener> {
    listen_on(address, socket2::Type::STREAM).map(TcpListener::from)
}

pub fn listen(config: &Config) -> Result<TcpListener> {
    let address = config.bind_address();
    let bound = listen_for_http(address).or_else(|e| {
        // No IPv6 on this machine.
        if config.bind.is_none() && address.is_ipv6() {
            listen_for_http((Ipv4Addr::UNSPECIFIED, address.port()).into())
        } else {
            Err(e)
        }
    });
    let listener = bound.with_context(|| format!("cannot listen on {address}"))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// The port of the calls, `None` when voice is off. `http` is where the rest is served. A port
/// taken by something else must not keep people from writing to each other.
pub fn listen_for_voice(config: &Config, http: SocketAddr) -> Option<Arc<Relay>> {
    if !config.voice.enabled {
        return None;
    }
    let address = config.voice_bind_address(http);
    let total = u64::from(config.voice.total_mbps) * 1_000_000;
    let video = config.voice.video_limits().bitrate;
    let bound = Relay::bind(address, total, video).or_else(|e| {
        // The system chose the one of HTTP: any other does as well.
        let chosen = config.voice.port.is_none() && config.bind_address().port() == 0;
        if chosen { Relay::bind(SocketAddr::new(address.ip(), 0), total, video) } else { Err(e) }
    });
    let relay = bound.inspect_err(|e| {
        tracing::error!(
            "voice channels are off: {e:#}. A proxy with HTTP/3 may hold this port: choose another one with \
             `port` in [voice], or `enabled = false`"
        );
    });
    relay.ok()
}

/// The socket that sends plain HTTP visitors to HTTPS.
pub fn listen_for_redirects(config: &Config) -> Result<Option<TcpListener>> {
    if !config.automatic_https() {
        return Ok(None);
    }
    let address = config.redirect_bind.unwrap_or(SocketAddr::new(config.bind_address().ip(), 80));
    let bound = listen_for_http(address).or_else(|_| listen_for_http((Ipv4Addr::UNSPECIFIED, address.port()).into()));
    match bound {
        Ok(l) => {
            l.set_nonblocking(true)?;
            Ok(Some(l))
        }
        // Convenient but not needed: certificates only use the HTTPS port.
        Err(e) => {
            tracing::warn!("no redirection from http:// ({address}: {e})");
            Ok(None)
        }
    }
}

pub async fn serve(
    app: Arc<App>,
    listener: TcpListener,
    redirects: Option<TcpListener>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<()> {
    let handle = Handle::new();
    tokio::spawn({
        let (app, handle) = (app.clone(), handle.clone());
        async move {
            shutdown.await;
            tracing::info!("stopping");
            app.hub.end_all(close::UNKNOWN_ERROR);
            app.voice.stop();
            if let Err(e) = crate::voice::calls::stop(&app) {
                tracing::error!("calls: {e:?}");
            }
            handle.graceful_shutdown(Some(STOP_WITHIN));
        }
    });
    let service = rest::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let seats = Seats::default();
    let server = hurried(listener, &handle)?;
    if !app.config.automatic_https() {
        if app.config.domain.is_some() && app.config.trusted_proxies.is_empty() {
            tracing::warn!("`trusted_proxies` is empty: everyone behind the reverse proxy shares the same limits");
        }
        let acceptor = Seated { seats, app, inner: DefaultAcceptor };
        return server.acceptor(acceptor).serve(service).await.context("HTTP server");
    }

    if let Some(listener) = redirects {
        let target = Arc::<str>::from(app.urls.http.as_str());
        let redirect = Router::new().fallback(async move |request: Request| redirect(&target, &request));
        let acceptor = Seated { seats: seats.clone(), app: app.clone(), inner: DefaultAcceptor };
        let server = hurried(listener, &handle)?.acceptor(acceptor);
        tokio::spawn(server.serve(redirect.into_make_service()));
    }
    let acme = &app.config.acme;
    let mut config = AcmeConfig::new(app.config.domain.iter())
        .contact(acme.email.iter().map(|e| format!("mailto:{e}")))
        .cache(DirCache::new(app.config.data_dir.join("acme")))
        .directory_lets_encrypt(true);
    if let Some(directory) = &acme.directory {
        config = config.directory(directory);
    }
    if let Some(file) = &acme.ca_file {
        config = config.client_tls_config(trust_only(file)?);
    }
    let mut state = config.state();
    let acceptor = state.axum_acceptor(state.default_rustls_config());
    // Obtains the certificate, then sleeps until it has to be renewed.
    let renewal = tokio::spawn(async move {
        while let Some(event) = state.next().await {
            match event {
                Ok(e) => tracing::info!("certificate: {e:?}"),
                Err(e) => tracing::error!("certificate: {e}"),
            }
        }
    });
    let acceptor = Seated { seats, app, inner: Patient(acceptor) };
    let served = server.acceptor(acceptor).serve(service).await;
    renewal.abort();
    served.context("HTTPS server")
}

/// A server that closes the connections on which nothing happens.
fn hurried(listener: TcpListener, handle: &Handle<SocketAddr>) -> io::Result<Server<SocketAddr>> {
    let mut server = axum_server::from_tcp(listener)?.handle(handle.clone());
    let http = server.http_builder();
    http.http1().header_read_timeout(IDLE_WITHIN);
    http.http2().keep_alive_interval(IDLE_WITHIN).keep_alive_timeout(IDLE_WITHIN);
    Ok(server.first_request_timeout(FIRST_REQUEST_WITHIN))
}

fn trust_only(file: &Path) -> Result<Arc<ClientConfig>> {
    let context = || format!("cannot read certificates from {}", file.display());
    let mut roots = RootCertStore::empty();
    for certificate in CertificateDer::pem_file_iter(file).with_context(context)? {
        roots.add(certificate.with_context(context)?)?;
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions()?;
    Ok(Arc::new(config.with_root_certificates(roots).with_no_client_auth()))
}

fn redirect(target: &str, request: &Request) -> axum::response::Response {
    // Only GET and HEAD can be repeated without the client noticing; the token
    // of anything else was already sent in clear text.
    if !request.method().is_safe() || !request.headers().contains_key(HOST) {
        return (StatusCode::UPGRADE_REQUIRED, "Use https://").into_response();
    }
    let path = request.uri().path_and_query().map_or("/", |p| p.as_str());
    Redirect::permanent(&format!("{target}{path}")).into_response()
}

/// Gives up on clients that never finish their TLS handshake.
#[derive(Clone)]
struct Patient<A>(A);

impl<I, S, A> Accept<I, S> for Patient<A>
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    S: Send + 'static,
    A: Accept<I, S, Future: Send + 'static>,
{
    type Stream = A::Stream;
    type Service = A::Service;
    type Future = BoxFuture<'static, io::Result<(Self::Stream, Self::Service)>>;

    fn accept(&self, stream: I, service: S) -> Self::Future {
        let accept = self.0.accept(stream, service);
        Box::pin(async { tokio::time::timeout(HANDSHAKE_WITHIN, accept).await.map_err(io::Error::other)? })
    }
}

/// Connections open from each address.
#[derive(Clone, Default)]
struct Seats(Arc<Mutex<HashMap<IpAddr, usize>>>);

impl Seats {
    fn take(&self, address: IpAddr) -> Option<Seat> {
        let mut taken = self.0.lock();
        let count = taken.entry(address).or_default();
        if *count >= MAX_CONNECTIONS {
            return None;
        }
        *count += 1;
        Some(Seat { seats: self.clone(), address })
    }
}

/// Given back when dropped.
struct Seat {
    seats: Seats,
    address: IpAddr,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut taken = self.seats.0.lock();
        if let Some(count) = taken.get_mut(&self.address) {
            *count -= 1;
            if *count == 0 {
                taken.remove(&self.address);
            }
        }
    }
}

/// Turns away an address that already has too many connections. Those of a trusted
/// proxy are for many people: counting them is its business.
#[derive(Clone)]
struct Seated<A> {
    seats: Seats,
    app: Arc<App>,
    inner: A,
}

impl<S, A: Accept<Occupied, S>> Accept<TcpStream, S> for Seated<A>
where
    A::Future: Send + 'static,
{
    type Stream = A::Stream;
    type Service = A::Service;
    type Future = BoxFuture<'static, io::Result<(Self::Stream, Self::Service)>>;

    fn accept(&self, stream: TcpStream, service: S) -> Self::Future {
        let peer = match stream.peer_addr() {
            Ok(peer) => peer.ip().to_canonical(),
            Err(e) => return Box::pin(async { Err(e) }),
        };
        // What is written leaves at once: sound goes there where UDP is blocked.
        let _ = stream.set_nodelay(true);
        let trusted = self.app.config.trusted_proxies.iter().any(|net| net.contains(&peer));
        let seat = if trusted { None } else { self.seats.take(address_key(peer)) };
        if seat.is_none() && !trusted {
            return Box::pin(async { Err(io::Error::other("too many connections from this address")) });
        }
        Box::pin(self.inner.accept(Occupied { stream, _seat: seat }, service))
    }
}

/// A connection and its seat, kept together even once it became a WebSocket.
struct Occupied {
    stream: TcpStream,
    _seat: Option<Seat>,
}

impl AsyncRead for Occupied {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Occupied {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write_vectored(cx, bufs)
    }
    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        time::Instant,
    };

    /// A server on this machine, with its address and the directory of its data.
    fn server(change: impl FnOnce(&mut Config)) -> (SocketAddr, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            data_dir: dir.path().join("data"),
            bind: Some("127.0.0.1:0".parse().unwrap()),
            ..Default::default()
        };
        change(&mut config);
        let server = crate::Server::bind(config).unwrap();
        let address = server.address();
        tokio::spawn(server.run(std::future::pending()));
        (address, dir)
    }

    /// Asks for a page and tells whether an answer came; the connection stays open.
    async fn ask(stream: &mut TcpStream) -> bool {
        let sent = stream.write_all(b"GET /api/ping HTTP/1.1\r\nhost: x\r\n\r\n").await;
        let mut answer = [0; 1024];
        sent.is_ok() && stream.read(&mut answer).await.is_ok_and(|n| answer[..n].ends_with(b"}"))
    }

    // Time jumps to the next timer whenever everyone waits.
    #[tokio::test(start_paused = true)]
    async fn idle_connections_are_closed() {
        let (address, _dir) = server(|_| {});
        let start = Instant::now();
        let mut stream = TcpStream::connect(address).await.unwrap();
        assert!(ask(&mut stream).await);
        assert!(ask(&mut stream).await, "kept for the next request");
        let end = tokio::time::timeout(Duration::from_secs(600), stream.read(&mut [0; 16])).await;
        assert_eq!(end.expect("still open").unwrap_or(0), 0);
        assert!(start.elapsed() >= IDLE_WITHIN);
    }

    // Elsewhere, a process may not open that many files by default.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn one_address_cannot_take_every_connection() {
        let (address, _dir) = server(|_| {});
        let mut open = Vec::new();
        for _ in 0..MAX_CONNECTIONS {
            open.push(TcpStream::connect(address).await.unwrap());
        }
        // The last one was accepted once it has an answer.
        assert!(ask(open.last_mut().unwrap()).await);
        assert!(!ask(&mut TcpStream::connect(address).await.unwrap()).await);
        open.truncate(MAX_CONNECTIONS / 2);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ask(&mut TcpStream::connect(address).await.unwrap()).await {
            assert!(Instant::now() < deadline, "the places of closed connections are not free again");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let (address, _dir) = server(|c| c.trusted_proxies = vec!["127.0.0.0/8".parse().unwrap()]);
        open.clear();
        for _ in 0..=MAX_CONNECTIONS {
            open.push(TcpStream::connect(address).await.unwrap());
        }
        assert!(ask(open.last_mut().unwrap()).await, "a proxy speaks for many people");
    }

    #[test]
    fn forwarded_addresses_are_only_believed_from_a_trusted_proxy() {
        let config = Config { trusted_proxies: vec!["10.0.0.0/8".parse().unwrap()], ..Default::default() };
        let from = |peer: &str, header: &str| {
            let headers = HeaderMap::from_iter([("x-forwarded-for".parse().unwrap(), header.parse().unwrap())]);
            client_address(peer.parse().unwrap(), &headers, &config).to_string()
        };
        assert_eq!(from("203.0.113.9", "1.1.1.1"), "203.0.113.9");
        assert_eq!(from("10.0.0.2", "1.1.1.1"), "1.1.1.1");
        // What the client itself wrote comes before what the proxy added.
        assert_eq!(from("10.0.0.2", "6.6.6.6, 1.1.1.1, 10.0.0.3"), "1.1.1.1");
        assert_eq!(from("10.0.0.2", "garbage"), "10.0.0.2");
    }
}
