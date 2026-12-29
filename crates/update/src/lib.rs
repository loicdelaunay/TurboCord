//! Signed updates of the app and its plugins from GitHub Releases.
//!
//! A release carries `turbocord.json`, which names each file with its size and
//! SHA-256, and its minisign signature `turbocord.json.minisig`. Nothing is used
//! before that signature has been checked against a key that is already trusted.
//!
//! - [`Fetcher`] talks to GitHub, without its rate-limited API.
//! - [`AppUpdater`] looks for a new version of the app and stages it.
//! - [`Installation`] applies what was staged when the app starts, and goes back
//!   if the new version does not work.
//! - [`Fetcher::check_plugin`] does the same work for plugins, whose key is pinned
//!   when they are first installed.

mod app;
mod fetch;
mod install;
mod keys;
mod manifest;
mod plugin;
mod registry;
mod repo;
mod schedule;
mod start;
#[cfg(test)]
mod tests;

pub use app::{AppUpdater, Check, Manual, Update};
pub use fetch::Fetcher;
pub use install::{Install, Unmanaged, appimage};
pub use keys::{PublicKey, app_keys};
pub use manifest::{Asset, Kind, Manifest, SCHEMA};
pub use plugin::{Consent, Pin, PluginCheck, PluginRelease};
pub use registry::{Registry, RegistryEntry, Text};
pub use repo::Repo;
pub use schedule::{INTERVAL, next_check};
pub use start::{Installation, Restart, Startup};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("network error: {0}")]
    Http(reqwest::Error),
    #[error("the server stopped answering")]
    Stalled,
    #[error("the server answered with status {0}")]
    Status(u16),
    /// No release, or a release without the expected file.
    #[error("not found")]
    NotFound,
    #[error("the file is larger than expected")]
    TooLarge,
    #[error("the download was cut short")]
    Truncated,
    #[error("the file does not have the expected SHA-256")]
    Checksum,
    #[error("the signature does not match any trusted key")]
    Signature,
    #[error("invalid public key")]
    PublicKey,
    #[error("invalid update manifest: {0}")]
    Manifest(String),
    /// Made for a newer version of the app.
    #[error("the manifest uses schema {0}, which this version does not know")]
    Schema(u32),
    /// Signed by the right key, but for something else.
    #[error("the manifest is for `{found}`, not for `{expected}`")]
    WrongId { expected: String, found: String },
    #[error("the downloaded file has unexpected content: {0}")]
    Content(&'static str),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // The address of a release file ends with a temporary credential.
        Self::Http(e.without_url())
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
