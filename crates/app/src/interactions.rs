//! Presses, choices and commands sent to applications, until they answer.

use crate::{
    errors,
    i18n::{Translate, bots as t},
    overlay,
    shared::AppExt,
};
use gpui_kit::{App, AsyncApp, Entity, Global, SharedString};
use std::{
    collections::{HashMap, VecDeque},
    time::Duration,
};
use turbocord_core::{InstanceId, Key, Snowflake, client::AppCommand, client::OptionValue, client::Upload};

/// Discord gives applications 3 seconds, then answers in their place. This is for
/// servers that do not.
const PATIENCE: Duration = Duration::from_secs(20);
/// Answers can arrive before the end of the request that asked.
const MAX_EARLY: usize = 16;
const MAX_KNOWN: usize = 100;

/// A component of a message.
pub type Place = (Key, Snowflake, String);

#[derive(Clone, PartialEq, Debug)]
enum Origin {
    Component(Place),
    Command(SharedString),
}

#[derive(Default)]
pub struct Interactions {
    waiting: Vec<(u64, Option<String>, Origin)>,
    /// Messages whose application did not answer.
    failed: Vec<(Key, Snowflake)>,
    /// What was chosen in the menus of messages.
    chosen: HashMap<Place, Vec<(String, SharedString)>>,
    early: VecDeque<(String, bool)>,
    next: u64,
}

struct Shared(Entity<Interactions>);
impl Global for Shared {}

pub fn init(cx: &mut App) {
    use gpui_kit::AppContext;
    let interactions = cx.new(|_| Interactions::default());
    cx.set_global(Shared(interactions));
}

/// To observe: the messages show what is waiting and what failed.
pub fn shared(cx: &App) -> Entity<Interactions> {
    cx.global::<Shared>().0.clone()
}

impl Interactions {
    pub fn is_waiting(&self, channel: Key, message: Snowflake, component: &str) -> bool {
        self.waiting.iter().any(|(.., origin)| {
            matches!(origin, Origin::Component((c, m, id)) if *c == channel && *m == message && id == component)
        })
    }

    pub fn has_failed(&self, channel: Key, message: Snowflake) -> bool {
        self.failed.contains(&(channel, message))
    }

    pub fn chosen(&self, place: &Place) -> Option<&[(String, SharedString)]> {
        self.chosen.get(place).map(Vec::as_slice)
    }

    fn start(&mut self, origin: Origin) -> u64 {
        if let Origin::Component((channel, message, _)) = &origin {
            self.failed.retain(|f| f != &(*channel, *message));
        }
        self.next += 1;
        self.waiting.push((self.next, None, origin));
        self.next
    }

    /// The request arrived: its answer will bear this number.
    fn sent(&mut self, id: u64, nonce: String) -> Option<(Origin, bool)> {
        if let Some(i) = self.early.iter().position(|(n, _)| *n == nonce) {
            let (_, done) = self.early.remove(i)?;
            return self.end(id).map(|origin| (origin, done));
        }
        if let Some(entry) = self.waiting.iter_mut().find(|(i, ..)| *i == id) {
            entry.1 = Some(nonce);
        }
        None
    }

    fn end(&mut self, id: u64) -> Option<Origin> {
        let i = self.waiting.iter().position(|(w, ..)| *w == id)?;
        Some(self.waiting.remove(i).2)
    }

    fn answered(&mut self, nonce: &str, done: bool) -> Option<Origin> {
        let known = self.waiting.iter().find(|(_, n, _)| n.as_deref() == Some(nonce)).map(|(id, ..)| *id);
        if known.is_none() {
            self.early.push_back((nonce.to_owned(), done));
            let excess = self.early.len().saturating_sub(MAX_EARLY);
            self.early.drain(..excess);
        }
        self.end(known?)
    }

    fn fail(&mut self, origin: &Origin) {
        if let Origin::Component((channel, message, _)) = origin {
            self.failed.push((*channel, *message));
            let excess = self.failed.len().saturating_sub(MAX_KNOWN);
            self.failed.drain(..excess);
        }
    }
}

/// An application answered, or the server says that it did not.
pub fn answered(_: InstanceId, nonce: Option<&str>, done: bool, cx: &mut App) {
    let Some(nonce) = nonce else { return };
    let origin = shared(cx).update(cx, |this, cx| {
        cx.notify();
        this.answered(nonce, done)
    });
    if let Some(origin) = origin.filter(|_| !done) {
        failed(&origin, None, cx);
    }
}

fn failed(origin: &Origin, why: Option<SharedString>, cx: &mut App) {
    shared(cx).update(cx, |this, cx| {
        this.fail(origin);
        cx.notify();
    });
    let text = why.or_else(|| match origin {
        Origin::Command(name) => Some(t::command_failed(cx.lang(), name).into()),
        // The message says it.
        Origin::Component(_) => None,
    });
    if let Some(text) = text {
        overlay::toast(text, cx);
    }
}

fn run<F>(origin: Origin, request: F, cx: &mut App)
where
    F: Future<Output = turbocord_core::Result<String>> + 'static,
{
    let id = shared(cx).update(cx, |this, cx| {
        cx.notify();
        this.start(origin.clone())
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = request.await;
        let refused = cx.update(|cx| {
            let early = shared(cx).update(cx, |this, cx| {
                cx.notify();
                match &result {
                    Ok(nonce) => this.sent(id, nonce.clone()),
                    Err(_) => this.end(id).map(|origin| (origin, false)),
                }
            });
            let why = result.as_ref().err().map(|e| errors::describe(e, cx.lang()));
            match early {
                Some((origin, false)) => failed(&origin, why, cx),
                Some((_, true)) => {}
                None => return false,
            }
            true
        });
        if refused {
            return;
        }
        cx.background_executor().timer(PATIENCE).await;
        cx.update(|cx| {
            let late = shared(cx).update(cx, |this, _| this.end(id));
            if let Some(origin) = late {
                failed(&origin, None, cx);
            }
        });
    })
    .detach();
}

/// Presses a button, or chooses in a menu: `chosen` holds values and labels.
pub fn press(place: Place, chosen: Vec<(String, SharedString)>, cx: &mut App) {
    let (channel, message, custom_id) = place.clone();
    let values = chosen.iter().map(|(value, _)| value.clone()).collect();
    if !chosen.is_empty() {
        shared(cx).update(cx, |this, _| {
            if this.chosen.len() >= MAX_KNOWN {
                this.chosen.clear();
            }
            this.chosen.insert(place.clone(), chosen);
        });
    }
    let core = cx.core().clone();
    run(Origin::Component(place), async move { core.interact(channel, message, custom_id, values).await }, cx);
}

/// Runs a command. `target` is the person or the message of a context command.
pub fn command(
    channel: Key,
    command: AppCommand,
    options: Vec<OptionValue>,
    files: Vec<Upload>,
    target: Option<Snowflake>,
    cx: &mut App,
) {
    let core = cx.core().clone();
    let origin = Origin::Command(command.name.clone().into());
    let request = async move {
        if files.is_empty() {
            core.run_command(channel, command, options, target).await
        } else {
            core.run_command_with_files(channel, command, options, files, None).await
        }
    };
    run(origin, request, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(id: &str) -> Place {
        (Key::new(InstanceId(1), Snowflake(2)), Snowflake(3), id.to_owned())
    }

    #[test]
    fn answers_find_what_they_are_about() {
        let mut all = Interactions::default();
        let (a, b) = (all.start(Origin::Component(place("a"))), all.start(Origin::Component(place("b"))));
        let (channel, message, _) = place("a");
        assert!(all.is_waiting(channel, message, "a") && all.is_waiting(channel, message, "b"));
        assert_eq!(all.sent(a, "one".into()), None);
        assert_eq!(all.answered("one", true), Some(Origin::Component(place("a"))));
        assert!(!all.is_waiting(channel, message, "a"));
        // This answer is quicker than the end of its request.
        assert_eq!(all.answered("two", false), None);
        let (origin, done) = all.sent(b, "two".into()).unwrap();
        assert!(!done && !all.is_waiting(channel, message, "b"));
        all.fail(&origin);
        assert!(all.has_failed(channel, message));
        all.start(Origin::Component(place("a")));
        assert!(!all.has_failed(channel, message), "forgotten at the next try");
    }

    #[test]
    fn what_is_kept_is_bounded() {
        let mut all = Interactions::default();
        for i in 0..200 {
            all.answered(&i.to_string(), true);
            all.fail(&Origin::Component(place("a")));
        }
        assert_eq!((all.early.len(), all.failed.len()), (MAX_EARLY, MAX_KNOWN));
    }
}
