//! Pictures kept on the disk, up to a size the user chooses.
//!
//! Only those that come from the servers the user added: providers of GIFs
//! forbid it. The oldest used go first.

use crate::{
    bridge::{Batch, Hub},
    shared::AppExt,
};
use gpui_kit::{App, Entity};
use parking_lot::RwLock;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};
use turbocord_core::Change;

#[derive(Clone)]
pub struct Cache(Arc<Inner>);

struct Inner {
    folder: PathBuf,
    /// In bytes. 0 keeps nothing.
    limit: AtomicU64,
    /// Where the pictures of the servers come from.
    bases: RwLock<Vec<String>>,
    /// What the folder holds, `UNKNOWN` until it is looked at.
    used: AtomicU64,
}

const UNKNOWN: u64 = u64::MAX;
/// Larger ones are photographs seen once.
const MAX_PICTURE: usize = 8 << 20;

impl Cache {
    pub fn new(folder: PathBuf) -> Self {
        let limit = AtomicU64::new(0);
        Self(Arc::new(Inner { folder, limit, bases: RwLock::default(), used: AtomicU64::new(UNKNOWN) }))
    }

    /// Where a picture is kept, or `None` when it must not be.
    fn path(&self, url: &str) -> Option<PathBuf> {
        let kept = self.0.limit.load(Ordering::Relaxed) > 0
            && self.0.bases.read().iter().any(|base| url.starts_with(base.as_str()));
        kept.then(|| self.0.folder.join(name(url)))
    }

    /// Blocking.
    pub fn read(&self, url: &str) -> Option<Vec<u8>> {
        let path = self.path(url)?;
        let bytes = fs::read(&path).ok()?;
        // The date tells which ones are still of use.
        // Windows wants the right to write for that.
        if let Ok(file) = fs::File::options().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(bytes)
    }

    /// Blocking. A failure only means downloading again.
    pub fn write(&self, url: &str, bytes: &[u8]) {
        let Some(path) = self.path(url).filter(|_| bytes.len() <= MAX_PICTURE) else { return };
        if let Err(e) = self.store(&path, bytes) {
            tracing::debug!("a picture was not kept: {e}");
        }
    }

    fn store(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.0.folder)?;
        // Never half of a picture, even if the computer stops now.
        let mut file = tempfile::NamedTempFile::new_in(&self.0.folder)?;
        io::Write::write_all(&mut file, bytes)?;
        let replaced = fs::metadata(path).map_or(0, |m| m.len());
        file.persist(path).map_err(|e| e.error)?;
        let used = match self.0.used.load(Ordering::Relaxed) {
            UNKNOWN => self.measure(),
            used => (used + bytes.len() as u64).saturating_sub(replaced),
        };
        self.0.used.store(used, Ordering::Relaxed);
        if used > self.0.limit.load(Ordering::Relaxed) {
            self.trim();
        }
        Ok(())
    }

    fn files(&self) -> Vec<(SystemTime, u64, PathBuf)> {
        let entries = fs::read_dir(&self.0.folder).into_iter().flatten().flatten();
        let file = |e: fs::DirEntry| {
            let info = e.metadata().ok().filter(|m| m.is_file())?;
            Some((info.modified().unwrap_or(SystemTime::UNIX_EPOCH), info.len(), e.path()))
        };
        entries.filter_map(file).collect()
    }

    /// Blocking: what the folder holds, in bytes.
    pub fn measure(&self) -> u64 {
        self.files().iter().map(|(_, size, _)| size).sum()
    }

    /// Takes the oldest away, a little more than needed so as not to do it each time.
    fn trim(&self) {
        let limit = self.0.limit.load(Ordering::Relaxed);
        let mut files = self.files();
        files.sort_unstable();
        let mut used: u64 = files.iter().map(|(_, size, _)| size).sum();
        for (_, size, path) in files {
            if used <= limit / 8 * 7 {
                break;
            }
            if fs::remove_file(path).is_ok() {
                used -= size;
            }
        }
        self.0.used.store(used, Ordering::Relaxed);
    }

    /// Blocking.
    pub fn clear(&self) {
        for (.., path) in self.files() {
            let _ = fs::remove_file(path);
        }
        self.0.used.store(0, Ordering::Relaxed);
    }

    fn set(&self, limit: u64, bases: Vec<String>) {
        *self.0.bases.write() = bases;
        let former = self.0.limit.swap(limit, Ordering::Relaxed);
        if limit < former || former == 0 {
            let cache = self.clone();
            // At the start too: the setting may have changed, or the folder grown.
            std::thread::spawn(move || cache.trim());
        }
    }
}

/// The addresses of Discord carry a signature that expires: the picture is the same.
fn name(url: &str) -> String {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let kept = query.split('&').filter(|p| !["ex=", "is=", "hm="].iter().any(|s| p.starts_with(s)));
    let digest = Sha256::digest(format!("{path}?{}", kept.collect::<Vec<_>>().join("&")));
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// Keeps the cache in line with the settings and the servers.
pub fn follow(cache: Cache, hub: &Entity<Hub>, cx: &mut App) {
    fn update(cache: &Cache, cx: &App) {
        let (size, bases) = cx.core().read(|s| {
            let bases = s.instances.iter().flat_map(|i| {
                let endpoints = &i.config.endpoints;
                let discord = ["https://media.discordapp.net/", "https://cdn.discordapp.com/"];
                let own = std::iter::once(endpoints.cdn.as_str());
                own.chain(discord.into_iter().filter(|_| endpoints.quirks.official)).map(str::to_owned)
            });
            (s.settings.chat.cache_size, bases.collect())
        });
        cache.set(u64::from(size) << 20, bases);
    }
    update(&cache, cx);
    cx.subscribe(hub, move |_, batch: &Batch, cx| {
        if batch.has(Change::Settings) || batch.has(Change::Instances) {
            update(&cache, cx);
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_do_not_make_another_picture() {
        let a = name("https://c.org/a.png?ex=1&is=2&hm=3&width=40");
        assert_eq!(a, name("https://c.org/a.png?ex=9&width=40&hm=8"));
        assert_ne!(a, name("https://c.org/a.png?width=80"));
        assert_eq!(a.len(), 32);
    }

    #[test]
    fn the_folder_stays_within_its_size() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path().join("pictures"));
        let url = |i: u32| format!("https://c.org/{i}.png");
        cache.write(&url(0), &[1; 100]);
        assert_eq!(cache.read(&url(0)), None, "switched off");
        cache.0.limit.store(1000, Ordering::Relaxed);
        *cache.0.bases.write() = vec!["https://c.org/".into()];
        cache.write("https://gifs.example/1.gif", &[1; 100]);
        assert_eq!(cache.measure(), 0, "not from a server of the user");
        for i in 0..10 {
            cache.write(&url(i), &[i as u8; 100]);
            let file = fs::File::options().write(true).open(cache.path(&url(i)).unwrap()).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(u64::from(i))).unwrap();
        }
        assert_eq!(cache.read(&url(0)), Some(vec![0; 100]), "the date of its last use is now");
        cache.write(&url(10), &[10; 100]);
        assert!(cache.measure() <= 1000);
        assert_eq!((cache.read(&url(1)), cache.read(&url(0)).is_some()), (None, true));
        cache.clear();
        assert_eq!(cache.measure(), 0);
    }
}
