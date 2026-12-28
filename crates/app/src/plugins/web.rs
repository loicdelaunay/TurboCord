//! Requests of plugins. They carry nothing of the application, go to public
//! addresses only, and never further than the address the user accepted.

use reqwest::{
    Client, Method,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect,
};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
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

/// Looks names up, and only gives the addresses anyone could reach. The
/// connection uses these very addresses: a second answer cannot differ.
struct Public;

impl Resolve for Public {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let public: Vec<SocketAddr> = found.filter(|a| is_public(a.ip())).collect();
            if public.is_empty() {
                return Err("this name has no public address".into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let reserved = a == 0
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_documentation()
        // Shared by the customers of a provider.
        || a == 100 && b & 0xC0 == 64
        || (a, b, c) == (192, 0, 0)
        // Former relays from IPv6.
        || (a, b, c) == (192, 88, 99)
        || a == 198 && b & 0xFE == 18
        // Multicast, reserved, broadcast.
        || a >= 224;
    !reserved
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // Only this part of the space is handed out for the public network.
    let global = s[0] & 0xE000 == 0x2000;
    let documentation = s[0] == 0x2001 && s[1] == 0x0DB8 || s[0] & 0xFFF0 == 0x3FF0;
    // Addresses of protocols, and those that carry an IPv4 address inside.
    let special = s[0] == 0x2001 && s[1] < 0x0200 || s[0] == 0x2002;
    global && !documentation && !special
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses() {
        for public in ["1.1.1.1", "100.63.0.1", "100.128.0.1", "198.20.0.1", "172.32.0.1", "2606:4700::1111"] {
            assert!(is_public(public.parse().unwrap()), "{public}");
        }
        for private in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.168.1.1",
            "192.0.0.8",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:1.1.1.1",
            "64:ff9b::7f00:1",
            "2001:db8::1",
            "2002:7f00:1::",
            "fc00::1",
            "fe80::1",
            "ff02::1",
        ] {
            assert!(!is_public(private.parse().unwrap()), "{private}");
        }
    }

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
