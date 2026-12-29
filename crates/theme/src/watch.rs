use notify::{EventKind, RecursiveMode, Watcher as _};
use std::ffi::OsStr;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

/// Editors save in several steps: wait for a short silence before reloading.
const SETTLE: Duration = Duration::from_millis(120);

#[derive(Debug, thiserror::Error)]
pub enum WatchError {
    #[error("cannot create the themes folder: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot watch the themes folder: {0}")]
    Notify(#[from] notify::Error),
}

/// Watches the themes folder until dropped. Meant for the theme editor and the
/// developer mode only, so that nothing runs otherwise.
pub struct Watcher {
    _inner: notify::RecommendedWatcher,
}

impl Watcher {
    /// Calls `changed` from its own thread after `.toml` files changed. The
    /// thread sleeps until the system reports something.
    pub fn new(dir: &Path, changed: impl Fn() + Send + 'static) -> Result<Self, WatchError> {
        std::fs::create_dir_all(dir)?;
        let (tx, rx) = mpsc::sync_channel::<()>(1);
        let mut inner = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            // Reading a theme also produces events: only react to changes, or
            // reloading would trigger itself for ever. An error may hide a change.
            let relevant = event.is_ok_and(|e| {
                matches!(e.kind, EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) | EventKind::Any)
                    && e.paths.iter().any(|p| p.extension() == Some(OsStr::new("toml")))
            });
            if relevant {
                // Full means that a reload is already pending.
                let _ = tx.try_send(());
            }
        })?;
        inner.watch(dir, RecursiveMode::NonRecursive)?;
        std::thread::Builder::new().name("theme-watch".into()).spawn(move || {
            // Dropping the watcher drops the sender, which ends the thread.
            while rx.recv().is_ok() {
                while rx.recv_timeout(SETTLE).is_ok() {}
                changed();
            }
        })?;
        Ok(Self { _inner: inner })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn one_save_is_one_reload_and_reading_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let file = dir.path().join("a.toml");
        let read = file.clone();
        let watcher = Watcher::new(dir.path(), move || {
            // What the app does: read the folder again.
            let _ = fs::read(&read);
            tx.send(()).unwrap();
        })
        .unwrap();

        fs::write(dir.path().join("notes.txt"), "x").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "only .toml files matter");

        // The way many editors save: a temporary file renamed over the original.
        fs::write(dir.path().join("a.toml.tmp"), "1").unwrap();
        fs::rename(dir.path().join("a.toml.tmp"), &file).unwrap();
        fs::write(&file, "2").unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "coalesced, and reading is not a change");

        drop(watcher);
        fs::write(&file, "3").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Err(mpsc::RecvTimeoutError::Disconnected));
    }
}
