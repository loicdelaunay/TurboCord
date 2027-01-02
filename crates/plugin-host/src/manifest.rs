//! `plugin.toml`: what a plugin is, what it may do and what can be configured.

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt, str::FromStr};

/// Version of `wit/turbocord-plugin.wit` this host implements.
pub const HOST_API: Version = Version::new(0, 1, 0);

const MAX_SETTINGS: usize = 50;
const MAX_COMMANDS: usize = 20;
const MAX_TEXT_SETTING: u32 = 4000;

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("invalid plugin.toml: {0}")]
    Syntax(#[from] toml::de::Error),
    #[error("the plugin needs host API {wanted}, this application provides {HOST_API}")]
    Api { wanted: VersionReq },
    #[error("invalid manifest: {0}")]
    Invalid(String),
}

/// Text of the author, in English and optionally in French.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(from = "RawText")]
pub struct Text {
    pub en: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fr: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawText {
    Same(String),
    Translated { en: String, fr: Option<String> },
}

impl From<RawText> for Text {
    fn from(raw: RawText) -> Self {
        match raw {
            RawText::Same(en) => Self { en, fr: None },
            RawText::Translated { en, fr } => Self { en, fr },
        }
    }
}

impl Text {
    pub fn get(&self, language: &str) -> &str {
        self.fr.as_deref().filter(|_| language.starts_with("fr")).unwrap_or(&self.en)
    }
}

/// Something the user must agree to before a plugin is installed.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Permission {
    /// Receive new and edited messages.
    MessagesRead,
    /// Receive deleted messages and decide to leave them on screen.
    MessagesDeleted,
    /// Send a message, only as the reaction to a command typed by the user.
    MessagesSend,
    Typing,
    Presence,
    Storage,
    Notifications,
    Commands,
    /// Decorate channels, guilds, messages and members; know which is open.
    Decorations,
    /// Talk to one domain, or with `*.` to its subdomains.
    Http(String),
}

const NAMES: [(Permission, &str); 9] = [
    (Permission::MessagesRead, "messages.read"),
    (Permission::MessagesDeleted, "messages.deleted"),
    (Permission::MessagesSend, "messages.send"),
    (Permission::Typing, "typing"),
    (Permission::Presence, "presence"),
    (Permission::Storage, "storage"),
    (Permission::Notifications, "notifications"),
    (Permission::Commands, "commands"),
    (Permission::Decorations, "ui.decorations"),
];

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(domain) => write!(f, "http:{domain}"),
            other => f.write_str(NAMES.iter().find(|(p, _)| p == other).map_or("", |(_, name)| name)),
        }
    }
}

impl FromStr for Permission {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        if let Some(domain) = s.strip_prefix("http:") {
            check_domain(domain)?;
            return Ok(Self::Http(domain.into()));
        }
        NAMES.iter().find(|(_, name)| *name == s).map(|(p, _)| p.clone()).ok_or(format!("unknown permission `{s}`"))
    }
}

impl TryFrom<String> for Permission {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

impl From<Permission> for String {
    fn from(p: Permission) -> Self {
        p.to_string()
    }
}

#[cfg(feature = "runtime")]
impl Permission {
    /// Whether `Http` covers this host name.
    pub fn allows_host(&self, host: &str) -> bool {
        let Self::Http(domain) = self else { return false };
        match domain.strip_prefix("*.") {
            Some(parent) => host.strip_suffix(parent).is_some_and(|sub| sub.len() > 1 && sub.ends_with('.')),
            None => host == domain,
        }
    }

    pub(crate) fn bit(&self) -> u32 {
        1 << NAMES.iter().position(|(p, _)| p == self).unwrap_or(NAMES.len())
    }
}

fn check_domain(domain: &str) -> Result<(), String> {
    let name = domain.strip_prefix("*.").unwrap_or(domain);
    let labels: Vec<_> = name.split('.').collect();
    let valid = name.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        // Also excludes IP addresses.
        && labels.last().is_some_and(|l| l.bytes().any(|b| b.is_ascii_lowercase()))
        && !matches!(labels.last(), Some(&("localhost" | "local" | "internal" | "lan")));
    if !valid {
        return Err(format!("`{domain}` is not a public lower-case domain name"));
    }
    // A plugin that asks for a token in its settings must not become a client.
    const DISCORD: [&str; 6] =
        ["discord.com", "discordapp.com", "discordapp.net", "discord.gg", "discord.media", "discord.co"];
    if DISCORD.iter().any(|d| name == *d || name.strip_suffix(d).is_some_and(|sub| sub.ends_with('.'))) {
        return Err(format!("plugins may not talk to `{domain}`"));
    }
    Ok(())
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Number(i64),
    /// Also the selected value of a choice.
    Text(String),
}

#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub struct ChoiceOption {
    pub value: String,
    pub label: Text,
}

#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", rename_all_fields = "kebab-case")]
pub enum SettingKind {
    Bool {
        default: bool,
    },
    Choice {
        default: String,
        options: Vec<ChoiceOption>,
    },
    Number {
        default: i64,
        min: i64,
        max: i64,
        #[serde(default = "one")]
        step: i64,
    },
    Text {
        #[serde(default)]
        default: String,
        /// In characters.
        #[serde(default = "text_length")]
        max_length: u32,
    },
}

fn one() -> i64 {
    1
}

fn text_length() -> u32 {
    200
}

/// One row of the settings page the application draws for the plugin.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub struct Setting {
    pub key: String,
    pub label: Text,
    pub help: Option<Text>,
    #[serde(flatten)]
    pub kind: SettingKind,
}

impl Setting {
    pub fn default_value(&self) -> Value {
        match &self.kind {
            SettingKind::Bool { default } => Value::Bool(*default),
            SettingKind::Number { default, .. } => Value::Number(*default),
            SettingKind::Choice { default, .. } | SettingKind::Text { default, .. } => Value::Text(default.clone()),
        }
    }

    pub fn accepts(&self, value: &Value) -> bool {
        match (&self.kind, value) {
            (SettingKind::Bool { .. }, Value::Bool(_)) => true,
            (SettingKind::Number { min, max, .. }, Value::Number(n)) => (min..=max).contains(&n),
            (SettingKind::Choice { options, .. }, Value::Text(v)) => options.iter().any(|o| o.value == *v),
            (SettingKind::Text { max_length, .. }, Value::Text(v)) => v.chars().count() <= *max_length as usize,
            _ => false,
        }
    }
}

/// A slash command, handled on this device only.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub struct Command {
    pub name: String,
    pub description: Text,
    /// Shown as a placeholder for what follows the name.
    pub arguments: Option<Text>,
}

#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: Text,
    pub version: Version,
    #[serde(default)]
    pub authors: Vec<String>,
    pub description: Text,
    /// Host API the plugin was written for, such as `0.1`.
    pub api: VersionReq,
    /// `owner/repo` on GitHub, or `owner/repo#name` when it publishes several plugins.
    pub repo: Option<String>,
    #[serde(default)]
    pub permissions: BTreeSet<Permission>,
    #[serde(default)]
    pub settings: Vec<Setting>,
    #[serde(default)]
    pub commands: Vec<Command>,
}

impl Manifest {
    pub fn parse(source: &str) -> Result<Self, ManifestError> {
        let manifest: Self = toml::from_str(source)?;
        manifest.check().map_err(ManifestError::Invalid)?;
        if !manifest.api.matches(&HOST_API) {
            return Err(ManifestError::Api { wanted: manifest.api });
        }
        Ok(manifest)
    }

    pub fn setting(&self, key: &str) -> Option<&Setting> {
        self.settings.iter().find(|s| s.key == key)
    }

    fn check(&self) -> Result<(), String> {
        let require = |ok: bool, message: &dyn Fn() -> String| if ok { Ok(()) } else { Err(message()) };
        // The identifier names a directory: nothing but `a-z0-9-` may get there.
        require(is_name(&self.id, 3, 64), &|| "`id` must be 3 to 64 characters among a-z, 0-9 and -".into())?;
        require(self.settings.len() <= MAX_SETTINGS, &|| format!("more than {MAX_SETTINGS} settings"))?;
        require(self.commands.len() <= MAX_COMMANDS, &|| format!("more than {MAX_COMMANDS} commands"))?;
        if let Some(repo) = &self.repo {
            require(is_repo(repo), &|| format!("`{repo}` is not `owner/repo` or `owner/repo#name`"))?;
        }
        for (i, setting) in self.settings.iter().enumerate() {
            let key = &setting.key;
            require(is_name(key, 1, 64), &|| format!("invalid setting key `{key}`"))?;
            require(!self.settings[..i].iter().any(|s| s.key == *key), &|| format!("duplicate setting `{key}`"))?;
            require(setting.accepts(&setting.default_value()), &|| format!("`{key}`: default value out of range"))?;
            let bounds = match setting.kind {
                SettingKind::Number { step, .. } => step > 0,
                SettingKind::Text { max_length, .. } => max_length <= MAX_TEXT_SETTING,
                _ => true,
            };
            require(bounds, &|| format!("`{key}`: invalid step or max-length"))?;
        }
        for (i, command) in self.commands.iter().enumerate() {
            let name = &command.name;
            require(is_name(name, 1, 32), &|| format!("invalid command name `{name}`"))?;
            require(!self.commands[..i].iter().any(|c| c.name == *name), &|| format!("duplicate command `{name}`"))?;
        }
        let commands = self.permissions.contains(&Permission::Commands);
        require(self.commands.is_empty() || commands, &|| "commands need the `commands` permission".into())?;
        // Without a command nothing can ever authorize a message.
        let sends = self.permissions.contains(&Permission::MessagesSend);
        require(!sends || commands, &|| "`messages.send` is only usable from a command".into())
    }
}

fn is_name(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

fn is_repo(s: &str) -> bool {
    let (s, plugin) = s.split_once('#').unwrap_or((s, "plugin"));
    let part = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && !p.starts_with('.')
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    is_name(plugin, 1, 64) && s.split_once('/').is_some_and(|(owner, name)| part(owner) && part(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"
id = "sample"
name = "Sample"
version = "1.2.3"
description = { en = "A sample", fr = "Un exemple" }
api = "0.1"
repo = "someone/sample"
permissions = ["typing", "commands", "http:api.example.com", "http:*.example.org"]

[[settings]]
key = "max"
type = "number"
default = 3
min = 1
max = 5
label = { en = "Maximum", fr = "Maximum" }

[[settings]]
key = "mode"
type = "choice"
default = "a"
label = "Mode"
options = [{ value = "a", label = "A" }, { value = "b", label = "B" }]

[[commands]]
name = "hello"
description = "Says hello"
"#;

    #[test]
    fn full_manifest() {
        let m = Manifest::parse(FULL).unwrap();
        assert_eq!(m.description.get("fr-FR"), "Un exemple");
        assert_eq!((m.name.get("fr"), m.description.get("de")), ("Sample", "A sample"));
        let max = m.setting("max").unwrap();
        assert_eq!(max.default_value(), Value::Number(3));
        assert!(max.accepts(&Value::Number(5)) && !max.accepts(&Value::Number(6)) && !max.accepts(&Value::Bool(true)));
        let mode = m.setting("mode").unwrap();
        assert!(mode.accepts(&Value::Text("b".into())) && !mode.accepts(&Value::Text("c".into())));
    }

    #[test]
    fn rejects_unsafe_or_inconsistent_manifests() {
        for (from, to) in [
            ("id = \"sample\"", "id = \"../../etc\""),
            ("api = \"0.1\"", "api = \"0.2\""),
            ("\"typing\"", "\"everything\""),
            ("api.example.com", "discord.com"),
            ("api.example.com", "cdn.discordapp.com"),
            ("api.example.com", "127.0.0.1"),
            ("api.example.com", "localhost"),
            ("api.example.com", "*.com"),
            ("\"commands\", ", ""),
            ("\"commands\"", "\"messages.send\""),
            ("default = 3", "default = 9"),
            ("name = \"hello\"", "name = \"Hello World\""),
            ("someone/sample", "https://github.com/someone/sample"),
        ] {
            assert!(FULL.contains(from));
            assert!(Manifest::parse(&FULL.replacen(from, to, 1)).is_err(), "{to} was accepted");
        }
    }

    #[test]
    fn permissions_round_trip_and_match_hosts() {
        for name in ["messages.read", "ui.decorations", "http:*.example.org"] {
            assert_eq!(name.parse::<Permission>().unwrap().to_string(), name);
        }
        let exact = Permission::Http("example.org".into());
        let sub = Permission::Http("*.example.org".into());
        assert!(exact.allows_host("example.org") && !exact.allows_host("a.example.org"));
        assert!(sub.allows_host("a.example.org") && !sub.allows_host("example.org"));
        assert!(!sub.allows_host("badexample.org") && !sub.allows_host(".example.org"));
    }

    #[test]
    fn the_guide_shows_valid_manifests() {
        let guides = [
            (include_str!("../../../docs/CREATE_EXTENSION.md"), "watched-words"),
            (include_str!("../../../docs/fr/CREATE_EXTENSION.md"), "mots-reperes"),
        ];
        for (guide, id) in guides {
            let shown = guide.split("```toml\n").nth(1).and_then(|b| b.split("```").next()).unwrap();
            assert_eq!(Manifest::parse(shown).unwrap().id, id);
        }
    }

    /// The catalogue repeats what the manifests say.
    #[test]
    fn catalogue_matches_the_extensions() {
        let index: serde_json::Value = serde_json::from_str(include_str!("../../../registry/index.json")).unwrap();
        let sources = [include_str!("../../../extensions/typing-everywhere/plugin.toml")];
        assert_eq!(index["plugins"].as_array().unwrap().len(), sources.len());
        for (entry, source) in index["plugins"].as_array().unwrap().iter().zip(sources) {
            let manifest = Manifest::parse(source).unwrap();
            assert_eq!(entry["id"], manifest.id);
            assert_eq!(entry["repo"], manifest.repo.unwrap());
            assert_eq!(serde_json::from_value::<Text>(entry["name"].clone()).unwrap(), manifest.name);
            assert_eq!(serde_json::from_value::<Text>(entry["description"].clone()).unwrap(), manifest.description);
        }
        // Examples, which nobody installs.
        Manifest::parse(include_str!("../../../extensions/deleted-messages/plugin.toml")).unwrap();
        Manifest::parse(include_str!("../../../extensions/template/plugin.toml")).unwrap();
    }
}
