use super::*;
use crate::{Consent, Error, Pin, PluginCheck, Repo};
use std::collections::BTreeSet;

const WASM: &[u8] = b"not really wasm";

fn plugin(server: &Server, number: &str, permissions: &[&str]) -> Manifest {
    let mut manifest = manifest(server, Kind::Plugin, "dice", number, "plugin.wasm", WASM);
    manifest.permissions = permissions.iter().map(|p| (*p).to_owned()).collect();
    manifest
}

struct Setup {
    server: Server,
    fetcher: Fetcher,
    key: Key,
    _dir: tempfile::TempDir,
}

impl Setup {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start().await;
        Self { fetcher: fetcher(&server, &dir), server, key: Key::new(), _dir: dir }
    }

    async fn check(&self, pin: Option<&Pin>, known: Option<&PublicKey>) -> Result<PluginCheck, Error> {
        let repo: Repo = REPO.parse().unwrap();
        self.fetcher.check_plugin(&repo, pin, known, &version("0.5.0")).await
    }

    /// Installs 1.0.0 with one permission.
    async fn installed(&self) -> Pin {
        publish(&self.server, &self.key, &plugin(&self.server, "1.0.0", &["typing"]));
        let PluginCheck::NeedsConsent(release, _) = self.check(None, None).await.unwrap() else { panic!() };
        release.pin()
    }
}

#[tokio::test]
async fn first_install_pins_the_key_then_updates_are_silent() {
    let s = Setup::new().await;
    publish(&s.server, &s.key, &plugin(&s.server, "1.0.0", &["typing"]));
    let PluginCheck::NeedsConsent(release, reasons) = s.check(None, None).await.unwrap() else { panic!() };
    assert_eq!(reasons, [Consent::FirstInstall]);
    assert_eq!(s.fetcher.download_plugin(&release).await.unwrap(), WASM);
    let pin = release.pin();
    assert_eq!((pin.id.as_str(), &pin.key), ("dice", &s.key.public()));
    let stored: Pin = serde_json::from_str(&serde_json::to_string(&pin).unwrap()).unwrap();
    assert_eq!(stored, pin);

    assert_eq!(s.check(Some(&pin), None).await.unwrap(), PluginCheck::UpToDate);
    // Fewer permissions need no question.
    publish(&s.server, &s.key, &plugin(&s.server, "1.1.0", &[]));
    let PluginCheck::Update(release) = s.check(Some(&pin), None).await.unwrap() else { panic!() };
    assert_eq!(release.manifest.version, version("1.1.0"));

    s.server.log();
    assert!(matches!(s.check(Some(&pin), None).await.unwrap(), PluginCheck::Update(_)));
    let statuses: Vec<_> = s.server.log().iter().map(|r| r.status).collect();
    assert_eq!(statuses, [304], "an unchanged manifest costs one empty answer");
}

#[tokio::test]
async fn new_permissions_wait_for_consent() {
    let s = Setup::new().await;
    let pin = s.installed().await;
    publish(&s.server, &s.key, &plugin(&s.server, "2.0.0", &["typing", "messages.read"]));
    let PluginCheck::NeedsConsent(_, reasons) = s.check(Some(&pin), None).await.unwrap() else { panic!() };
    assert_eq!(reasons, [Consent::PermissionsGrown { added: BTreeSet::from(["messages.read".into()]) }]);
}

#[tokio::test]
async fn a_new_key_waits_for_consent() {
    let s = Setup::new().await;
    let pin = s.installed().await;
    let other = Key::new();
    publish(&s.server, &other, &plugin(&s.server, "1.0.1", &["typing"]));
    for _ in 0..2 {
        let PluginCheck::NeedsConsent(release, reasons) = s.check(Some(&pin), None).await.unwrap() else { panic!() };
        assert_eq!(reasons, [Consent::KeyChanged { known: s.key.public(), new: other.public() }]);
        assert_eq!(release.pin().key, other.public());
    }

    // The catalogue knows the key: a first install from another one is suspect too.
    let PluginCheck::NeedsConsent(_, reasons) = s.check(None, Some(&s.key.public())).await.unwrap() else { panic!() };
    assert!(matches!(reasons[..], [Consent::KeyChanged { .. }, Consent::FirstInstall]));

    // Signed by neither the pinned key nor the published one.
    s.server.put(&format!("{LATEST}/turbocord.pub"), Key::new().public().to_string().as_bytes());
    assert!(matches!(s.check(Some(&pin), None).await, Err(Error::Signature)));
}

#[tokio::test]
async fn old_foreign_and_incompatible_releases() {
    let s = Setup::new().await;
    let mut pin = s.installed().await;
    pin.version = version("1.5.0");
    assert_eq!(s.check(Some(&pin), None).await.unwrap(), PluginCheck::UpToDate, "no downgrade");

    let mut next = plugin(&s.server, "2.0.0", &["typing"]);
    next.min_host = Some(version("0.6.0"));
    publish(&s.server, &s.key, &next);
    assert_eq!(s.check(Some(&pin), None).await.unwrap(), PluginCheck::NeedsApp(version("0.6.0")));

    next.id = "other".into();
    publish(&s.server, &s.key, &next);
    assert!(matches!(s.check(Some(&pin), None).await, Err(Error::WrongId { .. })));
    next.kind = Kind::App;
    publish(&s.server, &s.key, &next);
    assert!(matches!(s.check(None, None).await, Err(Error::WrongId { .. })));
}

#[tokio::test]
async fn files_must_match_the_manifest_and_come_from_a_release() {
    let s = Setup::new().await;
    publish(&s.server, &s.key, &plugin(&s.server, "1.0.0", &[]));
    let release = |check| match check {
        PluginCheck::NeedsConsent(release, _) => release,
        other => panic!("{other:?}"),
    };
    let first = release(s.check(None, None).await.unwrap());
    let path = "/me/thing/releases/download/v1.0.0/plugin.wasm";
    s.server.put(path, b"not really wasn");
    assert!(matches!(s.fetcher.download_plugin(&first).await, Err(Error::Checksum)));
    s.server.put(path, b"short");
    assert!(matches!(s.fetcher.download_plugin(&first).await, Err(Error::Truncated)));
    s.server.put(path, b"much longer than announced");
    assert!(matches!(s.fetcher.download_plugin(&first).await, Err(Error::TooLarge)));

    for url in [
        "http://evil.org/me/thing/releases/download/v1/x".into(),
        format!("{}.evil.org/releases/download/x", s.server.url),
        format!("{}/me/thing/raw/x", s.server.url),
    ] {
        let mut manifest = plugin(&s.server, "1.0.0", &[]);
        manifest.assets.get_mut("plugin.wasm").unwrap().url = url;
        publish(&s.server, &s.key, &manifest);
        let release = release(s.check(None, None).await.unwrap());
        assert!(matches!(s.fetcher.download_plugin(&release).await, Err(Error::Manifest(_))));
    }
}

#[tokio::test]
async fn the_catalogue_is_cached() {
    let s = Setup::new().await;
    let index =
        r#"{ "schema": 1, "plugins": [{ "id": "dice", "repo": "a/b#dice", "name": "Dice", "description": "x" }] }"#;
    s.server.put("/me/thing/HEAD/registry/index.json", index.as_bytes());
    let repo: Repo = REPO.parse().unwrap();
    for expected in [200, 304] {
        assert_eq!(s.fetcher.registry(&repo).await.unwrap().plugins.len(), 1);
        assert_eq!(s.server.log()[0].status, expected);
    }
}
