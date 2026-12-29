//! New versions of TurboCord and of its extensions: when to look, what is known,
//! and starting again on the new one.

use crate::{
    bridge::Batch,
    format,
    i18n::{Translate, updates as t},
    plugins::Plugins,
    shared::{AppExt, on_network, sleep},
};
use gpui_kit::{App, Context, Entity, Global, SharedString, Task, prelude::*};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use turbocord_core::Change;
use turbocord_ui::overlay::{Banner, BannerKind};
use turbocord_update::{AppUpdater, Check, Error, Fetcher, Installation, Manual, Repo, Update, next_check};

/// Starting is busy enough.
const FIRST: Duration = Duration::from_secs(15);
/// Between two looks at the progress of a download.
const STEP: Duration = Duration::from_millis(500);

pub fn repository() -> Repo {
    env!("CARGO_PKG_REPOSITORY").parse().expect("the address of the project on GitHub")
}

pub fn current() -> semver::Version {
    semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("the version of a Cargo package")
}

/// Reads releases, for the application and its extensions. `None` when the
/// system lets no client be made.
pub fn fetcher(cx: &App) -> Option<Fetcher> {
    cx.try_global::<Updates>().map(|u| u.fetcher.clone())
}

/// What is known of the last version.
#[derive(Clone)]
pub enum State {
    NotChecked,
    /// No key is built in: nothing is ever asked.
    Disabled,
    Checking,
    UpToDate,
    Available(Update),
    Downloading {
        version: semver::Version,
        done: Arc<AtomicU64>,
        total: u64,
    },
    Ready(semver::Version),
    Manual {
        version: semver::Version,
        reason: Manual,
        url: String,
    },
    Rejected(semver::Version),
    Failed,
}

pub struct Updater {
    updater: AppUpdater,
    pub state: State,
    pub notes: Option<String>,
    checked: Option<SystemTime>,
    /// Looked at once the window is gone.
    restart: Arc<AtomicBool>,
    /// The banner was closed.
    dismissed: bool,
    next: Task<()>,
}

struct Updates {
    updater: Entity<Updater>,
    /// Apart from the updater, which is busy when it asks for extensions.
    fetcher: Fetcher,
}

impl Global for Updates {}

pub fn updater(cx: &App) -> Option<Entity<Updater>> {
    cx.try_global::<Updates>().map(|u| u.updater.clone())
}

pub fn init(installation: Installation, restart: Arc<AtomicBool>, cache: &Path, cx: &mut App) {
    let http = match crate::start::update::client() {
        Ok(http) => http,
        Err(e) => return tracing::error!("no update will be found: {e}"),
    };
    let fetcher = Fetcher::new(http, cache.join("releases"));
    let state = if installation.keys.is_empty() { State::Disabled } else { State::NotChecked };
    let updater = AppUpdater { fetcher: fetcher.clone(), repo: repository(), installation };
    let entity = cx.new(|_| Updater {
        updater,
        state,
        notes: None,
        checked: None,
        restart,
        dismissed: false,
        next: Task::ready(()),
    });
    cx.set_global(Updates { updater: entity.clone(), fetcher });
    entity.update(cx, |this, cx| this.plan(cx));
    let hub = cx.hub();
    let mut before = cx.core().read(|s| s.settings.updates.clone());
    let watched = entity.clone();
    cx.subscribe(&hub, move |_, batch: &Batch, cx| {
        if batch.has(Change::Settings) {
            let now = cx.core().read(|s| s.settings.updates.clone());
            if std::mem::replace(&mut before, now.clone()) != now {
                watched.update(cx, |this, cx| this.plan(cx));
            }
        }
    })
    .detach();
    // A day may have passed: timers do not count the time asleep.
    cx.on_system_wake(move |cx| entity.update(cx, |this, cx| this.plan(cx))).detach();
}

impl Updater {
    /// Sleeps until the next check. Nothing waits when nothing is wanted.
    fn plan(&mut self, cx: &mut Context<Self>) {
        self.next = Task::ready(());
        if !cx.core().read(|s| s.settings.updates.check) {
            return;
        }
        let wait = next_check(self.checked, SystemTime::now()).max(FIRST);
        let core = cx.core().clone();
        self.next = cx.spawn(async move |this, cx| {
            sleep(&core, wait).await;
            let _ = this.update(cx, |this, cx| {
                this.check(true, cx);
                this.plan(cx);
            });
        });
    }

    /// Looks for new versions. Without a key, only extensions have some: theirs
    /// is pinned when they are installed.
    pub fn check(&mut self, automatic: bool, cx: &mut Context<Self>) {
        self.checked = Some(SystemTime::now());
        if let Some(plugins) = cx.try_global::<Plugins>() {
            let store = plugins.store.clone();
            let wanted = cx.core().read(|s| s.settings.updates.clone());
            // "Only tell me" is also for them: the page then offers the versions found.
            if !automatic || wanted.plugins {
                store.update(cx, |store, cx| store.look_for_updates(automatic && wanted.download, cx));
            }
        }
        if matches!(self.state, State::Disabled | State::Checking | State::Downloading { .. }) {
            return;
        }
        let ready = if let State::Ready(version) = &self.state { Some(version.clone()) } else { None };
        self.state = State::Checking;
        let updater = self.updater.clone();
        let work = on_network(cx, async move { updater.check().await });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.state = match found {
                    Ok(Ok(Check::Disabled)) => State::Disabled,
                    // Nothing was ever released.
                    Ok(Ok(Check::UpToDate) | Err(Error::NotFound)) => State::UpToDate,
                    Ok(Ok(Check::Ready(version))) => State::Ready(version),
                    Ok(Ok(Check::Manual { version, reason, url })) => State::Manual { version, reason, url },
                    Ok(Ok(Check::Rejected(version))) => State::Rejected(version),
                    Ok(Ok(Check::Available(update))) => {
                        this.notes.clone_from(&update.notes);
                        this.dismissed = false;
                        State::Available(update)
                    }
                    Ok(Err(e)) => {
                        tracing::info!("no answer about updates: {e}");
                        ready.map_or(State::Failed, State::Ready)
                    }
                    Err(e) => {
                        tracing::warn!("no answer about updates: {e:#}");
                        ready.map_or(State::Failed, State::Ready)
                    }
                };
                let download = automatic && cx.core().read(|s| s.settings.updates.download);
                if download && matches!(this.state, State::Available(_)) {
                    this.download(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn download(&mut self, cx: &mut Context<Self>) {
        let State::Available(update) = &self.state else { return };
        let update = update.clone();
        let done = Arc::<AtomicU64>::default();
        let version = update.version.clone();
        self.state = State::Downloading { version: version.clone(), done: done.clone(), total: update.size };
        let (updater, count) = (self.updater.clone(), done);
        let again = State::Available(update.clone());
        let work =
            on_network(
                cx,
                async move { updater.download(&update, |bytes| count.store(bytes, Ordering::Relaxed)).await },
            );
        let ended = cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.state = match result {
                    Ok(Ok(())) => State::Ready(version),
                    // What was received is kept: the next attempt goes on from there.
                    Ok(Err(e)) => {
                        tracing::warn!("the update was not downloaded: {e}");
                        again
                    }
                    Err(e) => {
                        tracing::warn!("the update was not downloaded: {e:#}");
                        again
                    }
                };
                cx.notify();
            });
        });
        ended.detach();
        // Only while something moves, and only looked at when it is on screen.
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            loop {
                sleep(&core, STEP).await;
                let moving = this.update(cx, |this, cx| {
                    let moving = matches!(this.state, State::Downloading { .. });
                    if moving && cx.core().read(|s| s.view.visible) {
                        cx.notify();
                    }
                    moving
                });
                if !moving.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Quits, then `main` installs what is ready and starts it. Never during a call: nothing here
    /// is worth hanging up on someone.
    pub fn restart(&self, cx: &App) {
        if in_call(cx) {
            return;
        }
        self.restart.store(true, Ordering::Release);
        cx.quit();
    }
}

/// A new version waits for the end of it.
pub fn in_call(cx: &App) -> bool {
    cx.core().read(|s| s.call.is_some())
}

/// How far a download is, from 0 to 100.
pub fn percent(done: &AtomicU64, total: u64) -> u64 {
    (done.load(Ordering::Relaxed) * 100).checked_div(total).unwrap_or(0).min(100)
}

/// Above the channel: something to do about a new version.
pub fn banner(cx: &App) -> Option<Banner> {
    let entity = updater(cx)?;
    let this = entity.read(cx);
    if this.dismissed {
        return None;
    }
    let lang = cx.lang();
    let (text, action): (String, SharedString) = match &this.state {
        State::Ready(version) if !in_call(cx) => (t::ready(lang, version), cx.t(t::RESTART)),
        State::Available(update) if !cx.core().read(|s| s.settings.updates.download) => {
            (t::available(lang, &update.version, format::bytes(lang, update.size)), cx.t(t::DOWNLOAD))
        }
        _ => return None,
    };
    let (act, close) = (entity.clone(), entity.clone());
    let banner = Banner::new("update", BannerKind::Info, text)
        .action(action, move |_, _, cx| {
            act.update(
                cx,
                |this, cx| if let State::Ready(_) = this.state { this.restart(cx) } else { this.download(cx) },
            );
        })
        .on_dismiss(move |_, _, cx| {
            close.update(cx, |this, cx| {
                this.dismissed = true;
                cx.notify();
            });
        });
    Some(banner)
}
