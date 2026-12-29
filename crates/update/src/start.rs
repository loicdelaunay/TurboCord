//! What happens on disk: the staged update, the swap at start and the way back.

use crate::app::ID;
use crate::fetch::{matches, write_atomic};
use crate::manifest::Signed;
use crate::{Asset, Error, Install, Kind, Manifest, PublicKey, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// A new version that did not confirm that it works after this many starts is removed.
const MAX_STARTS: u32 = 2;
/// How long the old version watches the first seconds of the new one.
const WATCH: Duration = Duration::from_secs(20);
const WATCH_STEP: Duration = Duration::from_millis(250);
const MAX_UNPACKED: u64 = 1 << 30;

/// This copy of the app, and the folder where its updates wait.
///
/// At start, once no other instance runs, call [`on_start`](Self::on_start). When
/// the first window is on screen, call [`confirm`](Self::confirm).
#[derive(Clone, Debug)]
pub struct Installation {
    /// `updates` in the data directory.
    pub dir: PathBuf,
    /// Normally [`app_keys`](crate::app_keys).
    pub keys: Vec<PublicKey>,
    pub current: Version,
    pub install: Install,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Startup {
    Continue,
    /// First starts of a new version: do not forget to `confirm`.
    OnTrial,
    /// The program on disk changed: pass this to [`Installation::relaunch`], then exit.
    Restart(Restart),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restart {
    Updated(Version),
    /// This version did not work: the previous one is back.
    RolledBack(Version),
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    trial: Option<Trial>,
    /// Never installed again.
    rejected: Option<Version>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Trial {
    version: Version,
    target: PathBuf,
    starts: u32,
}

impl Installation {
    /// Installs a staged update, or goes back if the running version is a new one
    /// that failed to start before. Quick when there is nothing to do.
    ///
    /// On error the app can go on: the files are as they were.
    pub fn on_start(&self) -> Result<Startup> {
        let mut state = self.state();
        if let Some(mut trial) = state.trial.take() {
            if trial.version == self.current && beside(&trial.target, "old").exists() {
                if trial.starts >= MAX_STARTS {
                    self.roll_back(&trial)?;
                    return Ok(Startup::Restart(Restart::RolledBack(trial.version)));
                }
                trial.starts += 1;
                state.trial = Some(trial);
                self.save(&state)?;
                return Ok(Startup::OnTrial);
            }
            // Interrupted during the swap, or somebody replaced the app since.
            restore_missing(&trial.target)?;
            self.save(&state)?;
        }
        if let Some(target) = self.install.path() {
            // On Windows these were in use when the previous version stopped.
            for leftover in ["old", "failed", "new"] {
                let _ = remove(&beside(target, leftover));
            }
        }
        match self.staged(&state) {
            Ok(Some(version)) => {
                self.apply(&version, state)?;
                Ok(Startup::Restart(Restart::Updated(version)))
            }
            Ok(None) => Ok(Startup::Continue),
            Err(error) => {
                self.unstage()?;
                Err(error)
            }
        }
    }

    /// Says that this version works, which removes the previous one.
    pub fn confirm(&self) -> Result<()> {
        let mut state = self.state();
        if let Some(trial) = state.trial.take_if(|trial| trial.version == self.current) {
            self.save(&state)?;
            // Still running on Windows if it watches us: removed at the next start.
            let _ = remove(&beside(&trial.target, "old"));
        }
        Ok(())
    }

    /// Starts the program that replaced this one, then return from `main`.
    ///
    /// After an update this blocks for up to 20 seconds to see whether the new
    /// version works, because one that cannot even load has no way to undo its own
    /// installation. Release the lock of the single instance before.
    pub fn relaunch(&self, restart: &Restart, args: &[OsString]) -> Result<()> {
        let Some(target) = self.install.path() else { return Ok(()) };
        let Restart::Updated(_) = restart else {
            start(&self.install, target, args)?;
            return Ok(());
        };
        for _ in 0..MAX_STARTS {
            match start(&self.install, target, args) {
                Ok(mut child) => {
                    if self.works(&mut child)? {
                        return Ok(());
                    }
                }
                Err(error) => tracing::warn!(%error, "the new version cannot be started"),
            }
        }
        if let Some(trial) = self.state().trial {
            self.roll_back(&trial)?;
        }
        start(&self.install, target, args)?;
        Ok(())
    }

    /// False if the program failed before confirming that it works.
    fn works(&self, child: &mut Child) -> Result<bool> {
        let start = Instant::now();
        while start.elapsed() < WATCH {
            if let Some(status) = child.try_wait()? {
                return Ok(status.success() || self.state().trial.is_none());
            }
            if self.state().trial.is_none() {
                break;
            }
            std::thread::sleep(WATCH_STEP);
        }
        // Slow, but alive. If it is stuck, the count of its starts will tell.
        Ok(true)
    }

    pub(crate) fn rejected(&self) -> Option<Version> {
        self.state().rejected
    }

    pub(crate) fn staging(&self) -> PathBuf {
        self.dir.join("staged")
    }

    pub(crate) fn staged_file(&self) -> PathBuf {
        self.staging().join("file")
    }

    fn staged_manifest(&self) -> PathBuf {
        self.staging().join("manifest.json")
    }

    /// Declares the downloaded file complete. Written last on purpose.
    pub(crate) fn stage(&self, signed: &Signed) -> Result<()> {
        let bytes = serde_json::to_vec(signed).map_err(io::Error::from)?;
        Ok(write_atomic(&self.staged_manifest(), &bytes)?)
    }

    pub(crate) fn unstage(&self) -> io::Result<()> {
        remove(&self.staged_manifest())?;
        remove(&self.staged_file())
    }

    /// Removes the partial downloads of other files than the one with this hash.
    pub(crate) fn prune(&self, sha256: &str) -> io::Result<()> {
        for entry in fs::read_dir(self.staging())? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "part") && !path.to_string_lossy().contains(&sha256[..16]) {
                remove(&path)?;
            }
        }
        Ok(())
    }

    /// The version that waits for the next start. Does not read the whole file.
    pub(crate) fn staged_version(&self) -> Option<Version> {
        let (manifest, asset) = self.staged_release().ok()??;
        let size = fs::metadata(self.staged_file()).ok()?.len();
        (asset?.size == size).then_some(manifest.version)
    }

    fn staged_release(&self) -> Result<Option<(Manifest, Option<Asset>)>> {
        let bytes = match fs::read(self.staged_manifest()) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let signed: Signed = serde_json::from_slice(&bytes).map_err(|e| Error::Manifest(e.to_string()))?;
        let manifest = signed.open(&self.keys, Kind::App, Some(ID))?;
        let asset = manifest.assets.get(&self.install.target()).cloned();
        Ok(Some((manifest, asset)))
    }

    /// The staged update if it can be applied. Everything is checked again: the
    /// files may have been waiting for weeks.
    fn staged(&self, state: &State) -> Result<Option<Version>> {
        let Some((manifest, asset)) = self.staged_release()? else { return Ok(None) };
        let wanted = manifest.version > self.current && state.rejected.as_ref() != Some(&manifest.version);
        match asset {
            Some(asset) if wanted && self.install.path().is_some() => {
                if matches(&self.staged_file(), &asset)? {
                    Ok(Some(manifest.version))
                } else {
                    Err(Error::Checksum)
                }
            }
            // Installed by hand meanwhile, or rejected.
            _ => {
                self.unstage()?;
                Ok(None)
            }
        }
    }

    fn apply(&self, version: &Version, mut state: State) -> Result<()> {
        let Some(target) = self.install.path() else { return Ok(()) };
        let new = beside(target, "new");
        let applied = self.prepare(&new).and_then(|()| {
            state.trial = Some(Trial { version: version.clone(), target: target.into(), starts: 0 });
            // Before the swap: whatever happens next, the way back is known.
            self.save(&state)?;
            Ok(swap(target, &new, &beside(target, "old"))?)
        });
        if let Err(error) = applied {
            let _ = remove(&new);
            state.trial = None;
            if let Error::Content(_) = error {
                // The release itself is wrong: downloading it again is useless.
                state.rejected = Some(version.clone());
            }
            self.save(&state)?;
            return Err(error);
        }
        // Done already: the next start would notice that it is not newer.
        let _ = self.unstage();
        Ok(())
    }

    /// Puts the new version next to the current one, on the same disk.
    fn prepare(&self, new: &Path) -> Result<()> {
        let file = fs::File::open(self.staged_file())?;
        match &self.install {
            Install::AppImage(_) => {
                fs::copy(self.staged_file(), new)?;
                make_executable(new)?;
            }
            Install::Executable(target) => {
                let name = Path::new(ID).with_extension(target.extension().unwrap_or_default());
                let mut archive = open_archive(file);
                for entry in archive.entries()? {
                    let mut entry = entry?;
                    if entry.header().entry_type().is_file() && entry.path()?.file_name() == Some(name.as_os_str()) {
                        let mut out = fs::File::create(new)?;
                        io::copy(&mut entry, &mut out)?;
                        out.sync_all()?;
                        make_executable(new)?;
                        return Ok(());
                    }
                }
                return Err(Error::Content("no executable in the archive"));
            }
            Install::Bundle(target) => {
                let parent = target.parent().unwrap_or(Path::new("/"));
                let unpacked = tempfile::Builder::new().prefix(".turbocord").tempdir_in(parent)?;
                // `unpack` refuses entries that would land outside of the folder.
                open_archive(file).unpack(unpacked.path())?;
                let app = unpacked.path().join("TurboCord.app");
                if !app.join("Contents/MacOS").join(ID).is_file() {
                    return Err(Error::Content("no TurboCord.app in the archive"));
                }
                fs::rename(app, new)?;
            }
            Install::Unmanaged(_) => {}
        }
        Ok(())
    }

    fn roll_back(&self, trial: &Trial) -> Result<()> {
        let (old, failed) = (beside(&trial.target, "old"), beside(&trial.target, "failed"));
        tracing::warn!(version = %trial.version, "the new version does not start, going back to the previous one");
        swap(&trial.target, &old, &failed)?;
        // Still running on Windows: removed at the next start.
        let _ = remove(&failed);
        self.save(&State { trial: None, rejected: Some(trial.version.clone()) })
    }

    fn state(&self) -> State {
        let bytes = fs::read(self.dir.join("state.json")).unwrap_or_default();
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    fn save(&self, state: &State) -> Result<()> {
        fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec(state).map_err(io::Error::from)?;
        Ok(write_atomic(&self.dir.join("state.json"), &bytes)?)
    }
}

fn open_archive(file: fs::File) -> tar::Archive<impl Read> {
    tar::Archive::new(flate2::read::GzDecoder::new(io::BufReader::new(file)).take(MAX_UNPACKED))
}

/// `/x/turbocord` gives `/x/.turbocord.old`. Always in the same folder: renaming
/// only works within one disk.
fn beside(target: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(target.file_name().unwrap_or_default());
    name.push(".");
    name.push(suffix);
    target.with_file_name(name)
}

/// Puts `new` in place of `target`, which becomes `old`.
///
/// Renaming a running program is allowed everywhere, overwriting it is not on
/// Windows. This is also why the previous version needs no copy.
fn swap(target: &Path, new: &Path, old: &Path) -> io::Result<()> {
    remove(old)?;
    if cfg!(unix) && target.is_file() {
        // A second name for the old file leaves no moment without a program.
        fs::hard_link(target, old).or_else(|_| fs::copy(target, old).map(drop))?;
        return fs::rename(new, target);
    }
    fs::rename(target, old)?;
    fs::rename(new, target).inspect_err(|_| {
        let _ = fs::rename(old, target);
    })
}

fn restore_missing(target: &Path) -> io::Result<()> {
    let old = beside(target, "old");
    if !target.exists() && old.exists() { fs::rename(old, target) } else { Ok(()) }
}

fn remove(path: &Path) -> io::Result<()> {
    let result = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    result.or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

#[cfg(unix)]
fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> io::Result<()> {
    Ok(())
}

fn start(install: &Install, target: &Path, args: &[OsString]) -> io::Result<Child> {
    if let Install::Bundle(_) = install {
        // Through the system, or the app would not get its icon and its menu.
        return Command::new("/usr/bin/open").arg("-n").arg(target).arg("--args").args(args).spawn();
    }
    Command::new(target).args(args).spawn()
}
