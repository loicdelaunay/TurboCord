use crate::{Error, Result};
use rustls::ClientConfig;
use rustls_platform_verifier::BuilderVerifierExt;
use std::sync::{Arc, OnceLock};

/// Shared by every connection, because the certificates of the system it holds
/// weigh more than all the rest.
pub(crate) fn config() -> Result<Arc<ClientConfig>> {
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

/// A client for HTTP/2 and HTTP/1.1.
pub(crate) fn http() -> Result<reqwest::ClientBuilder> {
    let mut config = ClientConfig::clone(&*config()?);
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(reqwest::Client::builder().user_agent(crate::USER_AGENT).tls_backend_preconfigured(config))
}
