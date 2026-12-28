//! Replacing the application by the version downloaded earlier.

use std::{ffi::OsString, path::Path};
use turbocord_update::{Install, Installation, Startup, app_keys};

pub fn installation(data_dir: &Path) -> Installation {
    let installation = Installation {
        dir: data_dir.join("updates"),
        keys: app_keys(),
        current: crate::updates::current(),
        install: Install::detect(),
    };
    #[cfg(debug_assertions)]
    let installation = trial(installation);
    installation
}

/// In a debug build, `TURBOCORD_UPDATE_KEY` names the key to trust, and the
/// program that runs is the one to replace. See `docs/DEVELOPMENT.md`.
#[cfg(debug_assertions)]
fn trial(installation: Installation) -> Installation {
    let key = std::env::var("TURBOCORD_UPDATE_KEY").ok().and_then(|k| turbocord_update::PublicKey::parse(&k).ok());
    match (key, std::env::current_exe()) {
        (Some(key), Ok(program)) => {
            Installation { keys: vec![key], install: Install::Executable(program), ..installation }
        }
        _ => installation,
    }
}

/// The client releases are read with. A debug build can be sent to a server of
/// this computer that plays GitHub, with `TURBOCORD_GITHUB=127.0.0.1:8443`.
pub fn client() -> reqwest::Result<reqwest::Client> {
    let builder = reqwest::Client::builder().user_agent(turbocord_core::client::USER_AGENT).referer(false);
    #[cfg(debug_assertions)]
    if let Some(stage) = std::env::var("TURBOCORD_GITHUB").ok().and_then(|a| a.parse::<std::net::SocketAddr>().ok()) {
        let builder = builder.no_proxy().resolve("github.com", stage);
        return builder.resolve("raw.githubusercontent.com", stage).build();
    }
    builder.build()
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
