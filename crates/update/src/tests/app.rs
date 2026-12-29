use super::*;
use crate::{AppUpdater, Check, Error, Install, Installation, Manual, Restart, Startup, Unmanaged};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const JSON: &str = "/me/thing/releases/latest/download/turbocord.json";

/// An installed 1.0.0, whose "executables" are only text unless a test runs them.
struct Setup {
    dir: tempfile::TempDir,
    server: Server,
    key: Key,
    updater: AppUpdater,
}

impl Setup {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("turbocord"), "old").unwrap();
        let install = Install::Executable(dir.path().join("turbocord"));
        Self::with(dir, install).await
    }

    async fn with(dir: tempfile::TempDir, install: Install) -> Self {
        let (server, key) = (Server::start().await, Key::new());
        let installation = Installation {
            dir: dir.path().join("updates"),
            keys: vec![key.public()],
            current: version("1.0.0"),
            install,
        };
        let updater = AppUpdater { fetcher: fetcher(&server, &dir), repo: REPO.parse().unwrap(), installation };
        Self { dir, server, key, updater }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    fn installation(&self) -> &Installation {
        &self.updater.installation
    }

    /// The same installation, seen by the new version once it runs.
    fn updated(&self, number: &str) -> Installation {
        Installation { current: version(number), ..self.installation().clone() }
    }

    fn release(&self, number: &str, bytes: &[u8]) -> Manifest {
        let target = self.installation().install.target();
        let manifest = manifest(&self.server, Kind::App, "turbocord", number, &target, bytes);
        publish(&self.server, &self.key, &manifest);
        manifest
    }

    fn asset_path(&self, number: &str) -> String {
        format!("/me/thing/releases/download/v{number}/{}", self.installation().install.target())
    }

    async fn available(&self) -> crate::Update {
        match self.updater.check().await.unwrap() {
            Check::Available(update) => update,
            other => panic!("{other:?}"),
        }
    }

    async fn stage(&self, number: &str, bytes: &[u8]) {
        self.release(number, bytes);
        self.updater.download(&self.available().await, |_| {}).await.unwrap();
    }

    /// Names in the folder of the app, to see what is left behind.
    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(self.dir.path()).unwrap();
        let mut names: Vec<_> = entries.map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.retain(|name| name != "cache" && name != "updates");
        names.sort();
        names
    }
}

fn archive(files: &[(&str, &str)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for (path, content) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o755);
        tar.append_data(&mut header, path, content.as_bytes()).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

fn program(content: &str) -> Vec<u8> {
    archive(&[("turbocord-1/README.md", "hi"), ("turbocord-1/turbocord", content)])
}

#[tokio::test]
async fn check_download_restart_confirm() {
    let s = Setup::new().await;
    s.release("1.1.0", &program("new"));
    let update = s.available().await;
    assert_eq!((update.version.clone(), update.notes.as_deref()), (version("1.1.0"), Some("Better.")));
    let mut received = 0;
    s.updater.download(&update, |bytes| received = bytes).await.unwrap();
    assert_eq!(received, update.size);
    assert!(matches!(s.updater.check().await.unwrap(), Check::Ready(v) if v == version("1.1.0")));
    assert_eq!(s.read("turbocord"), "old", "nothing changes before a restart");

    let restart = s.installation().on_start().unwrap();
    assert_eq!(restart, Startup::Restart(Restart::Updated(version("1.1.0"))));
    assert_eq!((s.read("turbocord"), s.read(".turbocord.old")), ("new".into(), "old".into()));

    let new = s.updated("1.1.0");
    assert_eq!(new.on_start().unwrap(), Startup::OnTrial);
    new.confirm().unwrap();
    assert_eq!(new.on_start().unwrap(), Startup::Continue);
    assert_eq!(s.names(), ["turbocord"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(s.path("turbocord")).unwrap().permissions().mode() & 0o777, 0o755);
    }
}

#[tokio::test]
async fn a_304_still_tells_about_the_update() {
    let s = Setup::new().await;
    s.release("1.1.0", b"x");
    s.available().await;
    s.server.log();
    s.available().await;
    let log = s.server.log();
    assert_eq!((log.len(), log[0].status), (1, 304));
    assert!(log[0].etag.is_some());

    // A damaged cache is only a cache.
    for entry in fs::read_dir(s.path("cache")).unwrap() {
        fs::write(entry.unwrap().path(), "{").unwrap();
    }
    s.available().await;
    assert_eq!(s.server.log()[0].status, 200);
}

#[tokio::test]
async fn forged_manifests_are_refused_and_not_remembered() {
    let s = Setup::new().await;
    let manifest = s.release("1.1.0", b"x");

    let mut forged = manifest.clone();
    forged.version = version("9.0.0");
    s.server.put(JSON, &serde_json::to_vec(&forged).unwrap());
    assert!(matches!(s.updater.check().await, Err(Error::Signature)));

    publish(&s.server, &Key::new(), &manifest);
    assert!(matches!(s.updater.check().await, Err(Error::Signature)));

    s.server.put(&format!("{JSON}.minisig"), b"nonsense");
    assert!(matches!(s.updater.check().await, Err(Error::Signature)));
    s.server.remove(&format!("{JSON}.minisig"));
    assert!(matches!(s.updater.check().await, Err(Error::NotFound)));

    publish(&s.server, &s.key, &manifest);
    s.server.log();
    s.available().await;
    assert_eq!(s.server.log()[0].status, 200);
}

#[tokio::test]
async fn properly_signed_but_unsuitable_manifests() {
    let s = Setup::new().await;
    let good = s.release("1.1.0", b"x");
    let publish = |change: fn(&mut Manifest)| {
        let mut manifest = good.clone();
        change(&mut manifest);
        super::publish(&s.server, &s.key, &manifest);
    };
    publish(|m| m.kind = Kind::Plugin);
    assert!(matches!(s.updater.check().await, Err(Error::WrongId { .. })));
    publish(|m| m.id = "dice".into());
    assert!(matches!(s.updater.check().await, Err(Error::WrongId { .. })));
    publish(|m| m.schema = 2);
    assert!(matches!(s.updater.check().await, Err(Error::Schema(2))));
    publish(|m| m.assets.values_mut().for_each(|a| a.sha256 = "é".repeat(32)));
    assert!(matches!(s.updater.check().await, Err(Error::Manifest(_))));
    publish(|m| m.notes = Some("x".repeat(300 << 10)));
    assert!(matches!(s.updater.check().await, Err(Error::TooLarge)));

    for number in ["1.0.0", "0.9.0", "1.0.0-rc.1"] {
        s.release(number, b"x");
        assert!(matches!(s.updater.check().await.unwrap(), Check::UpToDate), "{number}");
    }
    let mut manifest = s.release("3.0.0", b"x");
    manifest.min_host = Some(version("2.0.0"));
    super::publish(&s.server, &s.key, &manifest);
    let check = s.updater.check().await.unwrap();
    assert!(matches!(check, Check::Manual { reason: Manual::TooOld, .. }));
    manifest.assets.clear();
    super::publish(&s.server, &s.key, &manifest);
    let check = s.updater.check().await.unwrap();
    assert!(
        matches!(&check, Check::Manual { reason: Manual::NoFile, url, .. } if url.ends_with("/releases/tag/v3.0.0"))
    );
}

#[tokio::test]
async fn unmanaged_installs_only_tell_and_no_key_disables() {
    let mut s = Setup::new().await;
    s.release("1.1.0", b"x");
    s.updater.installation.install = Install::Unmanaged(Unmanaged::Flatpak);
    let check = s.updater.check().await.unwrap();
    assert!(matches!(check, Check::Manual { reason: Manual::Unmanaged(Unmanaged::Flatpak), .. }));
    assert_eq!(s.installation().on_start().unwrap(), Startup::Continue);

    s.updater.installation.keys.clear();
    s.server.log();
    assert!(matches!(s.updater.check().await.unwrap(), Check::Disabled));
    assert!(s.server.log().is_empty(), "no request without a key");
}

#[tokio::test]
async fn keys_can_be_rotated() {
    let mut s = Setup::new().await;
    let next = Key::new();
    let manifest = s.release("1.1.0", b"x");
    publish(&s.server, &next, &manifest);
    assert!(matches!(s.updater.check().await, Err(Error::Signature)));
    // The release before the rotation ships both keys.
    s.updater.installation.keys.push(next.public());
    s.available().await;
    s.updater.installation.keys.remove(0);
    s.available().await;
}

#[tokio::test]
async fn interrupted_downloads_continue() {
    let s = Setup::new().await;
    let content = program(&"0123456789".repeat(20_000));
    s.release("1.1.0", &content);
    let update = s.available().await;
    s.server.log();
    s.server.cut(&[100, 50]);
    s.updater.download(&update, |_| {}).await.unwrap();
    let ranges: Vec<_> = s.server.log().into_iter().map(|r| r.range).collect();
    assert_eq!(ranges, [None, Some("bytes=100-".into()), Some("bytes=150-".into())]);
    assert_eq!(s.installation().on_start().unwrap(), Startup::Restart(Restart::Updated(version("1.1.0"))));
}

#[tokio::test]
async fn a_later_run_continues_and_a_server_without_ranges_restarts() {
    let s = Setup::new().await;
    s.release("1.1.0", &program("new"));
    let update = s.available().await;
    s.server.cut(&[10, 10, 10]);
    assert!(s.updater.download(&update, |_| {}).await.is_err());
    s.server.log();
    s.updater.download(&update, |_| {}).await.unwrap();
    assert_eq!(s.server.log()[0].range.as_deref(), Some("bytes=30-"));

    s.release("1.2.0", &program("newer"));
    let update = s.available().await;
    s.server.ignore_ranges();
    s.server.cut(&[10]);
    s.updater.download(&update, |_| {}).await.unwrap();
    assert_eq!(s.installation().on_start().unwrap(), Startup::Restart(Restart::Updated(version("1.2.0"))));
    assert_eq!(s.read("turbocord"), "newer");
}

#[tokio::test]
async fn wrong_files_are_never_staged() {
    let s = Setup::new().await;
    let content = program("new");
    s.release("1.1.0", &content);
    let update = s.available().await;
    let mut tampered = content.clone();
    tampered[20] ^= 1;
    s.server.put(&s.asset_path("1.1.0"), &tampered);
    s.server.log();
    assert!(matches!(s.updater.download(&update, |_| {}).await, Err(Error::Checksum)));
    assert_eq!(s.server.log().len(), 1, "the same wrong file is not downloaded again");
    s.server.put(&s.asset_path("1.1.0"), &[&content[..], b"more"].concat());
    assert!(matches!(s.updater.download(&update, |_| {}).await, Err(Error::TooLarge)));
    s.server.remove(&s.asset_path("1.1.0"));
    assert!(matches!(s.updater.download(&update, |_| {}).await, Err(Error::NotFound)));
    assert_eq!(s.installation().on_start().unwrap(), Startup::Continue);

    // The start of the file was damaged on disk: resuming gives a wrong hash, starting over does not.
    s.server.put(&s.asset_path("1.1.0"), &content);
    s.server.cut(&[30, 0, 0]);
    assert!(s.updater.download(&update, |_| {}).await.is_err());
    let part = fs::read_dir(s.path("updates/staged")).unwrap().next().unwrap().unwrap().path();
    fs::write(&part, [0; 30]).unwrap();
    s.updater.download(&update, |_| {}).await.unwrap();
}

#[tokio::test]
async fn a_staged_file_changed_on_disk_is_refused() {
    let s = Setup::new().await;
    s.stage("1.1.0", &program("new")).await;
    let staged = s.path("updates/staged/file");
    let size = fs::metadata(&staged).unwrap().len() as usize;
    fs::write(&staged, vec![0; size]).unwrap();
    assert!(matches!(s.installation().on_start(), Err(Error::Checksum)));
    assert_eq!(s.read("turbocord"), "old");
    assert_eq!(s.installation().on_start().unwrap(), Startup::Continue, "and forgotten");
}

#[tokio::test]
async fn an_archive_without_the_program_is_rejected_once() {
    let s = Setup::new().await;
    s.stage("1.1.0", &archive(&[("turbocord/other", "x")])).await;
    assert!(matches!(s.installation().on_start(), Err(Error::Content(_))));
    assert_eq!((s.names(), s.read("turbocord")), (vec!["turbocord".to_owned()], "old".into()));
    assert_eq!(s.installation().on_start().unwrap(), Startup::Continue);
    assert!(matches!(s.updater.check().await.unwrap(), Check::Rejected(_)));
}

#[tokio::test]
async fn the_third_start_without_confirmation_goes_back() {
    let s = Setup::new().await;
    s.stage("1.1.0", &program("new")).await;
    s.installation().on_start().unwrap();
    let new = s.updated("1.1.0");
    assert_eq!(new.on_start().unwrap(), Startup::OnTrial);
    assert_eq!(new.on_start().unwrap(), Startup::OnTrial);
    assert_eq!(new.on_start().unwrap(), Startup::Restart(Restart::RolledBack(version("1.1.0"))));
    assert_eq!((s.read("turbocord"), s.names()), ("old".into(), vec!["turbocord".to_owned()]));

    // Back in the old version, which must not install it again.
    assert_eq!(s.installation().on_start().unwrap(), Startup::Continue);
    assert!(matches!(s.updater.check().await.unwrap(), Check::Rejected(_)));
    s.stage("1.1.1", &program("fixed")).await;
    assert_eq!(s.installation().on_start().unwrap(), Startup::Restart(Restart::Updated(version("1.1.1"))));
    assert_eq!(s.read("turbocord"), "fixed");
}

#[tokio::test]
async fn a_swap_cut_by_a_power_failure_is_repaired() {
    let s = Setup::new().await;
    s.stage("1.1.0", &program("new")).await;
    s.installation().on_start().unwrap();
    // As on Windows between the two renames, and before the staged file is removed.
    fs::remove_file(s.path("turbocord")).unwrap();
    assert_eq!(s.installation().on_start().unwrap(), Startup::Continue);
    assert_eq!((s.read("turbocord"), s.names()), ("old".into(), vec!["turbocord".to_owned()]));
}

#[tokio::test]
async fn appimages_are_replaced_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Turbo Cord.AppImage");
    fs::write(&path, "old").unwrap();
    let s = Setup::with(dir, Install::AppImage(path)).await;
    s.stage("1.1.0", b"the new image").await;
    s.installation().on_start().unwrap();
    assert_eq!(s.read("Turbo Cord.AppImage"), "the new image");
    assert_eq!(s.read(".Turbo Cord.AppImage.old"), "old");
}

#[tokio::test]
async fn bundles_are_replaced_as_folders_and_come_back() {
    let write = |path: &Path, content: &str| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::File::create(path).unwrap().write_all(content.as_bytes()).unwrap();
    };
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("Renamed.app");
    write(&app.join("Contents/MacOS/turbocord"), "old");
    write(&app.join("Contents/Resources/only-in-old"), "");
    let s = Setup::with(dir, Install::Bundle(app)).await;
    s.stage(
        "1.1.0",
        &archive(&[("TurboCord.app/Contents/MacOS/turbocord", "new"), ("TurboCord.app/Contents/Info.plist", "")]),
    )
    .await;
    s.installation().on_start().unwrap();
    assert_eq!(s.read("Renamed.app/Contents/MacOS/turbocord"), "new");
    assert!(!s.path("Renamed.app/Contents/Resources").exists());
    assert_eq!(s.names(), [".Renamed.app.old", "Renamed.app"]);

    let new = s.updated("1.1.0");
    for _ in 0..3 {
        new.on_start().unwrap();
    }
    assert_eq!(s.read("Renamed.app/Contents/MacOS/turbocord"), "old");
    assert_eq!(s.names(), ["Renamed.app"]);
}

/// The old version watching real processes.
#[cfg(unix)]
mod relaunch {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    /// Each program writes its name, and the new one behaves as told.
    async fn updated_to(new: &str) -> (Setup, Restart) {
        let s = Setup::new().await;
        let runs = s.path("runs");
        let script = |body: &str| format!("#!/bin/sh\necho {body} >> '{}'\n", runs.display());
        fs::write(s.path("turbocord"), script("old $1")).unwrap();
        fs::set_permissions(s.path("turbocord"), fs::Permissions::from_mode(0o755)).unwrap();
        s.stage("1.1.0", &program(&(script("new $1") + new))).await;
        let Startup::Restart(restart) = s.installation().on_start().unwrap() else { panic!() };
        (s, restart)
    }

    fn runs(s: &Setup, count: usize) -> Vec<String> {
        // The last program is not waited for.
        let start = Instant::now();
        loop {
            let runs: Vec<_> = fs::read_to_string(s.path("runs")).unwrap_or_default().lines().map(Into::into).collect();
            if runs.len() >= count || start.elapsed() > Duration::from_secs(5) {
                return runs;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[tokio::test]
    async fn a_new_version_that_crashes_twice_is_undone() {
        let (s, restart) = updated_to("exit 3").await;
        s.installation().relaunch(&restart, &["--hidden".into()]).unwrap();
        assert_eq!(runs(&s, 3), ["new --hidden", "new --hidden", "old --hidden"]);
        assert_eq!(s.installation().rejected(), Some(version("1.1.0")));
        assert_eq!(s.names(), ["runs", "turbocord"]);
    }

    #[tokio::test]
    async fn a_file_the_system_cannot_run_is_undone() {
        let (s, restart) = updated_to("").await;
        fs::write(s.path("turbocord"), [0x7f, b'E', b'L', b'F', 0]).unwrap();
        s.installation().relaunch(&restart, &[]).unwrap();
        assert_eq!(runs(&s, 1), ["old"]);
    }

    #[tokio::test]
    async fn the_old_version_leaves_once_the_new_one_works() {
        let (s, restart) = updated_to("sleep 3").await;
        let new = s.updated("1.1.0");
        let confirm = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(new.on_start().unwrap(), Startup::OnTrial);
            new.confirm().unwrap();
        });
        let start = Instant::now();
        s.installation().relaunch(&restart, &[]).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
        confirm.join().unwrap();
        assert_eq!(runs(&s, 1), ["new"]);
        assert!(!s.path(".turbocord.old").exists());
    }
}
