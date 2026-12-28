//! Replacing the application by the version downloaded earlier.

use std::{ffi::OsString, path::Path};
use turbocord_update::{Install, Installation, Startup, app_keys};

pub fn installation(data_dir: &Path) -> Installation {
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("the version of a Cargo package");
    Installation { dir: data_dir.join("updates"), keys: app_keys(), current, install: Install::detect() }
}

/// Applies what is waiting. Returns whether another process takes over, after
/// `release` let it have the data folder.
pub fn on_start(installation: &Installation, args: &[OsString], release: impl FnOnce()) -> bool {
    match installation.on_start() {
        Ok(Startup::Continue | Startup::OnTrial) => false,
        Ok(Startup::Restart(restart)) => {
            release();
            if let Err(e) = installation.relaunch(&restart, args) {
                tracing::error!("cannot start the new version: {e}");
            }
            true
        }
        Err(e) => {
            tracing::error!("cannot apply the update: {e}");
            false
        }
    }
}
