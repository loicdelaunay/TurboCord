//! `turbocord-server.toml`, overridden by `TURBOCORD_*` environment variables.

use anyhow::{Context, Result, bail};
use ipnet::IpNet;
use serde::Deserialize;
use std::{
    net::{IpAddr, Ipv6Addr, SocketAddr},
    path::{Path, PathBuf},
};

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
