//! Whole scenarios against a local HTTP server, with keys made on the spot.

mod app;
mod plugin;
mod server;

use crate::manifest::Signed;
use crate::{Asset, Fetcher, Kind, Manifest, PublicKey, SCHEMA};
use minisign::{KeyAlgorithm, KeyPair};
use semver::Version;
use server::Server;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

struct Key(KeyPair);

impl Key {
    fn new() -> Self {
        Self(KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap())
    }

    fn public(&self) -> PublicKey {
        PublicKey::parse(&self.0.pk.to_base64()).unwrap()
    }

    fn sign(&self, manifest: &Manifest) -> Signed {
        let manifest = serde_json::to_string(manifest).unwrap();
        let signature = minisign::sign(None, &self.0.sk, manifest.as_bytes(), None, None).unwrap().into_string();
        Signed { manifest, signature }
    }
}

const REPO: &str = "me/thing";
const LATEST: &str = "/me/thing/releases/latest/download";

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

fn manifest(server: &Server, kind: Kind, id: &str, number: &str, asset: &str, bytes: &[u8]) -> Manifest {
    let path = format!("/me/thing/releases/download/v{number}/{asset}");
    server.put(&path, bytes);
    let asset_entry = Asset {
        url: format!("{}{path}", server.url),
        size: bytes.len() as u64,
        sha256: crate::fetch::hex(&Sha256::digest(bytes)),
    };
    Manifest {
        schema: SCHEMA,
        kind,
        id: id.into(),
        version: version(number),
        published: None,
        min_host: None,
        notes: Some("Better.".into()),
        permissions: Default::default(),
        assets: BTreeMap::from([(asset.to_owned(), asset_entry)]),
    }
}

/// Makes this manifest the latest release.
fn publish(server: &Server, key: &Key, manifest: &Manifest) {
    let signed = key.sign(manifest);
    server.put(&format!("{LATEST}/turbocord.json"), signed.manifest.as_bytes());
    server.put(&format!("{LATEST}/turbocord.json.minisig"), signed.signature.as_bytes());
    server.put(&format!("{LATEST}/turbocord.pub"), key.0.pk.to_box().unwrap().into_string().as_bytes());
}

fn fetcher(server: &Server, dir: &tempfile::TempDir) -> Fetcher {
    Fetcher::at(&server.url, dir.path().join("cache"))
}
