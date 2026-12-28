//! `config.toml` and `state.json`.

use crate::config::{ConfigFile, Saved, tolerant};
use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU8, Ordering},
    time::Duration,
};
use tokio::sync::Notify;

const CONFIG: &str = "config.toml";
const STATE: &str = "state.json";
/// Changes come in bursts: typing a draft, dragging a tab.
pub const DELAY: Duration = Duration::from_millis(700);

pub(crate) struct Disk {
    dir: PathBuf,
    dirty: AtomicU8,
    pub wake: Notify,
}

#[derive(Clone, Copy)]
pub(crate) enum File {
    Config = 1,
    State = 2,
}

impl Disk {
    pub fn open(dir: PathBuf) -> io::Result<(Self, ConfigFile, Saved)> {
        fs::create_dir_all(&dir)?;
        let config = load(&dir.join(CONFIG), |text| toml::from_str(text).ok())?;
        let saved = load(&dir.join(STATE), |text| serde_json::from_str(text).ok())?;
        Ok((Self { dir, dirty: AtomicU8::new(0), wake: Notify::new() }, config, saved))
    }

    pub fn changed(&self, file: File) {
        self.dirty.fetch_or(file as u8, Ordering::Relaxed);
        self.wake.notify_one();
    }

    /// Writes what changed. `read` copies it out of the state.
    pub fn save(&self, read: impl FnOnce(bool, bool) -> (Option<ConfigFile>, Option<Saved>)) -> io::Result<()> {
        let dirty = self.dirty.swap(0, Ordering::Relaxed);
        if dirty == 0 {
            return Ok(());
        }
        let (config, saved) = read(dirty & File::Config as u8 != 0, dirty & File::State as u8 != 0);
        let write = || {
            if let Some(config) = config {
                let text = toml::to_string_pretty(&config).map_err(io::Error::other)?;
                write_atomic(&self.dir.join(CONFIG), text.as_bytes())?;
            }
            if let Some(saved) = saved {
                write_atomic(&self.dir.join(STATE), &serde_json::to_vec(&saved)?)?;
            }
            Ok(())
        };
        // Tried again with the next change.
        write().inspect_err(|_| _ = self.dirty.fetch_or(dirty, Ordering::Relaxed))
    }
}

/// Readers see the former content or the new one, whatever happens in between.
fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    // Readable by its owner only.
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    io::Write::write_all(&mut file, content)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

/// A file that cannot be read entirely is copied aside before anything replaces it.
fn load<T>(path: &Path, parse: impl Fn(&str) -> Option<Value>) -> io::Result<T>
where
    T: Default + serde::Serialize + serde::de::DeserializeOwned,
{
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(e),
    };
    let (value, lost) = match str::from_utf8(&bytes).ok().and_then(parse) {
        Some(value) => tolerant(value),
        None => (T::default(), true),
    };
    if lost {
        let mut backup = path.as_os_str().to_owned();
        backup.push(format!(".damaged-{}", crate::clock::now_ms()));
        tracing::warn!("{} was damaged, see {}", path.display(), backup.display());
        fs::copy(path, backup)?;
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_file_is_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(CONFIG), "not [ toml").unwrap();
        fs::write(dir.path().join(STATE), r#"{"next_instance": 4, "drafts": 3}"#).unwrap();
        let (disk, config, saved) = Disk::open(dir.path().into()).unwrap();
        assert_eq!(config, ConfigFile::default());
        assert_eq!(saved.next_instance, 4);
        let backups = |name: &str| {
            let list = fs::read_dir(dir.path()).unwrap();
            list.filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().starts_with(name)).count()
        };
        assert_eq!((backups("config.toml.damaged"), backups("state.json.damaged")), (1, 1));

        disk.changed(File::State);
        disk.save(|config, state| (config.then(ConfigFile::default), state.then_some(saved.clone()))).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join(CONFIG)).unwrap(), "not [ toml", "untouched until changed");
        assert_eq!(Disk::open(dir.path().into()).unwrap().2, saved);
    }
}
