//! What is kept on disk: one private directory per plugin.
//!
//! `state.json` names the current `<sha256>.wasm`, so replacing that one file is
//! what makes an update atomic.

use crate::manifest::{Permission, Value};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const STATE: &str = "state.json";
const STORAGE: &str = "storage.json";

/// Where a plugin comes from. A plugin is only replaced by one of the same origin.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Repository {
        /// `owner/repo` on GitHub, or `owner/repo#plugin`.
        repo: String,
        /// Key pinned at the first installation, to verify the next versions.
        public_key: Option<String>,
    },
    File,
    /// A plugin under development, followed while the developer mode is on.
    Folder(PathBuf),
}

/// Why a plugin was stopped without the user asking.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    /// It failed several times in a row; the text is the last failure.
    Crashed(String),
    /// It could not be loaded.
    Load(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub sha256: String,
    pub enabled: bool,
    pub granted: BTreeSet<Permission>,
    pub origin: Origin,
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    #[serde(default)]
    pub fault: Option<Fault>,
}

impl Saved {
    pub fn read(dir: &Path) -> io::Result<Self> {
        Ok(serde_json::from_slice(&fs::read(dir.join(STATE))?)?)
    }

    pub fn write(&self, dir: &Path) -> io::Result<()> {
        write(&dir.join(STATE), &serde_json::to_vec_pretty(self)?)
    }

    /// Deletes the code of the former versions.
    pub fn clean(&self, dir: &Path) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let keep = name == STATE || name == STORAGE || name.to_str().is_some_and(|n| n.starts_with(&self.sha256));
            if !keep {
                // Windows refuses while the file is mapped; the next update retries.
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

pub(crate) fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Replaces a file entirely or not at all.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_added_extension("tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
}

/// The key-value store of one plugin, read at the first access and written back
/// a little after the last change.
pub(crate) struct Storage {
    path: PathBuf,
    values: Option<BTreeMap<String, String>>,
    size: usize,
    dirty: Option<Instant>,
}

impl Storage {
    pub const MAX_SIZE: usize = 1 << 20;
    const MAX_KEY: usize = 128;
    const WRITE_DELAY: Duration = Duration::from_secs(2);

    pub fn new(dir: &Path) -> Self {
        Self { path: dir.join(STORAGE), values: None, size: 0, dirty: None }
    }

    fn values(&mut self) -> &mut BTreeMap<String, String> {
        self.values.get_or_insert_with(|| {
            let values: BTreeMap<String, String> = match fs::read(&self.path).map(|b| serde_json::from_slice(&b)) {
                Ok(Ok(values)) => values,
                Ok(Err(e)) => {
                    tracing::warn!("{} is damaged and starts over: {e}", self.path.display());
                    BTreeMap::new()
                }
                Err(_) => BTreeMap::new(),
            };
            self.size = values.iter().map(|(k, v)| k.len() + v.len()).sum();
            values
        })
    }

    pub fn get(&mut self, key: &str) -> Option<String> {
        self.values().get(key).cloned()
    }

    pub fn keys(&mut self) -> Vec<String> {
        self.values().keys().cloned().collect()
    }

    /// Returns `false` when the value does not fit.
    pub fn set(&mut self, key: String, value: Option<String>) -> bool {
        let former = self.values().get(&key).map_or(0, |v| key.len() + v.len());
        let added = value.as_ref().map_or(0, |v| key.len() + v.len());
        let size = self.size - former + added;
        if key.is_empty() || key.len() > Self::MAX_KEY || size > Self::MAX_SIZE {
            return false;
        }
        self.size = size;
        match value {
            Some(value) => self.values().insert(key, value),
            None => self.values().remove(&key),
        };
        self.dirty.get_or_insert_with(Instant::now);
        true
    }

    pub fn write_at(&self) -> Option<Instant> {
        self.dirty.map(|since| since + Self::WRITE_DELAY)
    }

    pub fn flush(&mut self) {
        if self.dirty.take().is_none() {
            return;
        }
        let written = serde_json::to_vec(&self.values).map_err(io::Error::from).and_then(|b| write(&self.path, &b));
        if let Err(e) = written {
            tracing::warn!("cannot write {}: {e}", self.path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_is_bounded_and_survives() {
        let dir = tempfile::tempdir().unwrap();
        let mut storage = Storage::new(dir.path());
        assert!(storage.set("a".into(), Some("x".repeat(Storage::MAX_SIZE - 1))));
        assert!(!storage.set("b".into(), Some(String::new())), "one byte too many");
        assert!(storage.set("a".into(), Some("short".into())), "replacing frees the former value");
        assert!(storage.set("b".into(), Some("1".into())) && storage.set("b".into(), None));
        assert!(!storage.set("k".repeat(129), Some("1".into())));
        assert!(storage.write_at().is_some());
        storage.flush();
        assert!(storage.write_at().is_none());

        let mut again = Storage::new(dir.path());
        assert_eq!((again.get("a").as_deref(), again.keys().len()), (Some("short"), 1));

        fs::write(dir.path().join(STORAGE), "{broken").unwrap();
        assert_eq!(Storage::new(dir.path()).get("a"), None);
    }
}
