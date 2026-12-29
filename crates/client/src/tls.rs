use crate::{
    Error, Result,
    endpoints::{is_encrypted, is_local},
};
use hyper_util::client::proxy::matcher::Matcher;
use rustls::ClientConfig;
use rustls_platform_verifier::BuilderVerifierExt;
use std::sync::{Arc, OnceLock};
use url::Url;

/// Shared by every connection, because the certificates of the system it holds
/// weigh more than all the rest.
fn config() -> Result<Arc<ClientConfig>> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    if let Some(config) = CONFIG.get() {
        return Ok(config.clone());
    }
    let failed = |_| Error::Protocol("TLS is not available");
    // Named explicitly: other crates may link a second provider, and rustls
    // then refuses to choose.
    let config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(failed)?
        .with_platform_verifier()
        .map_err(failed)?
        .with_no_client_auth();
    Ok(CONFIG.get_or_init(|| Arc::new(config)).clone())
}

/// Whether what goes to that server goes through a proxy of the system.
pub(crate) fn is_behind_proxy(server: &Url) -> bool {
    let scheme = if is_encrypted(server) { "https" } else { "http" };
    let address = format!("{scheme}://{}", server.authority()).parse();
    !is_local(server) && address.is_ok_and(|address| Matcher::from_system().intercept(&address).is_some())
}

pub(crate) const HTTP1: &[&str] = &["http/1.1"];
pub(crate) const HTTP2: &[&str] = &["h2", "http/1.1"];

/// A client for one server, through the proxy of the system unless that server
/// is on this computer or its network.
pub(crate) fn http(server: &Url, protocols: &[&str]) -> Result<reqwest::ClientBuilder> {
    let mut config = ClientConfig::clone(&*config()?);
    config.alpn_protocols = protocols.iter().map(|p| p.as_bytes().to_vec()).collect();
    let http = reqwest::Client::builder().user_agent(crate::USER_AGENT).tls_backend_preconfigured(config);
    Ok(if is_local(server) { http.no_proxy() } else { http })
}
