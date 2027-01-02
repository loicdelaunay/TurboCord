//! The languages, and the files that each one needs. Several languages often share a model.

use reqwest::Client;
use std::{io, path::PathBuf, sync::LazyLock};
use turbocord_packs::{Error, File, State, Store};

/// Each path goes on with the exact version of the repository where the models are.
const PUBLISHER: &str = "https://raw.githubusercontent.com";
/// Of the models.
pub const LICENCE: &str = "Apache-2.0";

struct Model {
    /// As the recogniser names them, the usual variant of each language first.
    codes: Vec<&'static str>,
    file: File,
}

/// From the repository of `tinyasr`.
static MODELS: LazyLock<Vec<Model>> = LazyLock::new(|| {
    let line = |line: &'static str| {
        let parts: Vec<_> = line.split('\t').collect();
        let number = |i: usize| parts[i].parse().expect("a size");
        let file = File { path: parts[1], size: number(2), sha256: parts[3], unpacked: number(4) };
        Model { codes: parts[0].split(',').collect(), file }
    };
    include_str!("../packs.tsv").lines().map(line).collect()
});

/// What every language needs: to find the speech, to know its language, and to cut long texts.
const COMMON: [&str; 3] = ["silero-vad", "tinylid", "tinypar"];

fn base(code: &'static str) -> &'static str {
    code.split('-').next().unwrap_or(code)
}

fn common() -> Vec<File> {
    COMMON.iter().map(|name| helper(name)).collect()
}

pub(crate) fn helper(name: &str) -> File {
    MODELS.iter().find(|m| m.codes == [name]).expect("a complete list").file
}

/// A language that can be recognised.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Language(&'static str);

impl Language {
    pub fn all() -> impl Iterator<Item = Self> {
        let mut known = Vec::new();
        let codes = MODELS.iter().filter(|m| !COMMON.contains(&m.codes[0])).flat_map(|m| &m.codes);
        codes.filter_map(move |code| {
            let language = Self(base(code));
            (!known.contains(&language)).then(|| {
                known.push(language);
                language
            })
        })
    }

    /// From a code such as `fr`, `pt-BR` or `zh_Hant`.
    pub fn from_code(code: &str) -> Option<Self> {
        let wanted = code.split(['-', '_']).next().unwrap_or_default();
        Self::all().find(|l| l.0.eq_ignore_ascii_case(wanted))
    }

    pub fn code(self) -> &'static str {
        self.0
    }

    /// Those that come with it: they share its model.
    pub fn together(self) -> Vec<Self> {
        let model = MODELS.iter().find(|m| m.codes.iter().any(|c| base(c) == self.0));
        let mut all: Vec<_> = model.into_iter().flat_map(|m| m.codes.iter().map(|c| Self(base(c)))).collect();
        all.dedup();
        all
    }

    pub(crate) fn model(self) -> File {
        MODELS.iter().find(|m| m.codes.iter().any(|c| base(c) == self.0)).expect("one for each language").file
    }
}

/// What has to be downloaded before going further.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Need {
    /// What tells which language is spoken.
    Ears,
    Language(Language),
}

impl Need {
    fn files(self) -> Vec<File> {
        let mut files = common();
        if let Self::Language(language) = self {
            files.push(language.model());
        }
        files
    }
}

/// The folder of the models.
#[derive(Clone)]
pub struct Packs(Store);

impl Packs {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self(Store::new(dir, PUBLISHER))
    }

    /// What it weighs to download, what is there already included.
    pub fn size(need: Need) -> u64 {
        turbocord_packs::size(&need.files())
    }

    pub fn state(&self, need: Need) -> State {
        match need {
            Need::Ears => self.0.state(&need.files()),
            // What is common to all does not make a language begun.
            Need::Language(language) => match self.0.state(&[language.model()]) {
                State::Installed => self.0.state(&need.files()),
                state => state,
            },
        }
    }

    pub fn has(&self, need: Need) -> bool {
        self.state(need) == State::Installed
    }

    /// Those that can be recognised now.
    pub fn languages(&self) -> Vec<Language> {
        Language::all().filter(|l| self.has(Need::Language(*l))).collect()
    }

    /// Bytes taken on the disk.
    pub fn used(&self) -> u64 {
        self.0.used()
    }

    /// Deletes the model of a language, and what is common once no model is left.
    pub fn delete(&self, language: Language) -> io::Result<()> {
        self.0.delete(&[language.model()])?;
        if Language::all().all(|l| self.0.state(&[l.model()]) == State::Absent) {
            self.0.delete(&common())?;
        }
        Ok(())
    }

    /// Deletes what this version has no use for.
    pub fn tidy(&self) {
        self.0.tidy(&MODELS.iter().map(|m| m.file).collect::<Vec<_>>());
    }

    /// Downloads what is missing; `progress` is told the bytes received, of [`Self::size`]. Stopped halfway, by
    /// an error or by dropping it, it goes on from there.
    pub async fn download(&self, http: &Client, need: Need, progress: impl FnMut(u64)) -> Result<(), Error> {
        self.0.download(http, &need.files(), progress).await
    }

    pub(crate) fn read(&self, file: &File) -> Result<Vec<u8>, Error> {
        self.0.read(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_complete_and_only_leads_to_one_version() {
        let all: Vec<_> = Language::all().collect();
        assert!(all.len() > 60, "{}", all.len());
        for code in ["fr", "en", "de", "es", "it", "pt", "ja", "zh"] {
            assert_eq!(Language::from_code(code).map(Language::code), Some(code));
        }
        assert_eq!(Language::from_code("pt-BR").map(Language::code), Some("pt"));
        assert_eq!((Language::from_code("tinylid"), Language::from_code("xx")), (None, None));
        let (start, _) = MODELS[0].file.path.split_once("/models/").unwrap();
        assert_eq!(start.rsplit('/').next().unwrap().len(), 40, "a commit, whose files never change");
        for Model { file, .. } in &*MODELS {
            assert!(file.path.starts_with(&format!("{start}/models/")) && !file.path.contains(".."), "{}", file.path);
            assert_eq!(file.sha256.len(), 64);
            assert!((500 << 10..64 << 20).contains(&file.size) && file.unpacked < 128 << 20, "{file:?}");
        }
    }

    #[test]
    fn languages_share_models() {
        let l = |code| Language::from_code(code).unwrap();
        assert_eq!(l("fr").together(), [l("fr"), l("de")]);
        assert_eq!(l("zh").together(), [l("zh")]);
        assert_eq!(l("fr").model(), l("de").model());
        assert!(Packs::size(Need::Ears) < 8 << 20 && Packs::size(Need::Language(l("fr"))) > 30 << 20);
        let dir = tempfile::tempdir().unwrap();
        let packs = Packs::new(dir.path());
        assert!(packs.languages().is_empty() && packs.state(Need::Ears) == State::Absent);
    }
}
