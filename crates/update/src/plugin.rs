use crate::{Asset, Error, Fetcher, Kind, Manifest, PublicKey, Repo, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const FILE: &str = "plugin.wasm";
const MAX_PLUGIN: usize = 8 << 20;

/// What the user agreed to when a plugin was installed or last updated. The app
/// keeps it next to the plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub repo: Repo,
    pub id: String,
    pub version: Version,
    pub key: PublicKey,
    pub permissions: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PluginCheck {
    UpToDate,
    /// The latest version needs at least this version of the app.
    NeedsApp(Version),
    /// Same key, no new permission: can be installed silently.
    Update(PluginRelease),
    /// Show the reasons, and call [`Fetcher::download_plugin`] only if the user agrees.
    NeedsConsent(PluginRelease, Vec<Consent>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Consent {
    /// Nothing is known about this plugin yet.
    FirstInstall,
    /// Signed by another key than the one known until now: a new key of the
    /// author, or somebody else.
    KeyChanged {
        known: PublicKey,
        new: PublicKey,
    },
    PermissionsGrown {
        added: BTreeSet<String>,
    },
}

/// A release whose signature was checked.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginRelease {
    pub manifest: Manifest,
    repo: Repo,
    key: PublicKey,
    asset: Asset,
}

impl PluginRelease {
    /// SHA-256 of the file, in hexadecimal, for the plugin host to check again.
    pub fn sha256(&self) -> &str {
        &self.asset.sha256
    }

    pub fn size(&self) -> u64 {
        self.asset.size
    }

    /// To store once installed.
    pub fn pin(&self) -> Pin {
        Pin {
            repo: self.repo.clone(),
            id: self.manifest.id.clone(),
            version: self.manifest.version.clone(),
            key: self.key.clone(),
            permissions: self.manifest.permissions.clone(),
        }
    }
}

impl Fetcher {
    /// Looks at the latest release of a plugin. `pin` is what is installed;
    /// `known_key` the key given by the catalogue, for a first install. `app` is
    /// the version of the app.
    pub async fn check_plugin(
        &self,
        repo: &Repo,
        pin: Option<&Pin>,
        known_key: Option<&PublicKey>,
        app: &Version,
    ) -> Result<PluginCheck> {
        let fetched = self.signed(repo).await?;
        let known = pin.map(|pin| &pin.key).or(known_key);
        let trusted = known.filter(|key| fetched.signed.signer(std::slice::from_ref(key)).is_ok()).cloned();
        let key = match &trusted {
            Some(key) => key.clone(),
            // Trust on first use, or the user decides about the change.
            None => self.public_key(repo).await?,
        };

        let id = pin.map(|pin| pin.id.as_str());
        let manifest = fetched.signed.open(std::slice::from_ref(&key), Kind::Plugin, id)?;
        if trusted.is_some() {
            self.remember(repo, &fetched);
        }
        if pin.is_some_and(|pin| manifest.version <= pin.version) {
            return Ok(PluginCheck::UpToDate);
        }
        if let Some(needed) = manifest.min_host.as_ref().filter(|needed| *needed > app) {
            return Ok(PluginCheck::NeedsApp(needed.clone()));
        }
        let asset = manifest.assets.get(FILE).ok_or(Error::NotFound)?.clone();

        let mut reasons = Vec::new();
        if let (Some(known), None) = (known, &trusted) {
            reasons.push(Consent::KeyChanged { known: known.clone(), new: key.clone() });
        }
        match pin {
            None => reasons.push(Consent::FirstInstall),
            Some(pin) => {
                let added: BTreeSet<_> = manifest.permissions.difference(&pin.permissions).cloned().collect();
                if !added.is_empty() {
                    reasons.push(Consent::PermissionsGrown { added });
                }
            }
        }
        let release = PluginRelease { manifest, repo: repo.clone(), key, asset };
        Ok(if reasons.is_empty() { PluginCheck::Update(release) } else { PluginCheck::NeedsConsent(release, reasons) })
    }

    /// The plugin file, checked. The permissions the plugin host finds inside must
    /// be among those of the manifest, which are the ones the user saw.
    pub async fn download_plugin(&self, release: &PluginRelease) -> Result<Vec<u8>> {
        self.asset_bytes(&release.asset, MAX_PLUGIN).await
    }
}
