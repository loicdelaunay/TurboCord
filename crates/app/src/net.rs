//! Which addresses of the network may be reached, when a stranger chooses them.

use parking_lot::Mutex;
use reqwest::{
    Client,
    dns::{Addrs, Name, Resolve, Resolving},
    header::LOCATION,
    redirect,
};
use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
};
use url::{Host, Url};

/// Looks names up, and only gives the addresses anyone could reach. The
/// connection uses these very addresses: a second answer cannot differ.
pub struct Public;

impl Resolve for Public {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            only_public(found)
        })
    }
}

fn only_public(found: impl Iterator<Item = SocketAddr>) -> Result<Addrs, Box<dyn std::error::Error + Send + Sync>> {
    let public: Vec<_> = found.filter(|a| is_public(a.ip())).collect();
    if public.is_empty() {
        return Err("this name has no public address".into());
    }
    Ok(Box::new(public.into_iter()))
}

/// The same for addresses found in messages, which may go through the proxy of the
/// system: its own name is looked up here too, and may be on a private network.
#[derive(Default)]
struct Given(Mutex<HashSet<String>>);

impl Given {
    /// To call before anything is asked there. Whether it may be: over HTTPS, and not
    /// at an address of this computer or of its network.
    fn accepts(&self, url: &Url) -> bool {
        let named = match url.host() {
            Some(Host::Domain(name)) => {
                self.0.lock().insert(name.to_owned());
                true
            }
            Some(Host::Ipv4(ip)) => is_public(ip.into()),
            Some(Host::Ipv6(ip)) => is_public(ip.into()),
            None => false,
        };
        named && url.scheme() == "https"
    }
}

impl Resolve for Given {
    fn resolve(&self, name: Name) -> Resolving {
        let given = self.0.lock().contains(name.as_str());
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            if given { only_public(found) } else { Ok(Box::new(found.collect::<Vec<_>>().into_iter()) as Addrs) }
        })
    }
}

/// Fetches what messages refer to. Whoever runs a server chooses these addresses, and
/// no click is needed: they must not reach the network of the user, except for the
/// servers that are there.
#[derive(Clone)]
pub struct Fetcher {
    /// For the servers of the user.
    own: Client,
    others: Client,
    given: Arc<Given>,
    is_own: Arc<dyn Fn(&Url) -> bool + Send + Sync>,
}

const MAX_REDIRECTS: usize = 5;

impl Fetcher {
    /// `is_own` tells the servers the user added.
    pub fn new(is_own: impl Fn(&Url) -> bool + Send + Sync + 'static) -> reqwest::Result<Self> {
        let given = Arc::<Given>::default();
        let client =
            |follow| Client::builder().user_agent(turbocord_core::client::USER_AGENT).referer(false).redirect(follow);
        // Its names may lead to the network of the user: what is elsewhere is not for it.
        let at_home = redirect::Policy::custom(|attempt| {
            let from = attempt.previous().last().map(Url::origin);
            match attempt.previous().len() {
                0..=MAX_REDIRECTS if from == Some(attempt.url().origin()) => attempt.follow(),
                0..=MAX_REDIRECTS => attempt.stop(),
                _ => attempt.error("redirected too many times"),
            }
        });
        let elsewhere = redirect::Policy::custom({
            let given = given.clone();
            move |attempt| match attempt.previous().len() {
                0..=MAX_REDIRECTS if given.accepts(attempt.url()) => attempt.follow(),
                _ => attempt.error("redirected where it may not go"),
            }
        });
        let others = client(elsewhere).dns_resolver(given.clone()).build()?;
        Ok(Self { own: client(at_home).build()?, others, given, is_own: Arc::new(is_own) })
    }

    pub async fn get(&self, url: &str) -> anyhow::Result<reqwest::Response> {
        let mut url = Url::parse(url)?;
        for _ in 0..=MAX_REDIRECTS {
            if !(self.is_own)(&url) {
                break;
            }
            let answer = self.own.get(url.clone()).send().await?.error_for_status()?;
            let next = answer.headers().get(LOCATION).filter(|_| answer.status().is_redirection());
            let Some(next) = next else { return Ok(answer) };
            // Files kept by a provider, for instance: like any other address from there.
            url = answer.url().join(next.to_str()?)?;
        }
        anyhow::ensure!(self.given.accepts(&url), "not a public address over HTTPS");
        Ok(self.others.get(url).send().await?.error_for_status()?)
    }
}

/// Whether anyone could reach this address, as far as it says: over HTTPS, without a
/// password, under a name that is not one of a local network.
pub fn looks_public(url: &Url) -> bool {
    const LOCAL: [&str; 11] =
        ["local", "localhost", "lan", "home", "internal", "intranet", "private", "corp", "arpa", "test", "onion"];
    let host = match url.host() {
        Some(Host::Domain(name)) => {
            let last = name.trim_end_matches('.').rsplit_once('.').map(|(_, last)| last);
            last.is_some_and(|last| !LOCAL.contains(&last))
        }
        Some(Host::Ipv4(ip)) => is_public(ip.into()),
        Some(Host::Ipv6(ip)) => is_public(ip.into()),
        None => false,
    };
    host && url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
}

/// The same, once its name is looked up: it may still lead to the network of the user.
pub async fn is_reachable(url: &Url) -> bool {
    if !looks_public(url) {
        return false;
    }
    let Some(Host::Domain(name)) = url.host() else { return true };
    let found = tokio::net::lookup_host((name, 443)).await;
    let found: Vec<_> = found.into_iter().flatten().collect();
    !found.is_empty() && found.iter().all(|a| is_public(a.ip()))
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
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
    async fn addresses_anyone_could_reach() {
        let public = |url: &str| looks_public(&Url::parse(url).unwrap());
        assert!(public("https://cdn.discordapp.com/a.png?ex=1") && public("https://1.1.1.1:8443/a.png"));
        for local in [
            "http://cdn.example.org/a.png",
            "https://nas/a.png",
            "https://localhost/a.png",
            "https://turbocord.local/a.png",
            "https://chat.home.arpa./a.png",
            "https://192.168.1.4/a.png",
            "https://[fd00::1]/a.png",
            "https://me:secret@example.org/a.png",
        ] {
            assert!(!public(local), "{local}");
        }
        assert!(!is_reachable(&Url::parse("https://10.0.0.1/a.png").unwrap()).await);
        assert!(is_reachable(&Url::parse("https://1.1.1.1/a.png").unwrap()).await);
    }

    /// Answers each connection with `answer`, and counts them.
    async fn server(answer: String) -> (String, Arc<Mutex<usize>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::<Mutex<usize>>::default();
        let count = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                *count.lock() += 1;
                let _ = socket.read(&mut [0; 4096]).await;
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        (origin, seen)
    }

    #[tokio::test]
    async fn messages_do_not_reach_the_network_of_the_user() {
        let (router, seen) = server("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok".into()).await;
        let (home, asked) =
            server(format!("HTTP/1.1 302 Found\r\nlocation: {router}/reboot\r\ncontent-length: 0\r\n\r\n")).await;
        let own = Url::parse(&home).unwrap().origin();
        let fetcher = Fetcher::new(move |url| url.origin() == own).unwrap();
        let port = router.rsplit(':').next().unwrap();
        for url in [
            format!("{router}/reboot"),
            format!("http://localhost:{port}/"),
            format!("https://localhost:{port}/"),
            format!("https://127.0.0.1:{port}/"),
            "http://example.com/a.png".into(),
            "https://[::1]/".into(),
            "file:///etc/passwd".into(),
        ] {
            assert!(fetcher.get(&url).await.is_err(), "{url}");
        }
        // The server of the user is there, but cannot lead elsewhere there.
        assert!(fetcher.get(&format!("{home}/a.png")).await.is_err());
        assert_eq!((*asked.lock(), *seen.lock()), (1, 0));
        // Nor by a name, which is only looked up on the way.
        let (home, _) =
            server(format!("HTTP/1.1 302 Found\r\nlocation: https://localhost:{port}/\r\ncontent-length: 0\r\n\r\n"))
                .await;
        let own = Url::parse(&home).unwrap().origin();
        let fetcher = Fetcher::new(move |url| url.origin() == own).unwrap();
        assert!(fetcher.get(&format!("{home}/a.png")).await.is_err());
        assert_eq!(*seen.lock(), 0, "it was reached");
        let origin = Url::parse(&router).unwrap().origin();
        let fetcher = Fetcher::new(move |url| url.origin() == origin).unwrap();
        assert_eq!(fetcher.get(&format!("{router}/a.png")).await.unwrap().text().await.unwrap(), "ok");
    }
}
