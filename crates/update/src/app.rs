use crate::manifest::Signed;
use crate::{Asset, Fetcher, Install, Installation, Kind, Repo, Result, Unmanaged};
use semver::Version;

/// The id in the manifest of the app itself.
pub(crate) const ID: &str = "turbocord";

/// Looks for a new version of the app, and prepares it for the next start.
#[derive(Clone)]
pub struct AppUpdater {
    pub fetcher: Fetcher,
    pub repo: Repo,
    pub installation: Installation,
}

#[derive(Clone, Debug)]
pub enum Check {
    /// This build has no key to check updates with.
    Disabled,
    UpToDate,
    /// Can be downloaded with [`AppUpdater::download`].
    Available(Update),
    /// Downloaded already: starts with the next launch.
    Ready(Version),
    /// The user has to install it. `url` is the page of the release.
    Manual {
        version: Version,
        reason: Manual,
        url: String,
    },
    /// Was installed, did not start, and was removed.
    Rejected(Version),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manual {
    Unmanaged(Unmanaged),
    /// The release has no file for this system.
    NoFile,
    /// This version is too old to update to it by itself.
    TooOld,
}

#[derive(Clone)]
pub struct Update {
    pub version: Version,
    pub notes: Option<String>,
    /// Of the download, in bytes.
    pub size: u64,
    asset: Asset,
    signed: Signed,
}

impl std::fmt::Debug for Update {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Update").field("version", &self.version).field("size", &self.size).finish_non_exhaustive()
    }
}

impl AppUpdater {
    pub async fn check(&self) -> Result<Check> {
        let local = &self.installation;
        if local.keys.is_empty() {
            return Ok(Check::Disabled);
        }
        let (manifest, signed) = self.fetcher.manifest(&self.repo, &local.keys, Kind::App, Some(ID)).await?;
        let version = manifest.version;
        if version <= local.current {
            return Ok(Check::UpToDate);
        }
        if local.rejected().as_ref() == Some(&version) {
            return Ok(Check::Rejected(version));
        }
        let asset = manifest.assets.get(&local.install.target());
        let manual = |reason| {
            let url = format!("{}/releases/tag/v{version}", self.repo.url());
            Ok(Check::Manual { version: version.clone(), reason, url })
        };
        match (&local.install, asset) {
            (Install::Unmanaged(reason), _) => manual(Manual::Unmanaged(*reason)),
            (_, None) => manual(Manual::NoFile),
            _ if manifest.min_host.is_some_and(|oldest| local.current < oldest) => manual(Manual::TooOld),
            _ if local.staged_version().as_ref() == Some(&version) => Ok(Check::Ready(version)),
            (_, Some(asset)) => Ok(Check::Available(Update {
                version,
                notes: manifest.notes,
                size: asset.size,
                asset: asset.clone(),
                signed,
            })),
        }
    }

    /// Downloads an update, which [`Installation::on_start`] installs when the app
    /// next starts. `progress` gets the bytes received so far. Can be called again
    /// after an error or a restart: it continues the same download.
    pub async fn download(&self, update: &Update, progress: impl FnMut(u64)) -> Result<()> {
        let local = &self.installation;
        // An older staged version must not be applied half overwritten.
        local.unstage()?;
        tokio::fs::create_dir_all(local.staging()).await?;
        local.prune(&update.asset.sha256)?;
        self.fetcher.asset_file(&update.asset, &local.staged_file(), progress).await?;
        local.stage(&update.signed)
    }
}
