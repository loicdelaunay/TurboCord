//! `turbocord-server.toml`, overridden by `TURBOCORD_*` environment variables.

use anyhow::{Context, Result, bail};
use ipnet::IpNet;
use serde::Deserialize;
use std::{
    net::{IpAddr, Ipv6Addr, SocketAddr},
    path::{Path, PathBuf},
};
use turbocord_model::gateway::VideoLimits;

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Shown by clients.
    pub name: String,
    pub data_dir: PathBuf,
    /// Public DNS name. With `tls = "auto"`, a certificate is requested for it.
    pub domain: Option<String>,
    pub tls: Tls,
    /// Defaults to every address on port 443 with automatic HTTPS, to loopback otherwise.
    pub bind: Option<SocketAddr>,
    /// Where plain HTTP is redirected to HTTPS from. Only with automatic HTTPS.
    pub redirect_bind: Option<SocketAddr>,
    /// How clients reach the server, when that cannot be told from the rest.
    pub public_url: Option<String>,
    /// Accept passwords and messages in clear text over a network.
    pub allow_plain_http: bool,
    /// Reverse proxies whose `X-Forwarded-For` is believed.
    pub trusted_proxies: Vec<IpNet>,
    pub acme: Acme,
    pub registration: Registration,
    pub limits: Limits,
    pub voice: Voice,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tls {
    Auto,
    Off,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Acme {
    /// Told to the certificate authority, which writes to it when something is wrong.
    pub email: Option<String>,
    /// Directory of the certificate authority; Let's Encrypt unless set.
    pub directory: Option<String>,
    /// Certificates (PEM) that prove the identity of a private authority.
    pub ca_file: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Registration {
    /// Whether an invitation to a guild is also enough to create an account.
    pub guild_invites: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub file_mb: u64,
    pub user_storage_mb: u64,
    pub total_storage_mb: u64,
    pub guilds_per_user: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Voice {
    pub enabled: bool,
    /// UDP. 443 unless set, or that of HTTP on a server for this machine only.
    pub port: Option<u16>,
    /// Where the packets of clients go, by name or by number. The address of the server unless set.
    pub address: Option<String>,
    /// In a voice channel at the same time, on the whole server.
    pub people: u32,
    pub people_per_channel: u32,
    /// How long a private call rings at someone who does not answer.
    pub ring_seconds: u32,
    /// Everything that calls may send. Video stops before sound does.
    pub total_mbps: u32,
    /// Screens shared at the same time, on the whole server and in one channel. 0 for none.
    pub streams: u32,
    pub streams_per_channel: u32,
    /// The best video that anyone may send, a screen or a camera.
    pub video_width: u32,
    pub video_height: u32,
    pub video_framerate: u32,
    pub video_kbps: u32,
}

impl Voice {
    /// As clients are told.
    pub fn video_limits(&self) -> VideoLimits {
        VideoLimits {
            width: self.video_width,
            height: self.video_height,
            framerate: self.video_framerate,
            bitrate: self.video_kbps.saturating_mul(1000),
        }
    }
}

impl Default for Voice {
    fn default() -> Self {
        let video = VideoLimits::default();
        Self {
            enabled: true,
            port: None,
            address: None,
            people: 100,
            people_per_channel: 25,
            ring_seconds: 30,
            total_mbps: 80,
            streams: 10,
            streams_per_channel: 3,
            video_width: video.width,
            video_height: video.height,
            video_framerate: video.framerate,
            video_kbps: video.bitrate / 1000,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            name: "TurboCord".into(),
            data_dir: "data".into(),
            domain: None,
            tls: Tls::Auto,
            bind: None,
            redirect_bind: None,
            public_url: None,
            allow_plain_http: false,
            trusted_proxies: Vec::new(),
            acme: Acme::default(),
            registration: Registration::default(),
            limits: Limits::default(),
            voice: Voice::default(),
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self { file_mb: 25, user_storage_mb: 2_000, total_storage_mb: 20_000, guilds_per_user: 20 }
    }
}

/// The addresses clients are given.
#[derive(Clone, Debug)]
pub struct Urls {
    /// Scheme and authority, without a trailing slash.
    pub http: String,
    pub ws: String,
}

impl Config {
    /// Reads `path`, which may only be missing when it was not asked for explicitly.
    pub fn load(path: &Path, required: bool) -> Result<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !required => String::new(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        // This one tells where the file is, it is not a setting.
        let env = std::env::vars().filter(|(k, _)| k != "TURBOCORD_CONFIG");
        Self::parse(&text, env).with_context(|| format!("invalid configuration ({})", path.display()))
    }

    /// `TURBOCORD_LIMITS__FILE_MB=50` sets `file_mb` in `[limits]`.
    fn parse(text: &str, env: impl Iterator<Item = (String, String)>) -> Result<Self> {
        let mut table: toml::Table = text.parse()?;
        for (key, value) in env {
            // Compose files define variables even when they are left empty.
            let Some(key) = key.strip_prefix("TURBOCORD_").filter(|_| !value.is_empty()) else { continue };
            let key = key.to_ascii_lowercase();
            let mut target = &mut table;
            let mut parts = key.split("__").peekable();
            while let Some(part) = parts.next() {
                if parts.peek().is_none() {
                    // Anything that is not a TOML value is a string without its quotes.
                    let parsed = format!("v = {value}").parse::<toml::Table>().ok().and_then(|mut t| t.remove("v"));
                    target.insert(part.into(), parsed.unwrap_or(toml::Value::String(value)));
                    break;
                }
                target = target
                    .entry(part)
                    .or_insert_with(|| toml::Table::new().into())
                    .as_table_mut()
                    .with_context(|| format!("TURBOCORD_{}: not a section", key.to_uppercase()))?;
            }
        }
        let config: Self = table.try_into()?;
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> Result<()> {
        if let Some(d) = &self.domain
            && (d.is_empty() || !d.contains('.') || !d.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b)))
        {
            bail!("domain must be a bare DNS name such as chat.example.org, not {d:?}");
        }
        let bind = self.bind_address();
        // A trusted proxy ends HTTPS in front of a loopback address only: anything
        // wider is reachable without it.
        if !self.automatic_https() && !bind.ip().to_canonical().is_loopback() && !self.allow_plain_http {
            bail!(
                "refusing to serve unencrypted HTTP on {bind}: set `domain` for automatic HTTPS, bind to 127.0.0.1 \
                 behind a reverse proxy, or set `allow_plain_http = true` if this network is trusted"
            );
        }
        if self.public_url.is_none() && self.domain.is_none() && bind.ip().is_unspecified() {
            bail!("set `domain` or `public_url`: clients must be told how to reach {bind}");
        }
        if let Some(url) = &self.public_url
            && !url.strip_prefix("https://").or(url.strip_prefix("http://")).is_some_and(|rest| !rest.is_empty())
        {
            bail!("public_url must start with https:// or http://");
        }
        if self.voice.address.as_ref().is_some_and(|a| a.is_empty() || a.contains(['/', ' ', '['])) {
            bail!("voice.address must be a bare address or DNS name, without a port");
        }
        if !(1..=99).contains(&self.voice.people_per_channel) {
            bail!("voice.people_per_channel must be between 1 and 99");
        }
        if !(1..=120).contains(&self.voice.ring_seconds) {
            bail!("voice.ring_seconds must be between 1 and 120");
        }
        let video = &self.voice;
        if !(160..=3840).contains(&video.video_width)
            || !(90..=2160).contains(&video.video_height)
            || !(1..=60).contains(&video.video_framerate)
            || !(100..=20_000).contains(&video.video_kbps)
        {
            bail!(
                "in [voice], video goes from 160 x 90 to 3840 x 2160, from 1 to 60 pictures a second \
                 (`video_framerate`), and from 100 to 20000 `video_kbps`"
            );
        }
        Ok(())
    }

    pub fn automatic_https(&self) -> bool {
        self.tls == Tls::Auto && self.domain.is_some()
    }

    pub fn bind_address(&self) -> SocketAddr {
        self.bind.unwrap_or_else(|| {
            if self.automatic_https() {
                (Ipv6Addr::UNSPECIFIED, 443).into()
            } else {
                (IpAddr::from([127, 0, 0, 1]), 3080).into()
            }
        })
    }

    /// `local` is the address actually bound, once the port is known.
    pub fn urls(&self, local: SocketAddr) -> Urls {
        let http = match (&self.public_url, &self.domain) {
            (Some(url), _) => url.trim_end_matches('/').to_owned(),
            (None, Some(domain)) if self.automatic_https() && local.port() != 443 => {
                format!("https://{domain}:{}", local.port())
            }
            (None, Some(domain)) => format!("https://{domain}"),
            (None, None) => format!("http://{local}"),
        };
        Urls { ws: http.replacen("http", "ws", 1), http }
    }

    /// Where calls listen. A reverse proxy only passes HTTPS on: behind one they still come
    /// straight to this machine, from everywhere.
    pub fn voice_bind_address(&self, http: SocketAddr) -> SocketAddr {
        let public = self.domain.is_some() || self.public_url.is_some();
        let ip = if public && http.ip().is_loopback() { Ipv6Addr::UNSPECIFIED.into() } else { http.ip() };
        (ip, self.voice.port.unwrap_or(if public { 443 } else { http.port() })).into()
    }

    /// The name or address that leads the packets of calls here.
    pub fn voice_host(&self, urls: &Urls) -> String {
        if let Some(address) = &self.voice.address {
            return address.clone();
        }
        let authority = urls.http.split("://").nth(1).unwrap_or_default().split('/').next().unwrap_or_default();
        match authority.strip_prefix('[').and_then(|a| a.split_once(']')) {
            Some((v6, _)) => v6.to_owned(),
            None => authority.split(':').next().unwrap_or_default().to_owned(),
        }
    }

    pub fn database(&self) -> PathBuf {
        self.data_dir.join("turbocord.db")
    }

    pub fn files(&self) -> PathBuf {
        self.data_dir.join("files")
    }

    pub fn cache(&self) -> PathBuf {
        self.data_dir.join("cache")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str, env: &[(&str, &str)]) -> Result<Config> {
        Config::parse(text, env.iter().map(|(k, v)| (k.to_string(), v.to_string())))
    }

    #[test]
    fn defaults_stay_on_this_machine() {
        let c = parse("", &[]).unwrap();
        assert!(c.bind_address().ip().is_loopback());
        assert_eq!(c.urls("127.0.0.1:5000".parse().unwrap()).ws, "ws://127.0.0.1:5000");
    }

    #[test]
    fn a_domain_turns_https_on() {
        let c = parse("domain = 'chat.example.org'", &[]).unwrap();
        assert!(c.automatic_https());
        assert_eq!(c.bind_address().port(), 443);
        assert_eq!(c.urls(c.bind_address()).http, "https://chat.example.org");
        // Behind a proxy, clients still use the domain.
        let c = parse("domain = 'chat.example.org'\ntls = 'off'", &[]).unwrap();
        assert!(c.bind_address().ip().is_loopback());
        assert_eq!(c.urls(c.bind_address()).ws, "wss://chat.example.org");
    }

    #[test]
    fn plain_http_on_a_network_must_be_asked_for() {
        let public = "bind = '0.0.0.0:80'\npublic_url = 'http://192.168.1.2'";
        assert!(parse(public, &[]).is_err());
        assert!(parse(public, &[("TURBOCORD_ALLOW_PLAIN_HTTP", "true")]).is_ok());
        assert!(parse("bind = '0.0.0.0:80'\nallow_plain_http = true", &[]).is_err(), "no public address known");
    }

    /// As written in docs/SELF_HOSTING.md.
    #[test]
    fn a_container_behind_a_proxy() {
        let env = [
            ("TURBOCORD_DOMAIN", "chat.example.org"),
            ("TURBOCORD_TLS", "off"),
            ("TURBOCORD_BIND", "0.0.0.0:3080"),
            ("TURBOCORD_ALLOW_PLAIN_HTTP", "true"),
            ("TURBOCORD_TRUSTED_PROXIES", "[\"172.16.0.0/12\"]"),
        ];
        let c = parse("", &env).unwrap();
        assert!(!c.automatic_https() && c.bind_address().ip().is_unspecified());
        assert_eq!(c.trusted_proxies.len(), 1);
    }

    #[test]
    fn calls_are_reached_without_the_proxy() {
        let at = |text: &str, http: &str| {
            let c = parse(text, &[]).unwrap();
            let http = http.parse().unwrap();
            (c.voice_bind_address(http).to_string(), c.voice_host(&c.urls(http)))
        };
        let expected = |bind: &str, host: &str| (bind.to_owned(), host.to_owned());
        assert_eq!(at("", "127.0.0.1:3080"), expected("127.0.0.1:3080", "127.0.0.1"));
        let domain = "domain = 'chat.example.org'";
        assert_eq!(at(domain, "[::]:443"), expected("[::]:443", "chat.example.org"));
        let proxied = format!("{domain}\ntls = 'off'\n[voice]\nport = 50000\naddress = '203.0.113.7'");
        assert_eq!(at(&proxied, "127.0.0.1:3080"), expected("[::]:50000", "203.0.113.7"));
        let home = "public_url = 'http://192.168.1.2:3080'\nbind = '0.0.0.0:3080'\nallow_plain_http = true";
        assert_eq!(at(home, "0.0.0.0:3080"), expected("0.0.0.0:443", "192.168.1.2"));
        assert_eq!(at("public_url = 'http://[fd00::1]:80/'", "127.0.0.1:80").1, "fd00::1");
        assert!(parse("[voice]\naddress = '203.0.113.7:443/'", &[]).is_err());
        assert!(parse("[voice]\npeople_per_channel = 0", &[]).is_err());
        assert!(parse("[voice]\nring_seconds = 0", &[]).is_err());
        assert!(!parse("", &[("TURBOCORD_VOICE__ENABLED", "false")]).unwrap().voice.enabled);
    }

    #[test]
    fn videos_have_limits_that_make_sense() {
        assert_eq!(parse("", &[]).unwrap().voice.video_limits(), VideoLimits::default());
        let small = "[voice]\nvideo_width = 1280\nvideo_height = 720\nvideo_framerate = 15\nvideo_kbps = 1500";
        let limits = VideoLimits { width: 1280, height: 720, framerate: 15, bitrate: 1_500_000 };
        assert_eq!(parse(small, &[]).unwrap().voice.video_limits(), limits);
        assert_eq!(parse("[voice]\nstreams = 0", &[]).unwrap().voice.streams, 0);
        for bad in
            ["video_width = 0", "video_height = 5000", "video_framerate = 0", "video_kbps = 0", "video_kbps = 90000"]
        {
            assert!(parse(&format!("[voice]\n{bad}"), &[]).is_err(), "{bad}");
        }
    }

    /// Every setting of the example is known, and says what is used without it.
    #[test]
    fn the_example_is_right() {
        let example = parse(include_str!("../../../deploy/turbocord-server.example.toml"), &[]).unwrap();
        assert_eq!(
            format!("{:?}", example.voice),
            format!("{:?}", Voice { port: example.voice.port, ..Voice::default() })
        );
    }

    #[test]
    fn environment_overrides_the_file() {
        let env = [
            ("TURBOCORD_LIMITS__FILE_MB", "7"),
            ("TURBOCORD_NAME", "Chez nous"),
            ("OTHER", "x"),
            ("TURBOCORD_DOMAIN", ""),
        ];
        let c = parse("name = 'a'\n[limits]\nfile_mb = 1\nguilds_per_user = 3", &env).unwrap();
        assert_eq!((c.name.as_str(), c.limits.file_mb, c.limits.guilds_per_user), ("Chez nous", 7, 3));
        assert!(parse("nmae = 'typo'", &[]).is_err());
    }
}
