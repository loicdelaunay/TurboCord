//! The packs: what can be downloaded, and what is on the disk.
//!
//! The files themselves are a matter of `turbocord-packs`.

use crate::Language;
use reqwest::Client;
use std::{io, path::PathBuf, sync::LazyLock};
pub(crate) use turbocord_packs::File;
use turbocord_packs::Store;
pub use turbocord_packs::{Error, State};

/// Where Mozilla publishes its models.
const PUBLISHER: &str = "https://storage.googleapis.com/moz-fx-translations-data--303e-prod-translations-data";
/// Of the models.
pub const LICENCE: &str = "MPL-2.0";
/// What translates in one direction.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Model {
    pub weights: File,
    pub source: File,
    pub target: File,
}

struct Pack {
    language: Language,
    to_english: Model,
    from_english: Model,
}

impl Pack {
    /// Each file once: both directions, or both ends of one, often share their vocabulary.
    fn files(&self) -> Vec<File> {
        let mut files: Vec<File> = Vec::new();
        for model in [&self.to_english, &self.from_english] {
            for file in [model.weights, model.source, model.target] {
                if !files.iter().any(|f| f.sha256 == file.sha256) {
                    files.push(file);
                }
            }
        }
        files
    }
}

/// Written by `scripts/packs.py`.
static PACKS: LazyLock<Vec<Pack>> = LazyLock::new(|| read_list(include_str!("../packs.tsv")));

fn read_list(list: &'static str) -> Vec<Pack> {
    let lines: Vec<Vec<&str>> = list.lines().map(|l| l.split('\t').collect()).collect();
    let mut codes: Vec<_> = lines.iter().map(|l| l[0]).collect();
    codes.dedup();
    let file = |language, direction, role| {
        let line = lines.iter().find(|l| l[..3] == [language, direction, role]).expect("a complete list");
        let number = |i: usize| line[i].parse().expect("a size");
        File { path: line[3], size: number(4), sha256: line[5], unpacked: number(6) }
    };
    let model = |language, direction| Model {
        weights: file(language, direction, "model"),
        source: file(language, direction, "source"),
        target: file(language, direction, "target"),
    };
    let pack =
        |code| Pack { language: Language::new(code), to_english: model(code, "from"), from_english: model(code, "to") };
    codes.into_iter().map(pack).collect()
}

fn pack(language: Language) -> Option<&'static Pack> {
    PACKS.iter().find(|p| p.language == language)
}

pub(crate) fn languages() -> impl Iterator<Item = Language> {
    PACKS.iter().map(|p| p.language)
}

/// The models to go through, one or two.
pub(crate) fn route(from: Language, to: Language) -> Vec<&'static Model> {
    let first = pack(from).map(|p| &p.to_english);
    let second = pack(to).map(|p| &p.from_english);
    first.into_iter().chain(second).collect()
}

/// The folder of the packs.
#[derive(Clone)]
pub struct Packs(Store);

fn files(language: Language) -> Vec<File> {
    pack(language).map(Pack::files).unwrap_or_default()
}

impl Packs {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self(Store::new(dir, PUBLISHER))
    }

    /// What a language weighs to download.
    pub fn size(language: Language) -> u64 {
        turbocord_packs::size(&files(language))
    }

    /// English needs nothing.
    pub fn state(&self, language: Language) -> State {
        self.0.state(&files(language))
    }

    pub fn has_language(&self, language: Language) -> bool {
        self.state(language) == State::Installed
    }

    /// What is missing to go from one language to the other.
    pub fn missing(&self, from: Language, to: Language) -> Vec<Language> {
        [from, to].into_iter().filter(|l| !self.has_language(*l)).collect()
    }

    /// Bytes taken on the disk.
    pub fn used(&self) -> u64 {
        self.0.used()
    }

    pub fn delete(&self, language: Language) -> io::Result<()> {
        self.0.delete(&files(language))
    }

    /// Deletes what no pack of this version uses.
    pub fn tidy(&self) {
        self.0.tidy(&PACKS.iter().flat_map(Pack::files).collect::<Vec<_>>());
    }

    /// Downloads what is missing of a language; `progress` is told the bytes received, of
    /// [`Self::size`]. Stopped halfway, by an error or by dropping it, it goes on from there.
    pub async fn download(&self, http: &Client, language: Language, progress: impl FnMut(u64)) -> Result<(), Error> {
        self.0.download(http, &files(language), progress).await
    }

    /// The content of a file, once checked.
    pub(crate) fn read(&self, file: &File) -> Result<Vec<u8>, Error> {
        self.0.read(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_complete_and_only_leads_to_the_publisher() {
        let codes: Vec<_> = Language::all().map(Language::code).collect();
        for code in ["en", "fr", "de", "es", "it", "pt"] {
            assert!(codes.contains(&code), "{code}");
        }
        for file in PACKS.iter().flat_map(Pack::files) {
            assert!(file.path.starts_with("models/") && !file.path.contains(".."), "{}", file.path);
            assert_eq!(file.sha256.len(), 64);
            assert!((100 << 10..64 << 20).contains(&file.size) && file.unpacked < 64 << 20, "{file:?}");
        }
    }

    #[test]
    fn english_is_in_the_middle() {
        let l = |code| Language::from_code(code).unwrap();
        assert_eq!(route(l("fr"), l("en")), [&pack(l("fr")).unwrap().to_english]);
        assert_eq!(route(l("en"), l("fr")), [&pack(l("fr")).unwrap().from_english]);
        assert_eq!(route(l("fr"), l("de")), [&pack(l("fr")).unwrap().to_english, &pack(l("de")).unwrap().from_english]);
        assert_eq!(route(l("en"), l("en")), Vec::<&Model>::new());
    }
}
