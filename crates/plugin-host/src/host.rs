use crate::{
    dev::Watcher,
    engine::{Compiler, Runtime},
    event::{Action, Decoration, DeleteDecision, Event, Message, Services, Target},
    files::{self, Fault, Origin, Saved},
    guest::LogLevel,
    manifest::{Manifest, Permission, Setting, Value},
    outputs::Outputs,
    package::{Package, PackageError},
    worker::{Job, Verdict, Worker},
};
use parking_lot::{Mutex, RwLock};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use turbocord_model::Key;

const MAX_LOGS: usize = 1_000;
/// Events waiting for a slow plugin; further ones are lost.
const MAX_PENDING: usize = 1_024;
/// How long the network side may be held by the decision about a message.
const DELETE_BUDGET: Duration = Duration::from_millis(100);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no plugin `{0}` is installed")]
    NotInstalled(String),
    #[error("the user has not accepted: {}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "))]
    ConsentRequired(Vec<Permission>),
    /// Uninstalling the other one first is the way to accept the new origin.
    #[error("a plugin with this identifier is installed from elsewhere")]
    OtherOrigin,
    #[error("the plugin cannot be loaded: {0}")]
    Load(String),
    #[error("no such setting, or value out of range")]
    InvalidSetting,
    #[error("no such command, or the plugin is stopped")]
    InvalidCommand,
    #[error(transparent)]
    Package(#[from] PackageError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("cannot follow the folder: {0}")]
    Watch(#[from] notify::Error),
}

pub struct HostConfig {
    /// Directory private to the application.
    pub dir: PathBuf,
    pub compiler: Compiler,
    /// `fr` or `en`.
    pub language: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Stats {
    pub calls: u64,
    pub total: Duration,
    pub longest: Duration,
    /// Linear memory in use, in bytes.
    pub memory: usize,
    pub failures: u32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LogEntry {
    pub plugin: String,
    /// Milliseconds since the Unix epoch.
    pub time: u64,
    pub level: LogLevel,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct PluginInfo {
    pub manifest: Arc<Manifest>,
    pub enabled: bool,
    /// Why it was disabled, when it was not by the user.
    pub fault: Option<Fault>,
    pub origin: Origin,
    pub sha256: String,
    /// Current value of each setting of the manifest.
    pub settings: BTreeMap<String, Value>,
    pub stats: Stats,
}

struct Record {
    manifest: Arc<Manifest>,
    saved: Saved,
    stats: Stats,
}

impl Record {
    fn value(&self, setting: &Setting) -> Value {
        let saved = self.saved.settings.get(&setting.key).filter(|v| setting.accepts(v));
        saved.cloned().unwrap_or_else(|| setting.default_value())
    }

    fn info(&self) -> PluginInfo {
        PluginInfo {
            manifest: self.manifest.clone(),
            enabled: self.saved.enabled,
            fault: self.saved.fault.clone(),
            origin: self.saved.origin.clone(),
            sha256: self.saved.sha256.clone(),
            settings: self.manifest.settings.iter().map(|s| (s.key.clone(), self.value(s))).collect(),
            stats: self.stats,
        }
    }
}

/// What the plugin thread and the callers of [`PluginHost`] have in common.
pub(crate) struct Shared {
    pub dir: PathBuf,
    pub compiler: Compiler,
    pub services: Box<dyn Services>,
    pub language: Mutex<String>,
    pub outputs: RwLock<Outputs>,
    /// Union of the events some running plugin wants, see `Permission::bit`.
    pub interest: AtomicU32,
    /// Events in the queue.
    pub pending: AtomicUsize,
    /// A decision was abandoned and the plugin thread has not caught up: do
    /// not make the network side wait again for each message of a bulk deletion.
    pub late: AtomicBool,
    plugins: Mutex<BTreeMap<String, Record>>,
    logs: Mutex<(u64, VecDeque<LogEntry>)>,
    requests: AtomicU64,
    /// Created with the first plugin: without any, the engine costs nothing.
    runtime: Mutex<Option<Arc<Runtime>>>,
}

impl Shared {
    pub fn runtime(&self) -> Result<Arc<Runtime>, String> {
        let mut runtime = self.runtime.lock();
        if let Some(runtime) = &*runtime {
            return Ok(runtime.clone());
        }
        let created = Arc::new(Runtime::new().map_err(|e| format!("{e:#}"))?);
        Ok(runtime.insert(created).clone())
    }

    pub fn setting(&self, plugin: &str, setting: &Setting) -> Value {
        self.plugins.lock().get(plugin).map_or_else(|| setting.default_value(), |r| r.value(setting))
    }

    pub fn log(&self, entry: LogEntry) {
        let (next, entries) = &mut *self.logs.lock();
        if entries.len() == MAX_LOGS {
            entries.pop_front();
        }
        entries.push_back(entry);
        *next += 1;
    }

    pub fn next_request(&self) -> u64 {
        self.requests.fetch_add(1, Ordering::Relaxed)
    }

    pub fn record_call(&self, plugin: &str, elapsed: Duration, memory: usize, failed: bool) {
        if let Some(record) = self.plugins.lock().get_mut(plugin) {
            let stats = &mut record.stats;
            stats.calls += 1;
            stats.total += elapsed;
            stats.longest = stats.longest.max(elapsed);
            stats.memory = memory;
            stats.failures += failed as u32;
        }
    }

    pub fn is_installed(&self, plugin: &str) -> bool {
        self.plugins.lock().contains_key(plugin)
    }

    /// The version that should be running, if any.
    pub fn wanted(&self, plugin: &str) -> Option<(Arc<Manifest>, String)> {
        let plugins = self.plugins.lock();
        let record = plugins.get(plugin).filter(|r| r.saved.enabled)?;
        Some((record.manifest.clone(), record.saved.sha256.clone()))
    }

    pub fn stop(&self, plugin: &str, fault: Fault) {
        if let Some(record) = self.plugins.lock().get_mut(plugin) {
            record.saved.enabled = false;
            record.saved.fault = Some(fault);
        }
        self.save(plugin);
    }

    pub fn save(&self, plugin: &str) {
        let Some(saved) = self.plugins.lock().get(plugin).map(|r| r.saved.clone()) else { return };
        if let Err(e) = saved.write(&self.dir.join(plugin)) {
            tracing::warn!(plugin, "cannot save the state of the plugin: {e}");
        }
    }
}

pub(crate) struct Inner {
    shared: Arc<Shared>,
    jobs: Sender<Job>,
    /// Installations and removals happen one at a time.
    installing: Mutex<()>,
}

/// Runs plugins on one thread of its own, asleep when nothing happens.
///
/// Methods return at once unless their documentation says otherwise.
pub struct PluginHost {
    inner: Arc<Inner>,
    watcher: Mutex<Option<Watcher>>,
    worker: Option<JoinHandle<()>>,
}

impl PluginHost {
    /// Reads the installed plugins and starts those that are enabled, in the
    /// background. Reads files.
    pub fn new(config: HostConfig, services: impl Services) -> Result<Self, Error> {
        files::create_private_dir(&config.dir)?;
        let plugins = read_installed(&config.dir)?;
        let enabled: Vec<_> = plugins.iter().filter(|(_, r)| r.saved.enabled).map(|(id, _)| id.clone()).collect();
        let shared = Arc::new(Shared {
            dir: config.dir,
            compiler: config.compiler,
            services: Box::new(services),
            language: Mutex::new(config.language),
            outputs: RwLock::default(),
            interest: AtomicU32::new(0),
            pending: AtomicUsize::new(0),
            late: AtomicBool::new(false),
            plugins: Mutex::new(plugins),
            logs: Mutex::default(),
            requests: AtomicU64::new(1),
            runtime: Mutex::new(None),
        });
        let (jobs, queue) = mpsc::channel();
        let worker = Worker::new(shared.clone(), jobs.clone());
        let worker = thread::Builder::new().name("plugins".into()).spawn(move || worker.run(queue))?;
        let inner = Arc::new(Inner { shared, jobs, installing: Mutex::new(()) });
        for id in enabled {
            inner.post(Job::Apply(id));
        }
        Ok(Self { inner, watcher: Mutex::new(None), worker: Some(worker) })
    }

    // ---- Management ---------------------------------------------------------

    pub fn list(&self) -> Vec<PluginInfo> {
        self.inner.shared.plugins.lock().values().map(Record::info).collect()
    }

    pub fn get(&self, plugin: &str) -> Option<PluginInfo> {
        self.inner.shared.plugins.lock().get(plugin).map(Record::info)
    }

    /// Permissions of this package the user has not accepted yet: all of them
    /// for a new plugin, usually none for an update.
    pub fn missing_consent(&self, package: &Package) -> Vec<Permission> {
        self.inner.missing(package, &BTreeSet::new())
    }

    /// Installs or updates a plugin, keeping its settings, storage and whether
    /// it is enabled; a new one starts right away. `consent` is what the user
    /// just accepted. Blocks for the compilation, up to a few seconds.
    pub fn install(
        &self,
        package: Package,
        consent: &BTreeSet<Permission>,
        origin: Origin,
    ) -> Result<PluginInfo, Error> {
        let info = self.inner.install(package, consent, origin)?;
        self.follow()?;
        Ok(info)
    }

    /// Deletes the plugin with its settings and storage. Blocks for a moment.
    pub fn uninstall(&self, plugin: &str) -> Result<(), Error> {
        let _one = self.inner.installing.lock();
        self.inner.shared.plugins.lock().remove(plugin).ok_or_else(|| Error::NotInstalled(plugin.into()))?;
        self.inner.post(Job::Apply(plugin.into()));
        self.inner.settle();
        self.follow()
    }

    pub fn set_enabled(&self, plugin: &str, enabled: bool) -> Result<(), Error> {
        self.inner.change(plugin, |record| {
            record.saved.enabled = enabled;
            record.saved.fault = None;
            Ok(())
        })?;
        self.inner.post(Job::Apply(plugin.into()));
        Ok(())
    }

    pub fn set_setting(&self, plugin: &str, key: &str, value: Value) -> Result<(), Error> {
        self.inner.change(plugin, |record| {
            record.manifest.setting(key).filter(|s| s.accepts(&value)).ok_or(Error::InvalidSetting)?;
            record.saved.settings.insert(key.into(), value);
            Ok(())
        })?;
        self.inner.post(Job::Settings(Some(plugin.into())));
        Ok(())
    }

    pub fn set_language(&self, language: &str) {
        *self.inner.shared.language.lock() = language.into();
        self.inner.post(Job::Settings(None));
    }

    /// Installs the current content of the folder of a plugin under
    /// development. Blocks like [`PluginHost::install`].
    pub fn reload(&self, plugin: &str) -> Result<PluginInfo, Error> {
        self.inner.reload(plugin)
    }

    /// While on, plugins installed from a folder are reloaded when their
    /// `plugin.wasm` changes. Nothing is watched while off.
    pub fn set_dev_mode(&self, on: bool) -> Result<(), Error> {
        *self.watcher.lock() = if on { Some(self.watch()?) } else { None };
        Ok(())
    }

    fn follow(&self) -> Result<(), Error> {
        let mut watcher = self.watcher.lock();
        if watcher.is_some() {
            *watcher = Some(self.watch()?);
        }
        Ok(())
    }

    fn watch(&self) -> Result<Watcher, Error> {
        let plugins = self.inner.shared.plugins.lock();
        let folders = plugins.iter().filter_map(|(id, record)| match &record.saved.origin {
            Origin::Folder(folder) => Some((id.clone(), folder.clone())),
            _ => None,
        });
        Ok(Watcher::new(folders.collect(), Arc::downgrade(&self.inner))?)
    }

    // ---- Events -------------------------------------------------------------

    /// Whether some running plugin would receive events covered by this
    /// permission. Saves the caller from building events nobody wants.
    pub fn wants(&self, permission: &Permission) -> bool {
        self.inner.shared.interest.load(Ordering::Relaxed) & permission.bit() != 0
    }

    pub fn dispatch(&self, event: Event) {
        let shared = &self.inner.shared;
        if !self.wants(&event.permission()) {
            return;
        }
        if shared.pending.fetch_add(1, Ordering::Relaxed) >= MAX_PENDING {
            shared.pending.fetch_sub(1, Ordering::Relaxed);
            tracing::debug!("plugins are too slow, an event was lost");
            return;
        }
        self.inner.post(Job::Event(event));
    }

    /// Runs a command the user just typed. This is what authorizes the plugin
    /// to send one message: never call it for anything but a user action.
    pub fn invoke(
        &self,
        plugin: &str,
        name: &str,
        arguments: &str,
        channel: Key,
        guild: Option<Key>,
    ) -> Result<(), Error> {
        let (manifest, _) = self.inner.shared.wanted(plugin).ok_or(Error::InvalidCommand)?;
        if !manifest.commands.iter().any(|c| c.name == name) {
            return Err(Error::InvalidCommand);
        }
        let (plugin, name, arguments) = (plugin.into(), name.into(), arguments.into());
        self.inner.post(Job::Command { plugin, name, arguments, channel, guild });
        Ok(())
    }

    /// Asks the plugins what to do with a deleted message. Returns at once when
    /// none of them cares, else within 100 ms: without an answer the message goes.
    ///
    /// Must not be called from [`Services::act`].
    pub fn decide_delete(&self, message: Message, deleted_at: u64) -> DeleteDecision {
        let shared = &self.inner.shared;
        if !self.wants(&Permission::MessagesDeleted) || shared.late.load(Ordering::SeqCst) {
            return DeleteDecision::Remove;
        }
        let (answer, decision) = mpsc::sync_channel(1);
        let verdict = Arc::new(Verdict { claimed: AtomicBool::new(false), answer });
        self.inner.post(Job::Delete { message, deleted_at, verdict: verdict.clone() });
        match decision.recv_timeout(DELETE_BUDGET) {
            Ok(decision) => decision,
            Err(RecvTimeoutError::Disconnected) => DeleteDecision::Remove,
            Err(RecvTimeoutError::Timeout) => {
                // Set before claiming: whoever finds the claim resets it.
                shared.late.store(true, Ordering::SeqCst);
                if verdict.claimed.swap(true, Ordering::SeqCst) {
                    // The answer was already on its way.
                    shared.late.store(false, Ordering::SeqCst);
                    decision.recv().unwrap_or(DeleteDecision::Remove)
                } else {
                    DeleteDecision::Remove
                }
            }
        }
    }

    // ---- Results ------------------------------------------------------------

    /// What plugins add to a target. Cheap enough for each frame.
    pub fn decorations(&self, target: Target) -> Vec<Arc<Decoration>> {
        self.inner.shared.outputs.read().get(&target)
    }

    /// Lines written since `cursor` (0 at first), and the next cursor. Only the
    /// last thousand are kept.
    pub fn logs(&self, cursor: u64) -> (Vec<LogEntry>, u64) {
        let (next, entries) = &*self.inner.shared.logs.lock();
        let new = next.saturating_sub(cursor).min(entries.len() as u64) as usize;
        (entries.range(entries.len() - new..).cloned().collect(), *next)
    }

    /// Waits until everything asked so far is done. Must not be called from
    /// [`Services::act`].
    pub fn settle(&self) {
        self.inner.settle();
    }
}

impl Drop for PluginHost {
    fn drop(&mut self) {
        self.watcher.get_mut().take();
        self.inner.post(Job::Stop);
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            // Storage is written there.
            let _ = worker.join();
        }
    }
}

impl Inner {
    fn post(&self, job: Job) {
        // The thread only ends with the host.
        let _ = self.jobs.send(job);
    }

    fn settle(&self) {
        let (done, wait) = mpsc::sync_channel(1);
        self.post(Job::Barrier(done));
        let _ = wait.recv();
    }

    fn change(&self, plugin: &str, f: impl FnOnce(&mut Record) -> Result<(), Error>) -> Result<(), Error> {
        f(self.shared.plugins.lock().get_mut(plugin).ok_or_else(|| Error::NotInstalled(plugin.into()))?)
    }

    fn missing(&self, package: &Package, consent: &BTreeSet<Permission>) -> Vec<Permission> {
        let plugins = self.shared.plugins.lock();
        let granted = plugins.get(&package.manifest.id).map(|r| &r.saved.granted);
        let wanted = package.manifest.permissions.iter();
        wanted.filter(|p| !consent.contains(p) && granted.is_none_or(|g| !g.contains(p))).cloned().collect()
    }

    fn install(&self, package: Package, consent: &BTreeSet<Permission>, origin: Origin) -> Result<PluginInfo, Error> {
        let _one = self.installing.lock();
        let id = package.manifest.id.clone();
        let former = self.shared.plugins.lock().get(&id).map(|r| r.saved.clone());
        // The name of a plugin must not be enough to inherit its permissions and data.
        if former.as_ref().is_some_and(|f| !same_origin(&f.origin, &origin)) {
            return Err(Error::OtherOrigin);
        }
        let missing = self.missing(&package, consent);
        if !missing.is_empty() {
            return Err(Error::ConsentRequired(missing));
        }
        let dir = self.shared.dir.join(&id);
        files::create_private_dir(&dir)?;
        files::write(&dir.join(format!("{}.wasm", package.sha256)), &package.bytes)?;
        if let Err(reason) = self.check_code(&dir, &package.sha256) {
            match former {
                Some(former) => former.clean(&dir),
                None => std::fs::remove_dir_all(&dir)?,
            }
            return Err(Error::Load(reason));
        }
        let saved = {
            let mut plugins = self.shared.plugins.lock();
            // Read again: the user may have changed a setting during the compilation.
            let former = plugins.remove(&id).map(|r| r.saved);
            let saved = Saved {
                sha256: package.sha256,
                granted: package.manifest.permissions.clone(),
                origin,
                // A version that failed deserves a new chance once replaced.
                enabled: former.as_ref().is_none_or(|f| f.enabled || f.fault.is_some()),
                settings: former.map(|f| f.settings).unwrap_or_default(),
                fault: None,
            };
            let manifest = Arc::new(package.manifest);
            plugins.insert(id.clone(), Record { manifest, saved: saved.clone(), stats: Stats::default() });
            saved
        };
        self.post(Job::Apply(id.clone()));
        self.settle();
        // Only here: at any other time the next version may be on its way to the disk.
        saved.clean(&dir);
        self.shared.plugins.lock().get(&id).map(Record::info).ok_or(Error::NotInstalled(id))
    }

    /// Compiles here rather than on the plugin thread, which keeps serving the others.
    fn check_code(&self, dir: &Path, sha256: &str) -> Result<(), String> {
        let runtime = self.shared.runtime()?;
        let component = runtime.component(dir, sha256, &self.shared.compiler)?;
        runtime.linker.instantiate_pre(&component).map(drop).map_err(|e| format!("{e:#}"))
    }

    pub fn reload(&self, plugin: &str) -> Result<PluginInfo, Error> {
        let origin = self.shared.plugins.lock().get(plugin).map(|r| r.saved.origin.clone());
        match origin {
            Some(Origin::Folder(folder)) => {
                let package = Package::from_folder(&folder)?;
                self.install(package, &BTreeSet::new(), Origin::Folder(folder))
            }
            _ => Err(Error::NotInstalled(plugin.into())),
        }
    }

    /// Reloads after a change on disk; the plugin console tells the outcome.
    pub fn reload_logged(&self, plugin: &str) {
        let (level, text) = match self.reload(plugin) {
            Ok(info) if info.fault.is_none() => (LogLevel::Info, format!("reloaded {}", info.manifest.version)),
            Ok(info) => (LogLevel::Error, format!("reloaded, but: {:?}", info.fault)),
            Err(e) => (LogLevel::Error, format!("not reloaded: {e}")),
        };
        self.shared.log(LogEntry { plugin: plugin.into(), time: crate::guest::now(), level, text });
        self.shared.services.act(plugin, Action::Logged);
    }
}

fn same_origin(a: &Origin, b: &Origin) -> bool {
    match (a, b) {
        (Origin::Repository { repo: a, .. }, Origin::Repository { repo: b, .. }) => a.eq_ignore_ascii_case(b),
        (a, b) => a == b,
    }
}

fn read_installed(dir: &Path) -> Result<BTreeMap<String, Record>, Error> {
    let mut plugins = BTreeMap::new();
    for entry in std::fs::read_dir(dir)?.flatten() {
        let Ok(id) = entry.file_name().into_string() else { continue };
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let record = Saved::read(&path).map_err(Error::from).and_then(|saved| {
            let bytes = std::fs::read(path.join(format!("{}.wasm", saved.sha256)))?;
            let package = Package::open(bytes, Some(&saved.sha256))?;
            // Also guards against a hand-edited state granting less than the code expects.
            let missing: Vec<_> = package.manifest.permissions.difference(&saved.granted).cloned().collect();
            if !missing.is_empty() {
                return Err(Error::ConsentRequired(missing));
            }
            Ok(Record { manifest: Arc::new(package.manifest), saved, stats: Stats::default() })
        });
        match record {
            Ok(record) if record.manifest.id == id => {
                plugins.insert(id, record);
            }
            Ok(_) => tracing::warn!("the plugin in {} has another identifier and is ignored", path.display()),
            Err(e) => tracing::warn!("the plugin in {} is ignored: {e}", path.display()),
        }
    }
    Ok(plugins)
}
