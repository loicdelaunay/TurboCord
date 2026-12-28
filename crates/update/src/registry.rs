use crate::{Error, Fetcher, PublicKey, Repo, Result};
use serde::Deserialize;

const PATH: &str = "registry/index.json";
const MAX_INDEX: usize = 1 << 20;
const MAX_ENTRIES: usize = 2000;

/// The catalogue: plugins the user can install without knowing where they live.
/// Being listed is a suggestion, not a guarantee: installation still asks for the
/// permissions, and updates still need the plugin's own signature.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    pub plugins: Vec<RegistryEntry>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RegistryEntry {
    pub id: String,
    pub repo: Repo,
    pub name: Text,
    pub description: Text,
    #[serde(default)]
    pub author: Option<String>,
    /// The key known by the catalogue, so that the first install does not have to
    /// believe the repository alone.
    #[serde(default)]
    pub key: Option<PublicKey>,
}

/// `"text"` or `{ "en": "text", "fr": "texte" }`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "RawText")]
pub struct Text {
    pub en: String,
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

impl Registry {
    fn parse(text: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Index {
            schema: u32,
            plugins: Vec<serde_json::Value>,
        }
        let index: Index = serde_json::from_str(text).map_err(|e| Error::Manifest(e.to_string()))?;
        if index.schema != crate::SCHEMA {
            return Err(Error::Schema(index.schema));
        }
        // One bad entry must not hide the others.
        let entry = |value| match serde_json::from_value(value) {
            Ok(entry) => Some(entry),
            Err(error) => {
                tracing::warn!(%error, "ignoring an invalid entry of the plugin catalogue");
                None
            }
        };
        Ok(Self { plugins: index.plugins.into_iter().take(MAX_ENTRIES).filter_map(entry).collect() })
    }
}

impl Fetcher {
    /// Reads `registry/index.json` on the default branch of `repo`.
    pub async fn registry(&self, repo: &Repo) -> Result<Registry> {
        Registry::parse(&self.raw_file(repo, PATH, MAX_INDEX).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_entries_are_skipped() {
        let registry = Registry::parse(
            r#"{ "schema": 1, "plugins": [
                { "id": "dice", "repo": "a/dice", "name": "Dice", "description": { "en": "Rolls", "fr": "Lance" } },
                { "id": "evil", "repo": "https://evil.org/x", "name": "x", "description": "x" },
                { "id": "key", "repo": "a/b", "name": "x", "description": "x", "key": "nonsense" }
            ] }"#,
        )
        .unwrap();
        assert_eq!(registry.plugins.len(), 1);
        let dice = &registry.plugins[0];
        assert_eq!(
            (dice.name.get("fr"), dice.description.get("fr-CA"), dice.description.get("de")),
            ("Dice", "Lance", "Rolls")
        );
        assert!(matches!(Registry::parse(r#"{ "schema": 9, "plugins": [] }"#), Err(Error::Schema(9))));
        assert!(Registry::parse("[]").is_err());
    }

    #[test]
    fn the_guide_shows_valid_lists() {
        let guides =
            [include_str!("../../../docs/CREATE_EXTENSION.md"), include_str!("../../../docs/fr/CREATE_EXTENSION.md")];
        for guide in guides {
            let shown = guide.split("```json\n").nth(1).and_then(|b| b.split("```").next()).unwrap();
            assert_eq!(Registry::parse(shown).unwrap().plugins.len(), 1);
        }
    }

    /// The catalogue shipped with this repository, once it exists.
    #[test]
    fn our_catalogue_is_valid() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../registry/index.json");
        let Ok(text) = std::fs::read_to_string(path) else { return };
        let listed = serde_json::from_str::<serde_json::Value>(&text).unwrap()["plugins"].as_array().unwrap().len();
        assert_eq!(Registry::parse(&text).unwrap().plugins.len(), listed);
    }
}
