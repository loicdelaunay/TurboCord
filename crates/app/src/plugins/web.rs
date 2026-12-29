//! Requests of plugins. They carry nothing of the application, go to public
//! addresses only, and never further than the address the user accepted.

use crate::net::Public;
use reqwest::{Client, Method, redirect};
use std::{sync::Arc, time::Duration};
use turbocord_plugin_host::{HttpMethod, HttpReplier, HttpReply, HttpRequest};

const CONNECT: Duration = Duration::from_secs(10);
/// From the first byte sent to the last one received.
const TOTAL: Duration = Duration::from_secs(20);

/// Without a proxy: it would look names up itself, and the check of the address
/// would mean nothing.
pub fn client() -> reqwest::Result<Client> {
    Client::builder()
        .user_agent(concat!("TurboCord-extension/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .referer(false)
        .redirect(redirect::Policy::none())
        .no_proxy()
        .dns_resolver(Arc::new(Public))
        .connect_timeout(CONNECT)
        .timeout(TOTAL)
        .build()
}

pub async fn run(client: Client, request: HttpRequest) -> Result<HttpReply, String> {
    let method = match request.method {
        HttpMethod::Get => Method::GET,
        HttpMethod::Head => Method::HEAD,
        HttpMethod::Post => Method::POST,
        HttpMethod::Put => Method::PUT,
        HttpMethod::Patch => Method::PATCH,
        HttpMethod::Delete => Method::DELETE,
    };
    let mut asked = client.request(method, request.url);
    for (name, value) in request.headers {
        asked = asked.header(name, value);
    }
    if !request.body.is_empty() {
        asked = asked.body(request.body);
    }
    // The error names the cause at the end of its chain.
    let explain = |e: reqwest::Error| format!("{:#}", anyhow::Error::from(e.without_url()));
    let mut response = asked.send().await.map_err(explain)?;
    let status = response.status().as_u16();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(explain)? {
        if body.len() + chunk.len() > HttpReplier::MAX_BODY {
            return Err("response too large".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(HttpReply { status, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_name_of_this_computer_is_refused() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let request = |url: String| HttpRequest { method: HttpMethod::Get, url, headers: Vec::new(), body: Vec::new() };
        let error = run(client().unwrap(), request(format!("https://localhost:{port}/"))).await.unwrap_err();
        assert!(error.contains("no public address"), "{error}");
        let error = run(client().unwrap(), request("http://example.com/".into())).await.unwrap_err();
        assert!(error.contains("scheme"), "{error}");
        assert!(futures::FutureExt::now_or_never(listener.accept()).is_none(), "nobody connected");
    }
}
