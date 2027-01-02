//! What is said, in words, on this computer: under the voice messages, and for the notes of a call.
//!
//! One entity has the models, and downloads those that are needed. Nothing is there while both features
//! are off.

mod message;
mod settings;

pub use message::{note, on_screen, why};
pub use settings::SpeechSettings;

use crate::{
    bridge::follow,
    http::Aborting,
    i18n::{Text, speech as t},
    shared::AppExt,
};
use futures::{FutureExt, StreamExt, channel::mpsc, future::Shared as Together};
use gpui_kit::{prelude::*, *};
use message::Entry;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use turbocord_core::{Change, Key, Snowflake, client};
use turbocord_speech::{Ask, Error, Failure, Heard, Language, Listener, Need, Packs, State};

/// Something changed about a message, or about the models.
pub enum Changed {
    Message(Key, Snowflake),
    Packs,
}

/// Why nothing was written.
#[derive(Clone, PartialEq, Debug)]
pub enum Trouble {
    Speech(Failure),
    /// The model did not come.
    Download(Text),
}

struct Download {
    received: u64,
    task: Together<Task<Result<(), Text>>>,
}

pub struct Speech {
    packs: Packs,
    /// Only once something is to be listened to.
    listener: Option<Listener>,
    downloads: HashMap<Need, Download>,
    messages: HashMap<(Key, Snowflake), Entry>,
    count: u64,
    /// What is heard in the tests, where no model ever comes.
    #[cfg(test)]
    pub pretend: fn(&Ask) -> Result<Heard, Trouble>,
    _follow: Subscription,
}

impl EventEmitter<Changed> for Speech {}

struct Shared(Entity<Speech>);
impl Global for Shared {}

pub fn init(cx: &mut App) {
    let speech = cx.new(|cx| {
        let packs = Packs::new(cx.shared().data_dir.join("speech"));
        let follow = follow(cx, |this: &mut Speech, batch, cx| {
            if batch.has(Change::Settings) && !is_on(cx) {
                this.forget(cx);
            }
        });
        Speech {
            packs,
            listener: None,
            downloads: HashMap::new(),
            messages: HashMap::new(),
            count: 0,
            #[cfg(test)]
            pretend: |_| Err(Trouble::Speech(Failure::Silence)),
            _follow: follow,
        }
    });
    cx.set_global(Shared(speech));
}

/// Absent in most tests.
pub fn shared(cx: &App) -> Option<Entity<Speech>> {
    cx.try_global::<Shared>().map(|s| s.0.clone())
}

/// Whether anything may be listened to.
pub fn is_on(cx: &App) -> bool {
    cx.core().read(|s| s.settings.features.transcribe || s.settings.features.take_notes)
}

/// Whether voice messages are written as soon as they are on screen.
pub fn is_automatic(cx: &App) -> bool {
    cx.core().read(|s| s.settings.features.transcribe && s.settings.features.transcribe_all)
}

/// Only to the repository of the models, whose address is in the program.
fn http() -> Result<turbocord_speech::Client, Error> {
    let builder = turbocord_speech::Client::builder().user_agent(client::USER_AGENT).referer(false);
    let builder = builder.https_only(true).redirect(turbocord_speech::no_redirect());
    Ok(builder.build()?)
}

fn reason(error: &Error) -> Text {
    match error {
        Error::Damaged => t::WRONG_FILE,
        Error::Io(_) => t::NO_ROOM,
        _ => t::NOT_DOWNLOADED,
    }
}

impl Speech {
    fn forget(&mut self, cx: &mut Context<Self>) {
        self.listener = None;
        self.downloads.clear();
        for (channel, id) in std::mem::take(&mut self.messages).into_keys() {
            cx.emit(Changed::Message(channel, id));
        }
        cx.emit(Changed::Packs);
        cx.notify();
    }

    pub fn packs(&self) -> &Packs {
        &self.packs
    }

    /// How many messages something was asked about.
    #[cfg(test)]
    pub fn asked(&self) -> usize {
        self.messages.len()
    }

    /// What is being downloaded, and how much of it came.
    pub fn progress(&self, need: Need) -> Option<u64> {
        self.downloads.get(&need).map(|d| d.received)
    }

    /// Downloads a model, unless it is on its way already.
    pub fn fetch(&mut self, need: Need, cx: &mut Context<Self>) -> Together<Task<Result<(), Text>>> {
        if let Some(download) = self.downloads.get(&need) {
            return download.task.clone();
        }
        let received = Arc::<AtomicU64>::default();
        // Says that there is something new to read, once per percent.
        let (mut tell, mut told) = mpsc::channel(1);
        let (packs, count, step) = (self.packs.clone(), received.clone(), Packs::size(need) / 100);
        let work = async move {
            let mut last = 0;
            let tell = move |now: u64| {
                count.store(now, Ordering::Relaxed);
                if now.saturating_sub(last) >= step {
                    last = now;
                    let _ = tell.try_send(());
                }
            };
            packs.download(&http()?, need, tell).await
        };
        let work = Aborting(cx.core().runtime().spawn(async move { anyhow::Ok(work.await?) }));
        let task = cx.spawn(async move |this, cx| {
            while told.next().await.is_some() {
                let now = received.load(Ordering::Relaxed);
                let _ = this.update(cx, |this, cx| {
                    if let Some(download) = this.downloads.get_mut(&need) {
                        download.received = now;
                        this.changed(cx);
                    }
                });
            }
            let result = work.await.map_err(|e| {
                tracing::warn!("a model did not come: {e:#}");
                e.downcast_ref::<Error>().map_or(t::NOT_DOWNLOADED, reason)
            });
            let _ = this.update(cx, |this, cx| {
                this.downloads.remove(&need);
                this.changed(cx);
            });
            result
        });
        let begun = if let State::Begun(bytes) = self.packs.state(need) { bytes } else { 0 };
        let task = task.shared();
        self.downloads.insert(need, Download { received: begun, task: task.clone() });
        self.changed(cx);
        task
    }

    /// Gives a download up. What came is kept, to go on from there.
    pub fn cancel(&mut self, need: Need, cx: &mut Context<Self>) {
        self.downloads.remove(&need);
        self.changed(cx);
    }

    pub fn delete(&mut self, language: Language, cx: &mut Context<Self>) {
        self.downloads.remove(&Need::Language(language));
        if let Err(e) = self.packs.delete(language) {
            tracing::warn!("cannot delete a model: {e}");
        }
        // It may hold the one that goes.
        self.listener = None;
        self.changed(cx);
    }

    /// The pages about models, and the messages that wait for one.
    fn changed(&mut self, cx: &mut Context<Self>) {
        for ((channel, id), entry) in &self.messages {
            if entry.is_working() {
                cx.emit(Changed::Message(*channel, *id));
            }
        }
        cx.emit(Changed::Packs);
        cx.notify();
    }
}

/// The languages that are usual here, for those that are hard to tell apart: those of the user, and English, which
/// is heard everywhere.
pub fn usual(cx: &App) -> Vec<Language> {
    let mut usual = Vec::new();
    for code in crate::translate::understood(cx).iter().map(|l| l.code()).chain(["en"]) {
        usual.extend(Language::from_code(code).filter(|language| !usual.contains(language)));
    }
    usual
}

/// Writes what is said in a sound. What is missing for that is downloaded first if `fetch` says so.
pub async fn hear(this: &WeakEntity<Speech>, ask: Ask, fetch: bool, cx: &mut AsyncApp) -> Result<Heard, Trouble> {
    let gone = Trouble::Speech(Failure::Broken);
    #[cfg(test)]
    if let Ok(answer) = this.update(cx, |this, _| (this.pretend)(&ask)) {
        return answer;
    }
    // What tells languages apart, then a language.
    for _ in 0..3 {
        let answer = this.update(cx, |this, _| {
            let packs = this.packs.clone();
            this.listener.get_or_insert_with(|| Listener::new(packs)).ask(ask.clone())
        });
        let need = match answer.map_err(|_| gone.clone())?.await {
            Ok(Ok(heard)) => return Ok(heard),
            Ok(Err(Failure::Missing(need))) if fetch => need,
            Ok(Err(failure)) => return Err(Trouble::Speech(failure)),
            Err(_) => return Err(gone),
        };
        let coming = this.update(cx, |this, cx| this.fetch(need, cx)).map_err(|_| gone.clone())?;
        coming.await.map_err(Trouble::Download)?;
    }
    Err(gone)
}
