use crate::{Error, PublicKey, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const SCHEMA: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    App,
    Plugin,
}

/// The content of `turbocord.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub kind: Kind,
    pub id: String,
    pub version: Version,
    /// RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<String>,
    /// Plugin: the oldest app able to run it. App: the oldest version able to
    /// update by itself to this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_host: Option<Version>,
    /// What changed, as plain text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub permissions: BTreeSet<String>,
    /// By target (`linux-x86_64`, `windows-x86_64`..) for the app, by file name
    /// (`plugin.wasm`) for a plugin.
    pub assets: BTreeMap<String, Asset>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub url: String,
    pub size: u64,
    /// Hexadecimal.
    pub sha256: String,
}

/// What was downloaded, before anything in it can be trusted.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Signed {
    pub manifest: String,
    pub signature: String,
}

impl Signed {
    /// The trusted key that signed this, if any.
    pub fn signer<'k>(&self, keys: &'k [PublicKey]) -> Result<&'k PublicKey> {
        let signature = minisign_verify::Signature::decode(&self.signature).map_err(|_| Error::Signature)?;
        keys.iter().find(|key| key.verify(self.manifest.as_bytes(), &signature)).ok_or(Error::Signature)
    }

    /// Checks the signature, then reads the manifest and checks that it is about
    /// `kind` and `id`: a key may sign several things, none may pass for another.
    pub fn open(&self, keys: &[PublicKey], kind: Kind, id: Option<&str>) -> Result<Manifest> {
        #[derive(Deserialize)]
        struct Header {
            schema: u32,
        }

        self.signer(keys)?;
        let invalid = |e: serde_json::Error| Error::Manifest(e.to_string());
        let header: Header = serde_json::from_str(&self.manifest).map_err(invalid)?;
        if header.schema != SCHEMA {
            return Err(Error::Schema(header.schema));
        }
        let manifest: Manifest = serde_json::from_str(&self.manifest).map_err(invalid)?;
        if manifest.kind != kind || id.is_some_and(|id| id != manifest.id) {
            let expected = id.unwrap_or("a plugin").to_owned();
            return Err(Error::WrongId { expected, found: manifest.id });
        }
        let hash = |text: &str| text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit());
        if !manifest.assets.values().all(|asset| hash(&asset.sha256) && asset.size > 0) {
            return Err(Error::Manifest("a file has no valid size and SHA-256".into()));
        }
        Ok(manifest)
    }
}
