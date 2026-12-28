#![allow(dead_code)]

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use turbocord_model::{InstanceId, Key, Snowflake};
use turbocord_plugin_host::*;

pub fn key(id: u64) -> Key {
    Key::new(InstanceId(1), Snowflake(id))
}

pub fn user(id: u64, name: &str) -> User {
    User { id: key(id), name: name.into(), bot: false, me: false }
}

pub fn message(id: u64, content: &str) -> Message {
    let author = user(50, "Alice");
    Message { id: key(id), channel: key(10), guild: Some(key(1)), author, content: content.into(), sent_at: 1_000 }
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn compile(dir: &Path) -> Vec<u8> {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("guests");
    std::fs::read(build::compile(dir, Some(&target)).unwrap()).unwrap()
}

/// One of the extensions of this repository, as it would be published.
pub fn extension(name: &str) -> Package {
    let dir = repository().join("extensions").join(name);
    let manifest = std::fs::read_to_string(dir.join("plugin.toml")).unwrap();
    Package::open(build::pack(&compile(&dir), &manifest).unwrap(), None).unwrap()
}

pub const ALL: &str = r#"["messages.read", "messages.deleted", "messages.send", "typing", "presence", "storage",
    "notifications", "commands", "ui.decorations", "http:api.example.com"]"#;

pub fn guest_module() -> &'static [u8] {
    static MODULE: OnceLock<Vec<u8>> = OnceLock::new();
    MODULE.get_or_init(|| compile(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/guest")))
}

pub fn guest_bytes(version: &str, permissions: &str) -> Vec<u8> {
    let manifest = format!(
        r#"
id = "guest"
name = "Guest"
version = "{version}"
description = "Misbehaves"
api = "0.1"
permissions = {permissions}
[[commands]]
name = "run"
description = "Run"
[[settings]]
key = "mode"
type = "choice"
default = "a"
label = "Mode"
options = [{{ value = "a", label = "A" }}, {{ value = "b", label = "B" }}]
"#
    );
    build::pack(guest_module(), &manifest).unwrap()
}

pub fn guest(permissions: &str) -> Package {
    Package::open(guest_bytes("1.0.0", permissions), None).unwrap()
}

pub struct Bench {
    pub host: PluginHost,
    pub actions: Arc<Mutex<Vec<Action>>>,
    pub dir: Arc<tempfile::TempDir>,
}

impl Bench {
    pub fn new() -> Self {
        Self::reopen(Arc::new(tempfile::tempdir().unwrap()))
    }

    pub fn reopen(dir: Arc<tempfile::TempDir>) -> Self {
        let actions = Arc::new(Mutex::new(Vec::new()));
        let seen = actions.clone();
        let config =
            HostConfig { dir: dir.path().join("plugins"), compiler: Compiler::InProcess, language: "en".into() };
        let host = PluginHost::new(config, move |_: &str, action: Action| seen.lock().unwrap().push(action)).unwrap();
        host.settle();
        Self { host, actions, dir }
    }

    /// Installs with everything it asks for.
    pub fn with(package: Package) -> Self {
        let bench = Self::new();
        bench.install(package);
        bench
    }

    pub fn install(&self, package: Package) -> PluginInfo {
        let consent: BTreeSet<_> = package.manifest.permissions.clone();
        self.host.install(package, &consent, Origin::File).unwrap()
    }

    /// Runs `/run <arguments>` of the test plugin and returns what it logged.
    pub fn run(&self, arguments: &str) -> Vec<String> {
        let (_, cursor) = self.host.logs(0);
        self.host.invoke("guest", "run", arguments, key(10), None).unwrap();
        self.host.settle();
        self.logs(cursor)
    }

    pub fn logs(&self, cursor: u64) -> Vec<String> {
        self.host.logs(cursor).0.into_iter().map(|l| l.text).collect()
    }

    pub fn dispatch(&self, event: Event) {
        self.host.dispatch(event);
        self.host.settle();
    }

    /// Whether a plugin keeps this message. Asks again for a while, because a
    /// loaded machine can miss the time limit.
    pub fn keeps(&self, message: Message, deleted_at: u64) -> bool {
        (0..50).any(|_| {
            self.host.settle();
            self.host.decide_delete(message.clone(), deleted_at) == DeleteDecision::Keep
        })
    }

    pub fn take_actions(&self) -> Vec<Action> {
        std::mem::take(&mut self.actions.lock().unwrap())
    }

    pub fn info(&self, plugin: &str) -> PluginInfo {
        self.host.get(plugin).unwrap()
    }
}

pub fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
