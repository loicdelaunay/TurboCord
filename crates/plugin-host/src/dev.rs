//! Reloads plugins under development when they are rebuilt.

use crate::{host::Inner, package::Package};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{Weak, mpsc},
    thread,
    time::Duration,
};

/// A build writes its file in several steps.
const QUIET: Duration = Duration::from_millis(200);

/// Dropping it ends the surveillance and its thread.
pub(crate) struct Watcher(#[expect(dead_code, reason = "watches until dropped")] RecommendedWatcher);

impl Watcher {
    pub fn new(folders: Vec<(String, PathBuf)>, host: Weak<Inner>) -> notify::Result<Self> {
        let (changed, changes) = mpsc::channel::<HashSet<PathBuf>>();
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if let Ok(event) = event
                && !matches!(event.kind, EventKind::Access(_))
            {
                let _ = changed.send(event.paths.into_iter().collect());
            }
        })?;
        let mut files = Vec::new();
        for (plugin, folder) in folders {
            // A folder that is gone must not prevent the others from being followed.
            let Ok(file) = find(&folder).and_then(fs::canonicalize) else { continue };
            // The file itself is often replaced: watch its directory.
            if let Some(parent) = file.parent() {
                watcher.watch(parent, RecursiveMode::NonRecursive)?;
            }
            files.push((plugin, file));
        }
        thread::Builder::new().name("plugin-reload".into()).spawn(move || {
            while let Ok(mut paths) = changes.recv() {
                while let Ok(more) = changes.recv_timeout(QUIET) {
                    paths.extend(more);
                }
                let Some(host) = host.upgrade() else { return };
                for (plugin, _) in files.iter().filter(|(_, file)| paths.contains(file)) {
                    host.reload_logged(plugin);
                }
            }
        })?;
        Ok(Self(watcher))
    }
}

/// The built plugin of a project, or of a folder that only holds the result.
fn find(folder: &Path) -> io::Result<PathBuf> {
    let candidates = [folder.join("dist/plugin.wasm"), folder.join("plugin.wasm")];
    candidates.into_iter().find(|p| p.is_file()).ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, format!("no dist/plugin.wasm nor plugin.wasm in {}", folder.display()))
    })
}

impl Package {
    /// Opens the plugin built in a local folder, to install it with
    /// [`Origin::Folder`](crate::Origin::Folder).
    pub fn from_folder(folder: &Path) -> Result<Self, crate::Error> {
        Ok(Self::open(fs::read(find(folder)?)?, None)?)
    }
}
