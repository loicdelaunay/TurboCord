//! Listening sockets, HTTPS certificates and client addresses.

use crate::{app::App, config::Config, error::Error, limit::address_key, rest};
use anyhow::{Context, Result};
use axum::{
    Router,
    extract::{ConnectInfo, FromRequestParts, Request},
    http::{HeaderMap, StatusCode, header::HOST, request::Parts},
    response::{IntoResponse, Redirect},
};
use axum_server::{Handle, accept::Accept};
use futures::{StreamExt, future::BoxFuture};
use rustls_acme::{
    AcmeConfig,
    caches::DirCache,
    rustls::{
        self, ClientConfig, RootCertStore,
        pki_types::{CertificateDer, pem::PemObject},
    },
};
use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite};
use turbocord_model::gateway::close;

const HANDSHAKE_WITHIN: Duration = Duration::from_secs(10);
const FIRST_REQUEST_WITHIN: Duration = Duration::from_secs(30);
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

pub fn listen(config: &Config) -> Result<TcpListener> {
    let address = config.bind_address();
    let bound = TcpListener::bind(address).or_else(|e| {
        // No IPv6 on this machine.
        if config.bind.is_none() && address.is_ipv6() {
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, address.port()))
        } else {
            Err(e)
        }
    });
    let listener = bound.with_context(|| format!("cannot listen on {address}"))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// The socket that sends plain HTTP visitors to HTTPS.
pub fn listen_for_redirects(config: &Config) -> Result<Option<TcpListener>> {
    if !config.automatic_https() {
        return Ok(None);
    }
    let address = config.redirect_bind.unwrap_or(SocketAddr::new(config.bind_address().ip(), 80));
    let bound = TcpListener::bind(address).or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, address.port())));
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
            handle.graceful_shutdown(Some(STOP_WITHIN));
        }
    });
    let service = rest::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let server = axum_server::from_tcp(listener)?.handle(handle.clone()).first_request_timeout(FIRST_REQUEST_WITHIN);
    if !app.config.automatic_https() {
        if app.config.domain.is_some() && app.config.trusted_proxies.is_empty() {
            tracing::warn!("`trusted_proxies` is empty: everyone behind the reverse proxy shares the same rate limits");
        }
        return server.serve(service).await.context("HTTP server");
    }

    if let Some(listener) = redirects {
        let target = Arc::<str>::from(app.urls.http.as_str());
        let redirect = Router::new().fallback(async move |request: Request| redirect(&target, &request));
        let server =
            axum_server::from_tcp(listener)?.handle(handle.clone()).first_request_timeout(FIRST_REQUEST_WITHIN);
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
    let served = server.acceptor(Patient(acceptor)).serve(service).await;
    renewal.abort();
    served.context("HTTPS server")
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

#[cfg(test)]
mod tests {
    use super::*;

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
