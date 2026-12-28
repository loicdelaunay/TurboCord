use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// A GitHub repository that publishes something: `owner/repo`. One repository can
/// publish several plugins, each one then being `owner/repo#plugin`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Repo {
    owner: String,
    name: String,
    plugin: Option<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("expected `owner/repo` or the address of a GitHub repository")]
pub struct InvalidRepo;

impl Repo {
    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The repository itself, whichever of its plugins this is.
    pub fn whole(self) -> Self {
        Self { plugin: None, ..self }
    }

    /// Whether both are in the same repository: GitHub ignores the case.
    pub fn is_beside(&self, other: &Self) -> bool {
        self.owner.eq_ignore_ascii_case(&other.owner) && self.name.eq_ignore_ascii_case(&other.name)
    }

    /// The page to show to the user.
    pub fn url(&self) -> String {
        format!("https://github.com/{}/{}", self.owner, self.name)
    }

    /// The name of a file of a release: `turbocord.json` or `<plugin>.turbocord.json`.
    pub(crate) fn file(&self, extension: &str) -> String {
        match &self.plugin {
            Some(plugin) => format!("{plugin}.turbocord.{extension}"),
            None => format!("turbocord.{extension}"),
        }
    }
}

impl FromStr for Repo {
    type Err = InvalidRepo;

    /// Accepts what people paste: `owner/repo`, with or without the address
    /// before it, `.git`, and whatever page of the repository after it.
    fn from_str(text: &str) -> Result<Self, InvalidRepo> {
        let text = text.trim();
        let (text, plugin) = match text.split_once('#') {
            Some((text, plugin)) => (text, Some(plugin)),
            None => (text, None),
        };
        let is_url = text.contains("://");
        let path = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(text);
        let path = path.strip_prefix("www.").unwrap_or(path);
        let (path, is_url) = match path.strip_prefix("github.com/") {
            Some(path) => (path, true),
            None if is_url => return Err(InvalidRepo),
            None => (path, false),
        };
        let mut parts = path.split(['/', '?']);
        let owner = parts.next().unwrap_or_default();
        let name = parts.next().unwrap_or_default();
        let name = name.strip_suffix(".git").unwrap_or(name);
        if !is_url && parts.next().is_some() {
            return Err(InvalidRepo);
        }

        let safe = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
        let owner_ok = (1..=39).contains(&owner.len()) && owner.bytes().all(safe) && !owner.starts_with('-');
        let name_ok = (1..=100).contains(&name.len())
            && name.bytes().all(|b| safe(b) || matches!(b, b'.' | b'_'))
            && !matches!(name, "." | "..");
        let plugin_ok = plugin.is_none_or(|p| (1..=64).contains(&p.len()) && p.bytes().all(safe));
        if !(owner_ok && name_ok && plugin_ok) {
            return Err(InvalidRepo);
        }
        Ok(Self { owner: owner.into(), name: name.into(), plugin: plugin.map(Into::into) })
    }
}

impl TryFrom<String> for Repo {
    type Error = InvalidRepo;
    fn try_from(text: String) -> Result<Self, InvalidRepo> {
        text.parse()
    }
}

impl From<Repo> for String {
    fn from(repo: Repo) -> Self {
        repo.to_string()
    }
}

impl fmt::Display for Repo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)?;
        match &self.plugin {
            Some(plugin) => write!(f, "#{plugin}"),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_what_people_paste() {
        for text in [
            "someone/my.plugin",
            "  someone/my.plugin ",
            "github.com/someone/my.plugin",
            "https://github.com/someone/my.plugin",
            "https://www.github.com/someone/my.plugin/",
            "https://github.com/someone/my.plugin.git",
            "https://github.com/someone/my.plugin/releases/tag/v1?x=1",
        ] {
            assert_eq!(text.parse::<Repo>().unwrap().to_string(), "someone/my.plugin", "{text}");
        }
        let repo: Repo = "someone/tools#dice".parse().unwrap();
        assert_eq!(
            (repo.to_string().as_str(), repo.file("json").as_str()),
            ("someone/tools#dice", "dice.turbocord.json")
        );
    }

    #[test]
    fn one_repository_has_many_spellings() {
        let repo = |text: &str| text.parse::<Repo>().unwrap();
        assert!(repo("Someone/Tools#dice").is_beside(&repo("someone/tools")));
        assert!(!repo("someone/tools").is_beside(&repo("someone/tools2")));
        assert_eq!(repo("someone/tools#dice").whole(), repo("someone/tools"));
    }

    #[test]
    fn refuses_everything_else() {
        for text in [
            "",
            "someone",
            "someone/",
            "/repo",
            "a/b/c",
            "a/..",
            "../x",
            "a b/c",
            "https://gitlab.com/a/b",
            "https://github.com.evil.org/a/b",
            "https://evil.org/github.com/a/b",
            "a/b#../x",
            "a/b#",
            "é/b",
        ] {
            assert_eq!(text.parse::<Repo>(), Err(InvalidRepo), "{text}");
        }
    }
}
