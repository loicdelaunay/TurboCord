use crate::{Cdn, Error, Result, tls};
use reqwest::{Client, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{net::IpAddr, time::Duration};
use url::{Host, Url};

/// What differs between servers speaking the same protocol.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Quirks {
    pub official: bool,
    /// Understands operation 37; older servers want one operation 14 per guild.
    pub bulk_subscriptions: bool,
    /// The CDN honours `?size=` and converts formats.
    pub cdn_resize: bool,
    /// `/gifs` answers. Self-hosted servers relied on Tenor, which closed.
    pub gif_search: bool,
}

/// Where one instance lives.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Endpoints {
    pub name: String,
    /// Versioned, such as `https://discord.com/api/v9`.
    pub api: Url,
    pub gateway: Url,
    pub cdn: Url,
    pub quirks: Quirks,
    /// Login by QR code, which only official Discord has.
    #[serde(default)]
    pub remote_auth: Option<Url>,
}

fn constant(url: &str) -> Url {
    Url::parse(url).expect("a constant address")
}

impl Endpoints {
    pub fn discord() -> Self {
        Self {
            name: "Discord".into(),
            api: constant("https://discord.com/api/v9"),
            gateway: constant("wss://gateway.discord.gg/"),
            cdn: constant("https://cdn.discordapp.com/"),
            quirks: Quirks { official: true, bulk_subscriptions: true, cdn_resize: true, gif_search: true },
            remote_auth: Some(constant("wss://remote-auth-gateway.discord.gg/")),
        }
    }

    /// Finds the instance behind what the user typed: a host, `host:port` or a link.
    pub async fn discover(host_or_url: &str) -> Result<Self> {
        let candidates = candidates(host_or_url)?;
        let host = candidates[0].host_str().unwrap_or_default();
        if is_official(host) {
            return Ok(Self::discord());
        }
        let mut outcome = Error::NotCompatible;
        for origin in &candidates {
            let probe = Probe::new(origin)?;
            match probe.run(origin).await {
                Ok(found) => return Ok(found),
                // The last candidate is the most likely one: its failure is the one to show.
                Err(e) => outcome = e,
            }
        }
        Err(outcome)
    }

    pub fn cdn(&self) -> Cdn {
        Cdn::new(self)
    }

    /// Who receives the password and the token: the host of the API and its port.
    /// To show next to the name, which the server chooses.
    pub fn address(&self) -> String {
        host_and_port(&self.api)
    }

    /// Whether the system has a proxy for this instance. The sound of a call does not follow it,
    /// except through the tunnel of our own server: on Discord, to be said before joining.
    pub fn is_behind_proxy(&self) -> bool {
        crate::tls::is_behind_proxy(&self.gateway)
    }

    /// The WebSocket of a call, from the endpoint a server just gave, without a scheme. `None` when
    /// it is not of this instance: the token of the call must not go there.
    pub(crate) fn voice(&self, endpoint: &str) -> Option<Url> {
        let scheme = if self.quirks.official || is_encrypted(&self.gateway) { "wss" } else { "ws" };
        let mut url = Url::parse(&format!("{scheme}://{endpoint}")).ok()?;
        let host = url.host()?;
        let ours = match host {
            Host::Domain(name) if self.quirks.official => is_under(name, "discord.media"),
            _ if self.quirks.official => false,
            host => Some(&host) == self.gateway.host().as_ref() || Some(&host) == self.api.host().as_ref(),
        };
        if !ours || !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        url.set_fragment(None);
        url.set_query(Some(&format!("v={}", turbocord_model::voice::VERSION)));
        Some(url)
    }

    /// The full address of an API path, which must already be percent-encoded.
    pub(crate) fn url(&self, path: &str, query: &[(&str, String)]) -> Result<Url> {
        let mut url = self.api.clone();
        let full = format!("{}{path}", self.api.path().trim_end_matches('/'));
        url.set_path(&full);
        // Dot segments would silently designate another resource.
        if url.path() != full {
            return Err(Error::InvalidAddress);
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        Ok(url)
    }
}

fn host_and_port(url: &Url) -> String {
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    format!("{}{port}", url.host_str().unwrap_or_default())
}

fn is_official(host: &str) -> bool {
    ["discord.com", "discordapp.com", "discord.gg"].iter().any(|d| host == *d || is_under(host, d))
}

fn is_under(host: &str, parent: &str) -> bool {
    host.strip_suffix(parent).is_some_and(|rest| rest.ends_with('.'))
}

/// Whether two addresses seem to belong to the same people. This is a guess without
/// the full list of the suffixes anyone can register under: it only has to stop a
/// server from naming the API of another one next to its own gateway.
fn are_related(a: &Url, b: &Url) -> bool {
    /// Where strangers are neighbours, most often to host something at home.
    const SHARED: [&str; 14] = [
        "duckdns.org",
        "ddns.net",
        "dynv6.net",
        "freeddns.org",
        "github.io",
        "hopto.org",
        "ngrok-free.app",
        "ngrok.io",
        "nip.io",
        "no-ip.org",
        "sslip.io",
        "trycloudflare.com",
        "workers.dev",
        "zapto.org",
    ];
    const CATEGORIES: [&str; 10] = ["ac", "co", "com", "edu", "gob", "gov", "ne", "net", "or", "org"];
    let (Some(Host::Domain(one)), Some(Host::Domain(other))) = (a.host(), b.host()) else {
        return a.host() == b.host();
    };
    if one == other || is_under(one, other) || is_under(other, one) {
        return true;
    }
    let common: Vec<_> = one.rsplit('.').zip(other.rsplit('.')).take_while(|(x, y)| x == y).map(|(x, _)| x).collect();
    match common[..] {
        [] | [_] => false,
        // Such as `co.uk`.
        [country, category] if country.len() == 2 && CATEGORIES.contains(&category) => false,
        [top, name] => !SHARED.contains(&format!("{name}.{top}").as_str()),
        _ => true,
    }
}

/// The name a server gives itself, fit to be shown. `None` when it is empty, or
/// would pass for official Discord: people would type their password there.
fn shown_name(raw: &str) -> Option<String> {
    // Marks of direction can write a name backwards, the others are invisible.
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let name: String = raw.chars().filter(|c| !hidden(*c)).collect::<String>().trim().chars().take(64).collect();
    let plain = |c: char| match c {
        '0' | 'о' | 'ο' => 'o',
        '1' | 'l' | '|' | 'і' | 'ı' | 'ι' => 'i',
        '5' | 'ѕ' => 's',
        'с' | 'ϲ' => 'c',
        'ԁ' => 'd',
        'г' => 'r',
        // Full width letters.
        '\u{ff41}'..='\u{ff5a}' => char::from_u32(c as u32 - 0xff41 + 0x61).unwrap_or(c),
        c => c,
    };
    let folded: String = name.to_lowercase().chars().map(plain).filter(|c| c.is_alphanumeric()).collect();
    let forged = ["discord", "discordapp", "discordcom"].contains(&folded.as_str());
    (!name.is_empty() && !forged).then_some(name)
}

/// The origins to try, best first.
fn candidates(input: &str) -> Result<Vec<Url>> {
    let input = input.trim();
    let origin = |text: &str| -> Result<Url> {
        let mut url = Url::parse(text).map_err(|_| Error::InvalidAddress)?;
        let named = url.host_str().is_some_and(|h| !h.is_empty());
        if !named || !url.username().is_empty() || url.password().is_some() {
            return Err(Error::InvalidAddress);
        }
        url.set_path("/");
        url.set_query(None);
        url.set_fragment(None);
        Ok(url)
    };
    let Some((scheme, _)) = input.split_once("://") else {
        let secure = origin(&format!("https://{input}"))?;
        // Parsed again rather than patched: a port that is the default of one
        // scheme is dropped by the parser.
        return Ok(if is_local(&secure) { vec![secure, origin(&format!("http://{input}"))?] } else { vec![secure] });
    };
    let url = origin(input)?;
    match scheme.to_ascii_lowercase().as_str() {
        "https" => Ok(vec![url]),
        "http" if is_local(&url) => Ok(vec![url]),
        "http" => Err(Error::InsecureAddress),
        _ => Err(Error::InvalidAddress),
    }
}

/// Whether an address designates this computer or a private network, the only
/// places where doing without encryption is acceptable.
pub(crate) fn is_local(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(d)) => d == "localhost" || d.ends_with(".localhost"),
        Some(Host::Ipv4(ip)) => is_private(ip.into()),
        Some(Host::Ipv6(ip)) => is_private(ip.into()),
        None => false,
    }
}

fn is_private(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            // 100.64.0.0/10 is where mesh VPNs put their machines.
            let shared = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || shared
        }
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

pub(crate) fn is_encrypted(url: &Url) -> bool {
    matches!(url.scheme(), "https" | "wss")
}

struct Probe {
    http: Client,
    local: bool,
}

#[derive(Deserialize)]
struct Based {
    #[serde(rename = "baseUrl")]
    base_url: String,
}

impl Probe {
    fn new(origin: &Url) -> Result<Self> {
        let local = is_local(origin);
        let follow = Policy::custom(move |attempt| {
            let safe = is_encrypted(attempt.url()) || (local && is_local(attempt.url()));
            if safe && attempt.previous().len() <= 4 { attempt.follow() } else { attempt.stop() }
        });
        let http = tls::http(origin, tls::HTTP2)?.redirect(follow).timeout(Duration::from_secs(10));
        Ok(Self { http: http.build()?, local })
    }

    async fn run(&self, origin: &Url) -> Result<Endpoints> {
        #[derive(Deserialize)]
        struct WellKnown {
            api: Based,
            cdn: Based,
            gateway: Based,
        }
        #[derive(Deserialize)]
        struct Legacy {
            api: String,
        }

        // Current servers describe themselves here.
        let mut found = match self.get::<WellKnown>(origin, "/.well-known/spacebar/client").await? {
            Some(w) => self.assemble(origin, &w.api.base_url, &w.cdn.base_url, &w.gateway.base_url, true)?,
            None => {
                let api = match self.get::<Legacy>(origin, "/.well-known/spacebar").await? {
                    Some(legacy) => self.api(&legacy.api)?,
                    None => self.api(origin.as_str())?,
                };
                self.domains(origin, &api).await?
            }
        };

        #[derive(Deserialize)]
        struct Software {
            name: String,
        }
        #[derive(Deserialize)]
        struct General {
            #[serde(rename = "instanceName", default)]
            name: String,
            software: Option<Software>,
        }
        // Without it, only a name and smaller images are missing.
        let about = found.url("/policies/instance", &[])?;
        if let Ok(Some(general)) = self.fetch::<General>(about).await {
            if let Some(name) = shown_name(&general.name) {
                found.name = name;
            }
            found.quirks.cdn_resize = general.software.is_some_and(|s| s.name == "turbocord-server");
        }
        Ok(found)
    }

    async fn domains(&self, origin: &Url, api: &Url) -> Result<Endpoints> {
        let mut address = api.clone();
        address.set_path(&format!("{}/policies/instance/domains", api.path()));
        let domains: serde_json::Value = self.fetch(address).await?.ok_or(Error::NotCompatible)?;
        let field = |name: &str| domains.get(name).and_then(|v| v.as_str());
        let base = field("api").or_else(|| field("apiEndpoint")).unwrap_or(api.as_str());
        let (cdn, gateway) = field("cdn").zip(field("gateway")).ok_or(Error::NotCompatible)?;
        self.assemble(origin, base, cdn, gateway, false)
    }

    fn assemble(&self, origin: &Url, api: &str, cdn: &str, gateway: &str, current: bool) -> Result<Endpoints> {
        let mut gateway = self.accept(gateway)?;
        let scheme = if is_encrypted(&gateway) { "wss" } else { "ws" };
        gateway.set_scheme(scheme).map_err(|()| Error::NotCompatible)?;
        gateway.set_query(None);
        let api = self.api(api)?;
        // Both receive the token, which is only for the server that made it. Discord
        // has its own entry, with a warning and rules that would not apply here. The
        // CDN never receives any.
        let official = [&api, &gateway].into_iter().any(|u| u.host_str().is_some_and(is_official));
        if official || !are_related(&api, &gateway) {
            return Err(Error::NotCompatible);
        }
        Ok(Endpoints {
            name: host_and_port(origin),
            api,
            gateway,
            cdn: self.accept(cdn)?,
            quirks: Quirks { bulk_subscriptions: current, ..Quirks::default() },
            remote_auth: None,
        })
    }

    /// Servers write their API address with or without `/api`, a version and a slash.
    fn api(&self, raw: &str) -> Result<Url> {
        let mut url = self.accept(raw)?;
        let path = url.path().trim_end_matches('/');
        let path = match path.rsplit_once("/v") {
            Some((base, version)) if version.bytes().all(|b| b.is_ascii_digit()) => base,
            _ => path,
        };
        let path = path.strip_suffix("/api").unwrap_or(path).to_owned();
        url.set_path(&format!("{path}/api/v9"));
        Ok(url)
    }

    /// An address given by the server. A public one can neither downgrade to
    /// plain http nor send the token to the user's own network.
    fn accept(&self, raw: &str) -> Result<Url> {
        let url = Url::parse(raw).map_err(|_| Error::NotCompatible)?;
        let known = matches!(url.scheme(), "http" | "https" | "ws" | "wss");
        if !known || url.host_str().is_none_or(str::is_empty) {
            return Err(Error::NotCompatible);
        }
        if is_encrypted(&url) || (self.local && is_local(&url)) { Ok(url) } else { Err(Error::InsecureAddress) }
    }

    async fn get<T: DeserializeOwned>(&self, origin: &Url, path: &str) -> Result<Option<T>> {
        self.fetch(origin.join(path).map_err(|_| Error::InvalidAddress)?).await
    }

    /// `None` when the server answers something else than the document.
    async fn fetch<T: DeserializeOwned>(&self, url: Url) -> Result<Option<T>> {
        let response = self.http.get(url).send().await?;
        if !response.status().is_success() {
            return Ok(None);
        }
        let body = crate::rest::read_body(response, 256 * 1024).await?;
        Ok(serde_json::from_slice(&body).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(input: &str) -> Vec<String> {
        candidates(input).unwrap().iter().map(Url::to_string).collect()
    }

    #[test]
    fn what_people_type() {
        assert_eq!(texts("chat.example.com"), ["https://chat.example.com/"]);
        assert_eq!(texts(" chat.example.com:8443 "), ["https://chat.example.com:8443/"]);
        assert_eq!(texts("https://chat.example.com/channels/@me?x#y"), ["https://chat.example.com/"]);
        assert_eq!(texts("localhost:3001"), ["https://localhost:3001/", "http://localhost:3001/"]);
        assert_eq!(texts("192.168.1.4:443"), ["https://192.168.1.4/", "http://192.168.1.4:443/"]);
        assert_eq!(texts("http://[::1]:3001"), ["http://[::1]:3001/"]);
        for public in
            ["http://chat.example.com", "http://8.8.8.8", "http://localhost.example.com", "http://100.128.0.1"]
        {
            assert!(matches!(candidates(public), Err(Error::InsecureAddress)), "{public}");
        }
        for bad in ["", "ftp://x", "https://", "a b", "https://user:pw@example.com"] {
            assert!(matches!(candidates(bad), Err(Error::InvalidAddress)), "{bad}");
        }
    }

    #[test]
    fn the_token_of_a_call_stays_at_home() {
        let discord = Endpoints::discord();
        let address = |endpoints: &Endpoints, endpoint: &str| endpoints.voice(endpoint).map(|url| url.to_string());
        assert_eq!(address(&discord, "eu1.discord.media:443").unwrap(), "wss://eu1.discord.media/?v=8");
        assert_eq!(address(&discord, "eu1.discord.media:2053").unwrap(), "wss://eu1.discord.media:2053/?v=8");
        for elsewhere in [
            "discord.media",
            "discord.media.example.org",
            "evildiscord.media",
            "example.org/eu1.discord.media",
            "eu1.discord.media@example.org",
            "example.org#.discord.media",
            "me:pw@eu1.discord.media",
            "discord.com",
            "162.159.0.1",
            "",
            "//",
        ] {
            assert_eq!(address(&discord, elsewhere), None, "{elsewhere}");
        }

        let own = |gateway: &str| Endpoints {
            name: "ours".into(),
            api: constant("https://chat.example.org/api/v9"),
            gateway: constant(gateway),
            cdn: constant("https://chat.example.org"),
            quirks: Quirks::default(),
            remote_auth: None,
        };
        let secure = own("wss://gateway.example.org/");
        assert_eq!(address(&secure, "chat.example.org/voice").unwrap(), "wss://chat.example.org/voice?v=8");
        assert_eq!(address(&secure, "Gateway.example.org:443/voice?x").unwrap(), "wss://gateway.example.org/voice?v=8");
        for elsewhere in
            ["example.org", "other.example.org", "127.0.0.1", "eu1.discord.media", "wss://chat.example.org"]
        {
            assert_eq!(address(&secure, elsewhere), None, "{elsewhere}");
        }
        assert_eq!(
            address(&own("ws://127.0.0.1:3001/"), "127.0.0.1:3001/voice").unwrap(),
            "ws://127.0.0.1:3001/voice?v=8"
        );
        assert_eq!(address(&own("ws://[::1]:3001/"), "[::1]:3001/voice").unwrap(), "ws://[::1]:3001/voice?v=8");
    }

    #[test]
    fn api_addresses_are_normalized() {
        let probe = Probe::new(&constant("https://a.b")).unwrap();
        for raw in [
            "https://a.b",
            "https://a.b/",
            "https://a.b/api",
            "https://a.b/api/",
            "https://a.b/api/v9",
            "https://a.b/api/v10/",
        ] {
            assert_eq!(probe.api(raw).unwrap().as_str(), "https://a.b/api/v9", "{raw}");
        }
        assert_eq!(probe.api("https://a.b:443/chat/api/").unwrap().as_str(), "https://a.b/chat/api/v9");
        assert!(matches!(probe.accept("http://a.b"), Err(Error::InsecureAddress)));
        assert!(matches!(probe.accept("http://127.0.0.1:3001"), Err(Error::InsecureAddress)));
    }

    #[test]
    fn a_server_only_describes_itself() {
        let probe = Probe::new(&constant("https://chat.example.com")).unwrap();
        let origin = constant("https://chat.example.com");
        let describe = |api: &str, gateway: &str| probe.assemble(&origin, api, "https://cdn.other.net", gateway, true);
        for (api, gateway) in [
            ("https://chat.example.com", "wss://chat.example.com:8443"),
            ("https://example.com/api", "wss://gateway.example.com"),
            ("https://api.example.com", "wss://gateway.example.com"),
            ("https://api.chat.example.co.uk", "wss://gateway.chat.example.co.uk"),
            ("https://me.duckdns.org", "wss://gateway.me.duckdns.org"),
            ("https://198.51.100.1", "wss://198.51.100.1:3001"),
        ] {
            assert!(describe(api, gateway).is_ok(), "{api} {gateway}");
        }
        for (api, gateway) in [
            ("https://good.org", "wss://evil.example"),
            ("https://good.co.uk", "wss://evil.co.uk"),
            ("https://good.duckdns.org", "wss://evil.duckdns.org"),
            ("https://good.org", "wss://evilgood.org"),
            ("https://198.51.100.1", "wss://198.51.100.2"),
            ("https://discord.com/api", "wss://gateway.discord.gg"),
            ("https://discord.com/api", "wss://evil.example"),
        ] {
            assert!(matches!(describe(api, gateway), Err(Error::NotCompatible)), "{api} {gateway}");
        }
    }

    #[test]
    fn a_name_cannot_pass_for_discord() {
        for name in
            ["Discord", " dISC0RD ", "Dis\u{200b}cord", "D i s c o r d", "Discоrd", "discord.com", "", "\u{202e}"]
        {
            assert_eq!(shown_name(name), None, "{name}");
        }
        assert_eq!(shown_name(" Chez\u{202e} nous\n").as_deref(), Some("Chez nous"));
        assert_eq!(shown_name("Discordance").as_deref(), Some("Discordance"));
        let mut found = Endpoints::discord();
        found.api = constant("https://chat.example.com:8443/api/v9");
        assert_eq!(found.address(), "chat.example.com:8443");
    }

    #[test]
    fn paths_cannot_escape() {
        let e = Endpoints::discord();
        let url = e.url("/invites/a%2Fb", &[("q", "é&=".into())]).unwrap();
        assert_eq!(url.as_str(), "https://discord.com/api/v9/invites/a%2Fb?q=%C3%A9%26%3D");
        assert!(e.url("/invites/..", &[]).is_err());
        assert!(e.url("/invites/%2e%2e", &[]).is_err());
    }
}
