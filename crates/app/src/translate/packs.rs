//! Downloading the language packs, each time because a button was pressed.

use super::{Changed, Shown, Translations};
use crate::{
    http::Aborting,
    i18n::{Text, translate as t},
    shared::AppExt,
};
use futures::{StreamExt, channel::mpsc};
use gpui_kit::{prelude::*, *};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use tokio::task::AbortHandle;
use turbocord_translate::{Error, Failure, Language, Packs, State};

/// What a download says of itself.
#[derive(Clone, Copy, PartialEq)]
pub enum Progress {
    /// Bytes received.
    Running(u64),
    Failed(Text),
}

pub(super) struct Download {
    progress: Progress,
    /// The user gave up: what came is deleted once the download has let go of it.
    cancelled: bool,
    stop: AbortHandle,
    /// Dropping it stops the download as well, which can then go on another time.
    _task: Task<()>,
}

/// Only for the publisher of the packs, whose address is in the program.
fn client() -> reqwest::Result<reqwest::Client> {
    let builder = reqwest::Client::builder().user_agent(turbocord_core::client::USER_AGENT).referer(false);
    builder.https_only(true).redirect(reqwest::redirect::Policy::none()).build()
}

fn reason(error: &Error) -> Text {
    match error {
        Error::Damaged => t::WRONG_FILE,
        Error::Io(_) => t::NO_ROOM,
        _ => t::FAILED,
    }
}

impl Translations {
    pub(super) fn look_at_disk(&mut self) {
        self.states = Language::all().map(|l| (l, self.packs.state(l))).collect();
        self.used = self.packs.used();
    }

    pub fn state(&self, language: Language) -> State {
        self.states.get(&language).copied().unwrap_or(State::Absent)
    }

    pub fn has(&self, language: Language) -> bool {
        self.state(language) == State::Installed
    }

    /// Bytes on the disk.
    pub fn used(&self) -> u64 {
        self.used
    }

    pub fn progress(&self, language: Language) -> Option<Progress> {
        self.downloads.get(&language).map(|d| d.progress)
    }

    pub fn download(&mut self, language: Language, cx: &mut Context<Self>) {
        if self.translator.is_none() || matches!(self.progress(language), Some(Progress::Running(_))) {
            return;
        }
        let received = Arc::<AtomicU64>::default();
        // Says that there is something new to read, once per percent.
        let (mut tell, mut told) = mpsc::channel(1);
        let (packs, count, step) = (self.packs.clone(), received.clone(), Packs::size(language) / 100);
        let work = async move {
            let mut last = 0;
            let tell = move |now: u64| {
                count.store(now, Ordering::Relaxed);
                if now.saturating_sub(last) >= step {
                    last = now;
                    let _ = tell.try_send(());
                }
            };
            packs.download(&client()?, language, tell).await
        };
        let work = cx.core().runtime().spawn(async move { anyhow::Ok(work.await?) });
        let (stop, work) = (work.abort_handle(), Aborting(work));
        let task = cx.spawn(async move |this, cx| {
            while told.next().await.is_some() {
                let now = Progress::Running(received.load(Ordering::Relaxed));
                let _ = this.update(cx, |this, cx| this.advance(language, now, cx));
            }
            let result = work.await;
            let _ = this.update(cx, |this, cx| match result {
                _ if this.downloads.get(&language).is_some_and(|d| d.cancelled) => {
                    this.downloads.remove(&language);
                    this.delete(language, cx);
                }
                Ok(()) => {
                    this.downloads.remove(&language);
                    this.arrived(cx);
                }
                Err(e) => {
                    tracing::warn!("the language pack {} did not come: {e:#}", language.code());
                    this.look_at_disk();
                    let text = e.downcast_ref::<Error>().map_or(t::FAILED, reason);
                    this.advance(language, Progress::Failed(text), cx);
                }
            });
        });
        let begun = match self.state(language) {
            State::Begun(bytes) => bytes,
            _ => 0,
        };
        self.downloads
            .insert(language, Download { progress: Progress::Running(begun), cancelled: false, stop, _task: task });
        self.packs_changed(cx);
    }

    /// The files may not be what they were: one that is damaged was deleted to be offered
    /// again.
    pub fn failed(&mut self, failure: &Failure, cx: &mut Context<Self>) {
        let changed = match failure {
            Failure::Damaged => true,
            Failure::Missing(_, needed) => needed.iter().any(|l| self.has(*l)),
            _ => false,
        };
        if changed {
            self.look_at_disk();
            self.packs_changed(cx);
        }
    }

    fn advance(&mut self, language: Language, progress: Progress, cx: &mut Context<Self>) {
        if let Some(download) = self.downloads.get_mut(&language) {
            download.progress = progress;
            self.packs_changed(cx);
        }
    }

    /// The pages about packs, and the messages that wait for one.
    fn packs_changed(&mut self, cx: &mut Context<Self>) {
        for ((channel, id), entry) in &self.entries {
            if matches!(entry.shown, Shown::Failed(Failure::Missing(..))) {
                cx.emit(Changed::Message(*channel, *id));
            }
        }
        cx.emit(Changed::Packs);
        cx.notify();
    }

    /// Stops a download and deletes what came.
    pub fn cancel(&mut self, language: Language, cx: &mut Context<Self>) {
        if let Some(download) = self.downloads.get_mut(&language).filter(|d| !d.cancelled) {
            download.cancelled = true;
            download.stop.abort();
            cx.notify();
        }
    }

    pub fn delete(&mut self, language: Language, cx: &mut Context<Self>) {
        self.downloads.remove(&language);
        if let Err(e) = self.packs.delete(language) {
            tracing::warn!("cannot delete a language pack: {e}");
        }
        self.look_at_disk();
        self.packs_changed(cx);
    }

    /// A pack is there: what waited for it can be translated.
    fn arrived(&mut self, cx: &mut Context<Self>) {
        self.look_at_disk();
        let waiting = |shown: &Shown| match shown {
            Shown::Failed(Failure::Missing(from, needed)) => needed.iter().all(|l| self.has(*l)).then_some(*from),
            _ => None,
        };
        let ready: Vec<_> =
            self.entries.iter().filter_map(|(key, e)| Some((*key, e.automatic, waiting(&e.shown)?))).collect();
        for ((channel, id), automatic, from) in ready {
            if automatic {
                self.entries.remove(&(channel, id));
            } else {
                self.translate(channel, id, Some(from), cx);
            }
        }
        // Each pane says again what it shows.
        self.screens.clear();
        self.packs_changed(cx);
    }
}
