//! The application: instances, their connections, and one method per action.

mod actions;
mod admin;
mod call;
mod instances;
mod live;
mod messages;
mod people;
mod places;
mod read_all;
pub(crate) mod scribe;
mod shows;
mod video;

pub use call::{Backends, CallMeasures};
pub use instances::{LoginSession, LoginStep, QrStep};
pub use messages::{Outgoing, Unfinished};
pub use places::Forum;
pub use scribe::Wanted;
pub use video::{CODECS, CameraTest, SharedSounds, VideoFeed};

use crate::{
    Change, ChangeReceiver, Error, Hooks, InstanceId, Key, Language, Notice, Result, SecretStore, Settings, State,
    SystemKeyring, changes,
    clock::now_ms,
    config::ConfigFile,
    devtools::{DevTools, Stats},
    disk::{self, Disk, File},
    gif::{Favourites, Folder, GifError, GifItem, GifPage, GifProvider, GifSource, Giphy, InstanceGifs, Klipy},
    secrets::Secrets,
    state::{Connection, Fx, Instance, Work},
};
use instances::Link;
use parking_lot::{Mutex, RwLock};
use std::{
    collections::BTreeSet,
    collections::HashMap,
    future::Future,
    path::PathBuf,
    sync::{Arc, OnceLock, Weak},
    time::Duration,
};
use tokio::{
    runtime::{Handle, Runtime},
    sync::{Notify, mpsc},
};
use turbocord_client::{Rest, Token};

pub struct CoreConfig {
    /// Holds `config.toml` and `state.json`; created when missing.
    pub data_dir: PathBuf,
    /// Where the network runs. A small runtime is created without one.
    pub runtime: Option<Handle>,
    /// Language of the system, such as `fr` or `en-US`.
    pub locale: String,
    pub secrets: Arc<dyn SecretStore>,
    /// Where sound comes from and goes to, during calls.
    pub backends: Backends,
    /// Where pictures come from, and what decodes them.
    pub video: Arc<dyn turbocord_video::Backend>,
    /// Records the sound that goes with a shared screen.
    pub shared_sounds: SharedSounds,
    /// The codec that the user may download, for the same `video`.
    pub codec: turbocord_video::OpenH264,
}

impl CoreConfig {
    /// Uses the keyring of the system.
    pub fn new(data_dir: impl Into<PathBuf>, locale: impl Into<String>) -> Self {
        let data_dir = data_dir.into();
        let codec = video::codec(&data_dir);
        Self {
            video: video::system(&codec),
            shared_sounds: video::shared_sounds(),
            codec,
            data_dir,
            runtime: None,
            locale: locale.into(),
            secrets: Arc::new(SystemKeyring),
            backends: Arc::new(turbocord_audio::system),
        }
    }
}

/// The whole application. Cheap to clone; closes with its last clone.
///
/// Methods can be awaited from any executor: the work itself happens on the
/// network runtime, and goes on when the future is dropped.
#[derive(Clone)]
pub struct Core(Arc<Inner>);

/// Reaches the application without keeping it open, for what it holds itself.
#[derive(Clone)]
pub struct WeakCore(Weak<Inner>);

impl WeakCore {
    pub fn upgrade(&self) -> Option<Core> {
        self.0.upgrade().map(Core)
    }
}

pub(crate) struct Inner {
    state: RwLock<State>,
    links: Mutex<HashMap<InstanceId, Link>>,
    changes: changes::Sender,
    hooks: Arc<dyn Hooks>,
    rt: Handle,
    own_runtime: Mutex<Option<Runtime>>,
    locale: String,
    secrets: Arc<Secrets>,
    disk: Arc<Disk>,
    tools: Arc<DevTools>,
    typing: Arc<Notify>,
    mutes: Arc<Notify>,
    acks: Mutex<messages::Acks>,
    unsent: Mutex<HashMap<(Key, String), messages::Unsent>>,
    /// Where and when we last told that we are typing.
    typed: Mutex<Option<(Key, tokio::time::Instant)>>,
    http: OnceLock<reqwest::Client>,
    backends: Backends,
    video: Arc<dyn turbocord_video::Backend>,
    shared_sounds: SharedSounds,
    codec: turbocord_video::OpenH264,
    /// The videos on screen.
    feeds: Arc<video::Feeds>,
    /// Held while the sound system is asked for its devices.
    asking_devices: Arc<tokio::sync::Mutex<()>>,
    /// To the task that holds the call.
    calls: mpsc::UnboundedSender<call::Order>,
    live: Mutex<call::Live>,
    clips: live::Clips,
    /// What is said, for whoever writes it down.
    scribe: scribe::Shared,
}

impl Drop for Inner {
    fn drop(&mut self) {
        // Stops the tasks waiting for these, and leaves nothing unsaved.
        self.typing.notify_one();
        self.mutes.notify_one();
        self.disk.wake.notify_one();
        self.save();
        self.links.lock().clear();
        if let Some(runtime) = self.own_runtime.lock().take() {
            runtime.shutdown_background();
        }
    }
}

impl Core {
    /// Reads the saved state and connects the instances.
    pub async fn start(config: CoreConfig, hooks: Arc<dyn Hooks>) -> Result<(Self, ChangeReceiver)> {
        let own = match &config.runtime {
            Some(_) => None,
            None => Some(
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .thread_name("turbocord-net")
                    .enable_all()
                    .build()?,
            ),
        };
        let rt = config.runtime.or_else(|| own.as_ref().map(|r| r.handle().clone())).ok_or(Error::Interrupted)?;
        let opened = rt.spawn_blocking(move || Disk::open(config.data_dir)).await.map_err(|_| Error::Interrupted)?;
        let (disk, file, saved) = opened?;
        let tools = Arc::new(DevTools::default());
        tools.enable(file.settings.developer_mode);
        let mut state = State::default();
        (state.settings, state.saved) = (file.settings, saved);
        let highest = file.instances.iter().map(|i| i.id.0 + 1).max().unwrap_or(1);
        state.saved.next_instance = state.saved.next_instance.max(highest);
        state.instances = file.instances.into_iter().map(|i| Instance::new(i, Connection::Off)).collect();
        let (changes, receiver) = changes::channel();
        let (calls, orders) = mpsc::unbounded_channel();
        let core = Self(Arc::new(Inner {
            state: RwLock::new(state),
            links: Mutex::default(),
            changes,
            hooks,
            rt,
            own_runtime: Mutex::new(own),
            locale: config.locale,
            secrets: Arc::new(Secrets::new(config.secrets)),
            disk: Arc::new(disk),
            tools,
            typing: Arc::default(),
            mutes: Arc::default(),
            acks: Mutex::default(),
            unsent: Mutex::default(),
            typed: Mutex::default(),
            http: OnceLock::new(),
            backends: config.backends,
            video: config.video,
            shared_sounds: config.shared_sounds,
            codec: config.codec,
            feeds: Arc::default(),
            asking_devices: Arc::default(),
            calls,
            live: Mutex::default(),
            clips: live::Clips::default(),
            scribe: Arc::default(),
        }));
        core.0.rt.spawn(call::run(Arc::downgrade(&core.0), orders));
        core.0.start_tasks();
        Ok((core, receiver))
    }

    /// Looks at the state. Nothing changes meanwhile: be quick, and do not call
    /// other methods from there.
    pub fn read<R>(&self, f: impl FnOnce(&State) -> R) -> R {
        f(&self.0.state.read())
    }

    pub fn downgrade(&self) -> WeakCore {
        WeakCore(Arc::downgrade(&self.0))
    }

    /// The runtime of the network, to share it.
    pub fn runtime(&self) -> &Handle {
        &self.0.rt
    }

    /// Sends what is waiting, saves, and goes offline.
    pub async fn shutdown(&self) {
        let inner = self.0.clone();
        let _ = self
            .run(async move {
                inner.release();
                inner.hang_up().await;
                let _ = tokio::time::timeout(Duration::from_secs(3), inner.flush_acks()).await;
                inner.links.lock().clear();
                let _ = tokio::task::spawn_blocking(move || inner.save()).await;
            })
            .await;
    }

    /// Runs on the network runtime, whichever executor is waiting for it.
    pub(crate) async fn run<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static) -> Result<T> {
        self.0.rt.spawn(work).await.map_err(|_| Error::Interrupted)
    }

    /// Runs a request on one instance, and no other.
    async fn request<T, F>(&self, instance: InstanceId, f: impl FnOnce(Rest) -> F + Send + 'static) -> Result<T>
    where
        T: Send + 'static,
        F: Future<Output = turbocord_client::Result<T>> + Send + 'static,
    {
        let rest = self.0.rest(instance)?;
        Ok(self.run(f(rest)).await??)
    }

    // ---- Settings ----

    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let inner = &self.0;
        let (changed, sound) = {
            let mut state = inner.state.write();
            let before = state.settings.clone();
            f(&mut state.settings);
            inner.tools.enable(state.settings.developer_mode);
            // What is not wanted any more is not kept either.
            let (was, now) = (&before.features, state.settings.features.clone());
            let mut places = BTreeSet::new();
            if was.keep_deleted && !now.keep_deleted {
                places.extend(state.forget_ghosts());
            }
            if was.keep_edits && !now.keep_edits {
                places.extend(state.forget_edits());
            }
            inner.changes.send(places.into_iter().map(Change::Messages), []);
            let ringing = before.notifications != state.settings.notifications;
            (before != state.settings, ringing || before.voice != state.settings.voice)
        };
        if sound {
            inner.order(call::Order::Refresh);
        }
        if changed {
            inner.disk.changed(File::Config);
            inner.changes.send([Change::Settings], []);
            inner.sync();
        }
    }

    /// Keeps something only the interface understands, such as the position of its window.
    pub fn set_interface_state(&self, value: serde_json::Value) {
        let mut state = self.0.state.write();
        if state.saved.interface != value {
            state.saved.interface = value;
            self.0.disk.changed(File::State);
        }
    }

    // ---- Developer mode ----

    pub fn devtools(&self) -> &DevTools {
        &self.0.tools
    }

    pub fn stats(&self) -> Stats {
        let links = self.0.links.lock();
        let network = |id| links.get(&id).map(|l| l.gateway.counters());
        self.0.tools.stats(&self.0.state.read(), network)
    }

    /// The limits an instance announced and that still count.
    pub fn rate_limits(&self, instance: InstanceId) -> Vec<turbocord_client::RateLimit> {
        self.0.links.lock().get(&instance).map(|l| l.rest.rate_limits()).unwrap_or_default()
    }

    /// Time of the last exchange with the gateway of an instance.
    pub fn latency(&self, instance: InstanceId) -> Option<Duration> {
        self.0.links.lock().get(&instance)?.gateway.counters().latency
    }

    // ---- GIFs ----

    /// Keeps the key of a provider in the keyring, or forgets it.
    pub async fn set_gif_key(&self, source: GifSource, key: Option<String>) -> Result<()> {
        if !source.needs_key() {
            return Err(Error::NotFound);
        }
        let key = key.map(|k| Token::new(&k)).transpose()?;
        let inner = self.0.clone();
        self.run(async move {
            let (secrets, given) = (inner.secrets.clone(), key.is_some());
            let stored = tokio::task::spawn_blocking(move || match key {
                Some(key) => secrets.set(source.secret_name(), &key),
                None => secrets.delete(source.secret_name()),
            });
            let _ = stored.await;
            inner.check_secrets();
            let keys = &mut inner.state.write().gif_keys;
            if given {
                _ = keys.insert(source)
            } else {
                _ = keys.remove(&source)
            }
            inner.changes.send([Change::Settings], []);
        })
        .await
    }

    /// The sources to offer, in order. The first one belongs to the server of
    /// `instance`, when it has a search.
    pub fn gif_sources(&self, instance: Option<InstanceId>) -> Vec<GifSource> {
        self.read(|state| {
            let wanted = &state.settings.gifs;
            let own = instance.filter(|id| {
                wanted.instance && state.instance(*id).is_some_and(|i| i.config.endpoints.quirks.gif_search)
            });
            let mut sources: Vec<_> = own.map(GifSource::Instance).into_iter().collect();
            let has = |s| state.gif_keys.contains(&s);
            for (source, enabled) in [
                (GifSource::Klipy, wanted.klipy && has(GifSource::Klipy)),
                (GifSource::Giphy, wanted.giphy && has(GifSource::Giphy)),
                (GifSource::Favourites, wanted.favourites),
                (GifSource::Folder, wanted.folder.is_some()),
            ] {
                sources.extend(enabled.then_some(source));
            }
            sources
        })
    }

    /// Popular GIFs of a source when `query` is empty.
    pub async fn gifs(&self, source: GifSource, query: &str, cursor: u32) -> Result<GifPage, GifError> {
        let (inner, query) = (self.0.clone(), query.trim().to_owned());
        let page = self.run(async move { inner.gif_provider(source).await?.page(&query, cursor).await });
        page.await.unwrap_or(Err(GifError::Unavailable))
    }

    /// Asks every source at once; the failure of one does not hide the others.
    pub async fn all_gifs(
        &self,
        instance: Option<InstanceId>,
        query: &str,
    ) -> Vec<(GifSource, Result<GifPage, GifError>)> {
        let sources = self.gif_sources(instance).into_iter();
        futures::future::join_all(sources.map(|s| async move { (s, self.gifs(s, query, 0).await) })).await
    }

    /// Adds a GIF to the favourites, or takes it out.
    pub fn toggle_gif_favourite(&self, gif: &GifItem) {
        const MAX_FAVOURITES: usize = 1000;
        let mut state = self.0.state.write();
        let list = &mut state.saved.gif_favourites;
        let before = list.len();
        list.retain(|g| (g.source, &g.id) != (gif.source, &gif.id));
        if list.len() == before {
            list.push(gif.clone());
            let excess = list.len().saturating_sub(MAX_FAVOURITES);
            list.drain(..excess);
        }
        drop(state);
        self.0.disk.changed(File::State);
        self.0.changes.send([Change::Settings], []);
    }

    /// Puts an emoji first among the recent ones.
    pub fn used_emoji(&self, emoji: &str) {
        const MAX_RECENT: usize = 40;
        let recent = &mut self.0.state.write().saved.recent_emojis;
        recent.retain(|e| e != emoji);
        recent.insert(0, emoji.to_owned());
        recent.truncate(MAX_RECENT);
        self.0.disk.changed(File::State);
    }
}

impl Inner {
    fn start_tasks(self: &Arc<Self>) {
        let ids: Vec<_> = {
            let state = self.state.read();
            state.instances.iter().filter(|i| i.config.connect).map(|i| i.id()).collect()
        };
        for id in ids {
            self.rt.spawn(Self::connect(self.clone(), id));
        }
        let (inner, disk) = (Arc::downgrade(self), self.disk.clone());
        self.rt.spawn(async move {
            loop {
                disk.wake.notified().await;
                tokio::time::sleep(disk::DELAY).await;
                let Some(inner) = inner.upgrade() else { break };
                let _ = tokio::task::spawn_blocking(move || inner.save()).await;
            }
        });

        let (inner, typing) = (Arc::downgrade(self), self.typing.clone());
        self.rt.spawn(async move {
            // Sleeps until someone types, then until they stop.
            loop {
                typing.notified().await;
                loop {
                    let Some(next) = expire(&inner) else { return };
                    let Some(at) = next else { break };
                    tokio::time::sleep_until(at.into()).await;
                }
            }
        });

        let (inner, mutes) = (Arc::downgrade(self), self.mutes.clone());
        self.rt.spawn(async move {
            // Sleeps until a mute is set, then until it ends.
            loop {
                let next = match inner.upgrade() {
                    Some(inner) => {
                        let (mute, (ended, status)) =
                            inner.update(|state, fx| (state.expire_mutes(fx), state.expire_statuses(fx)));
                        for instance in ended {
                            let core = Core(inner.clone());
                            inner.rt.spawn(async move {
                                let status = core.read(|s| s.instance(instance).and_then(|i| i.account.status));
                                // Another device may do the same: nothing to say when it fails.
                                let _ = core
                                    .set_status(instance, status.unwrap_or(turbocord_model::Status::Online), None)
                                    .await;
                            });
                        }
                        mute.into_iter().chain(status).min()
                    }
                    None => return,
                };
                let Some(until) = next else {
                    mutes.notified().await;
                    continue;
                };
                // Computers sleep: look at the clock rather than trust a single long wait.
                let left = Duration::from_millis(until.saturating_sub(now_ms()).min(3_600_000));
                let _ = tokio::time::timeout(left, mutes.notified()).await;
            }
        });

        let inner = Arc::downgrade(self);
        let secrets = self.secrets.clone();
        self.rt.spawn_blocking(move || {
            for source in [GifSource::Klipy, GifSource::Giphy] {
                // Without any key there is no reason to touch the keyring twice.
                if secrets.get(source.secret_name()).is_some()
                    && let Some(inner) = inner.upgrade()
                {
                    inner.state.write().gif_keys.insert(source);
                    inner.changes.send([Change::Settings], []);
                }
            }
            if let Some(inner) = inner.upgrade() {
                inner.check_secrets();
            }
        });
    }

    fn save(&self) {
        let read = |config: bool, saved: bool| {
            let state = self.state.read();
            let config = config.then(|| ConfigFile {
                settings: state.settings.clone(),
                instances: state.instances.iter().map(|i| i.config.clone()).collect(),
            });
            (config, saved.then(|| state.saved.clone()))
        };
        if let Err(e) = self.disk.save(read) {
            tracing::error!("could not save: {e}");
            self.changes.send([], [Notice::SaveFailed]);
        }
    }

    fn rest(&self, instance: InstanceId) -> Result<Rest> {
        if let Some(link) = self.links.lock().get(&instance) {
            return Ok(link.rest.clone());
        }
        Err(if self.state.read().instance(instance).is_some() { Error::LoggedOut } else { Error::UnknownInstance })
    }

    /// Changes the state, then does what follows from it.
    fn update<R>(self: &Arc<Self>, f: impl FnOnce(&mut State, &mut Fx) -> R) -> R {
        let mut fx = Fx::default();
        let result = f(&mut self.state.write(), &mut fx);
        self.finish(fx);
        result
    }

    fn finish(self: &Arc<Self>, fx: Fx) {
        self.changes.send(fx.changes, fx.notices);
        for (channel, user) in fx.stopped {
            self.hooks.on_typing_stop(channel, user);
        }
        let mut sync = false;
        for work in fx.work {
            match work {
                Work::Ack(channel, message) => self.queue_ack(channel, message),
                Work::FetchChannel(channel) => {
                    let inner = self.clone();
                    self.rt.spawn(async move { inner.fetch_channel(channel).await });
                }
                Work::Typing => self.typing.notify_one(),
                Work::Mutes => self.mutes.notify_one(),
                Work::Sync => sync = true,
                Work::Account(id) => {
                    let inner = self.clone();
                    self.rt.spawn(async move { inner.fetch_account(id).await });
                }
            }
        }
        if sync {
            self.sync();
        }
    }

    /// Tells the interface once the keyring stops working.
    fn check_secrets(&self) {
        let degraded = self.secrets.degraded();
        let mut state = self.state.write();
        if state.secrets_for_session_only != degraded {
            state.secrets_for_session_only = degraded;
            drop(state);
            self.changes.send([Change::Secrets], []);
        }
    }

    /// The language to ask servers for. Connections keep the one they started with.
    fn locale(&self) -> String {
        match self.state.read().settings.language {
            Language::French => "fr".into(),
            Language::English => "en-US".into(),
            Language::System => self.locale.clone(),
        }
    }

    /// The client of GIF providers, made when first needed.
    fn http(&self) -> Result<reqwest::Client, GifError> {
        if let Some(http) = self.http.get() {
            return Ok(http.clone());
        }
        // Their addresses contain the key: no other server may see them.
        let http = reqwest::Client::builder()
            .user_agent(turbocord_client::USER_AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .build()
            .map_err(|_| GifError::Network)?;
        Ok(self.http.get_or_init(|| http).clone())
    }

    async fn gif_provider(self: Arc<Self>, source: GifSource) -> Result<Box<dyn GifProvider>, GifError> {
        let (settings, favourites) = {
            let state = self.state.read();
            let favourites =
                if source == GifSource::Favourites { state.saved.gif_favourites.clone() } else { Vec::new() };
            (state.settings.clone(), favourites)
        };
        let french = self.locale().starts_with("fr");
        let safe = settings.gifs.safe;
        // A stand-in for the providers, to try the picker without a key of theirs.
        let stand_in = std::env::var("TURBOCORD_DEV_GIFS").ok().filter(|_| cfg!(debug_assertions));
        let base = |url: &str| url::Url::parse(stand_in.as_deref().unwrap_or(url)).map_err(|_| GifError::Unavailable);
        Ok(match source {
            GifSource::Instance(instance) => {
                Box::new(InstanceGifs { instance, rest: self.rest(instance).map_err(|_| GifError::Unavailable)? })
            }
            GifSource::Favourites => Box::new(Favourites(favourites)),
            GifSource::Folder => Box::new(Folder(settings.gifs.folder.ok_or(GifError::Folder)?)),
            GifSource::Klipy | GifSource::Giphy => {
                let secrets = self.secrets.clone();
                let key = tokio::task::spawn_blocking(move || secrets.get(source.secret_name()));
                let key = key.await.ok().flatten().ok_or(GifError::NoKey)?;
                let http = self.http()?;
                if source == GifSource::Klipy {
                    let locale = if french { "fr_FR" } else { "en_US" };
                    Box::new(Klipy { http, key, base: base(Klipy::BASE)?, locale, safe })
                } else {
                    let language = if french { "fr" } else { "en" };
                    Box::new(Giphy { http, key, base: base(Giphy::BASE)?, language, safe })
                }
            }
        })
    }
}

/// Outer `None` once the application closed.
fn expire(inner: &Weak<Inner>) -> Option<Option<std::time::Instant>> {
    let inner = inner.upgrade()?;
    Some(inner.update(|state, fx| state.expire_typing(fx)))
}
