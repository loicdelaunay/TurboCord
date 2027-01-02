//! Translations of messages, made on this computer when the user wants them.
//!
//! One entity knows what was asked, for every pane. Nothing of it is written on the disk
//! besides the language packs and the choices of the user, and nothing runs while it is off.

mod note;
mod packs;

pub use note::{note, reason, waits_for};
pub use packs::Progress;

use crate::{
    bridge::{Batch, follow},
    i18n::{Lang, Translate},
    interface,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use packs::Download;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};
use turbocord_core::{Change, Key, PaneId, Snowflake};
use turbocord_model::Message;
use turbocord_translate::{Ask, Failure, Language, Packs, State, Translator};
use turbocord_ui::markdown::{Document, parse};

/// Translations kept in memory.
const KEPT: usize = 300;
/// Conversations whose choices are remembered.
const CONVERSATIONS: usize = 200;

/// What was chosen for one conversation.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Conversation {
    pub channel: Key,
    /// What the user writes is translated into it.
    #[serde(default)]
    pub to: Option<String>,
    /// What arrives is translated by itself.
    #[serde(default)]
    pub automatic: bool,
    /// Nor does it when everything else is.
    #[serde(default)]
    pub never: bool,
}

/// The place of a message, or something about the packs.
pub enum Changed {
    Message(Key, Snowflake),
    Packs,
}

pub enum Shown {
    Working(#[expect(dead_code, reason = "dropping it cancels the translation")] Task<()>),
    Done { from: Language, to: Language, texts: Rc<Vec<Document>> },
    Failed(Failure),
}

struct Entry {
    /// Of what was translated: an edited message is another one.
    text: u64,
    /// Nobody pressed the button: a failure is not worth a word.
    automatic: bool,
    hidden: bool,
    shown: Shown,
    /// Its age.
    number: u64,
}

pub struct Translations {
    packs: Packs,
    /// What the disk holds, read again when it changes: drawing must not wait for it.
    states: HashMap<Language, State>,
    used: u64,
    /// Only while the feature is on.
    translator: Option<Translator>,
    entries: HashMap<(Key, Snowflake), Entry>,
    count: u64,
    /// Conversations translated by themselves, and what each pane shows of them.
    screens: HashMap<PaneId, (Key, Vec<Snowflake>)>,
    downloads: HashMap<Language, Download>,
    conversations: Vec<Conversation>,
    /// The settings that matter here, to see them change.
    wanted: Wanted,
    _follow: Subscription,
}

#[derive(Clone, PartialEq)]
struct Wanted {
    on: bool,
    /// Every conversation is translated by itself.
    all: bool,
    to: Language,
    read: Vec<Language>,
}

impl EventEmitter<Changed> for Translations {}

struct Shared(Entity<Translations>);
impl Global for Shared {}

pub fn init(cx: &mut App) {
    let translations = cx.new(Translations::new);
    cx.set_global(Shared(translations));
}

/// Absent in most tests.
pub fn shared(cx: &App) -> Option<Entity<Translations>> {
    cx.try_global::<Shared>().map(|s| s.0.clone())
}

pub fn is_on(cx: &App) -> bool {
    shared(cx).is_some_and(|t| t.read(cx).translator.is_some())
}

/// The language messages are translated into.
pub fn own_language(cx: &App) -> Language {
    let wanted = cx.core().read(|s| s.settings.features.translate_to.clone());
    wanted.and_then(|code| Language::from_code(&code)).unwrap_or_else(|| of_application(cx.lang()))
}

pub fn of_application(lang: Lang) -> Language {
    let code = match lang {
        Lang::English => "en",
        Lang::French => "fr",
    };
    Language::from_code(code).unwrap_or(Language::ENGLISH)
}

fn wanted(cx: &App) -> Wanted {
    let (on, all, read) = cx.core().read(|s| {
        let features = &s.settings.features;
        let read = features.languages_read.iter().filter_map(|code| Language::from_code(code)).collect();
        (features.translator, features.translate_all, read)
    });
    Wanted { on, all, to: own_language(cx), read }
}

/// What can be translated of a message: its text or that of the message it forwards,
/// then the descriptions of its embeds.
fn texts(message: &Message) -> Vec<String> {
    let forwarded = message.message_snapshots.first().map(|f| &f.message.content);
    let content = Some(&message.content).filter(|c| !c.trim().is_empty()).or(forwarded);
    let embeds = message.embeds.iter().filter_map(|e| e.description.as_ref());
    content.into_iter().chain(embeds).filter(|t| t.chars().any(char::is_alphabetic)).cloned().collect()
}

fn texts_of(state: &turbocord_core::State, channel: Key, id: Snowflake) -> Vec<String> {
    state.message(channel, id).map(|i| texts(&i.message)).unwrap_or_default()
}

fn hash(texts: &[String]) -> u64 {
    let mut hasher = DefaultHasher::new();
    texts.hash(&mut hasher);
    hasher.finish()
}

/// Whether "Translate" makes sense for a message, and whether its translation is there.
pub fn offered(channel: Key, message: &Message, cx: &App) -> Option<bool> {
    let translations = shared(cx)?;
    let this = translations.read(cx);
    if this.translator.is_none() || texts(message).is_empty() {
        return None;
    }
    Some(this.visible(channel, message).is_some())
}

/// Shows the translation of a message, or hides it.
pub fn toggle(channel: Key, id: Snowflake, cx: &mut App) {
    let Some(translations) = shared(cx) else { return };
    translations.update(cx, |this, cx| {
        let shown =
            cx.core().read(|s| s.message(channel, id).is_some_and(|i| this.visible(channel, &i.message).is_some()));
        if shown { this.hide(channel, id, cx) } else { this.translate(channel, id, None, cx) }
    });
}

/// The languages that the user understands, their own first.
pub fn understood(cx: &App) -> Vec<Language> {
    let mut all = vec![own_language(cx)];
    if let Some(translations) = shared(cx) {
        let wanted = &translations.read(cx).wanted;
        all.push(wanted.to);
        all.extend(wanted.read.iter().copied());
    }
    all
}

/// Whether what was said or written in a language is worth translating: it is not one that the user reads.
pub fn is_foreign(code: &str, cx: &App) -> bool {
    let Some((translations, language)) = shared(cx).zip(Language::from_code(code)) else { return false };
    let this = translations.read(cx);
    this.translator.is_some() && language != this.wanted.to && !this.wanted.read.contains(&language)
}

/// Translates something that was said, whose language is known, into that of the user.
pub fn spoken(
    text: String,
    code: &str,
    automatic: bool,
    cx: &App,
) -> Option<impl Future<Output = Result<String, Failure>> + use<>> {
    let from = Language::from_code(code)?;
    let this = shared(cx).filter(|_| is_foreign(code, cx))?;
    let this = this.read(cx);
    let ask =
        Ask { texts: vec![text], from: Some(from), guess: None, to: this.wanted.to, known: Vec::new(), automatic };
    let answer = this.translator.as_ref()?.ask(ask);
    Some(async move {
        let done = answer.await.unwrap_or(Err(Failure::Broken))?;
        Ok(done.texts.into_iter().next().unwrap_or_default())
    })
}

impl Translations {
    fn new(cx: &mut Context<Self>) -> Self {
        let packs = Packs::new(cx.shared().data_dir.join("translator"));
        let follow = follow(cx, |this: &mut Self, batch: &Batch, cx| {
            if batch.has(Change::Settings) {
                this.follow_settings(cx);
            }
        });
        let mut this = Self {
            packs,
            states: HashMap::new(),
            used: 0,
            translator: None,
            entries: HashMap::new(),
            count: 0,
            screens: HashMap::new(),
            downloads: HashMap::new(),
            conversations: interface::read(cx.core()).translated,
            wanted: Wanted { on: false, all: false, to: Language::ENGLISH, read: Vec::new() },
            _follow: follow,
        };
        this.follow_settings(cx);
        this
    }

    fn follow_settings(&mut self, cx: &mut Context<Self>) {
        let wanted = wanted(cx);
        if wanted == self.wanted {
            return;
        }
        if wanted.on && self.translator.is_none() {
            self.translator = Some(Translator::new(self.packs.clone()));
            self.packs.tidy();
            self.look_at_disk();
        } else if !wanted.on {
            self.translator = None;
            self.downloads.clear();
        }
        self.wanted = wanted;
        // Another language, or none at all: what was translated means nothing any more.
        self.screens.clear();
        for (channel, id) in std::mem::take(&mut self.entries).into_keys() {
            cx.emit(Changed::Message(channel, id));
        }
        cx.emit(Changed::Packs);
        cx.notify();
    }

    fn visible(&self, channel: Key, message: &Message) -> Option<&Entry> {
        let entry = self.entries.get(&(channel, message.id)).filter(|e| !e.hidden)?;
        let quiet = entry.automatic && !matches!(entry.shown, Shown::Done { .. });
        (!quiet && entry.text == hash(&texts(message))).then_some(entry)
    }

    /// Translates a message because the user asked. `from` is what they say it is.
    pub fn translate(&mut self, channel: Key, id: Snowflake, from: Option<Language>, cx: &mut Context<Self>) {
        let texts = cx.core().read(|s| texts_of(s, channel, id));
        if let Some(entry) = self.entries.get_mut(&(channel, id))
            && from.is_none()
            && entry.text == hash(&texts)
            && matches!(entry.shown, Shown::Done { .. })
        {
            entry.hidden = false;
            return cx.emit(Changed::Message(channel, id));
        }
        self.ask(channel, id, texts, from, false, cx);
        cx.emit(Changed::Message(channel, id));
    }

    pub fn hide(&mut self, channel: Key, id: Snowflake, cx: &mut Context<Self>) {
        match self.entries.get_mut(&(channel, id)) {
            // Kept, so as not to come back by itself.
            Some(entry) if matches!(entry.shown, Shown::Done { .. }) => entry.hidden = true,
            _ => _ = self.entries.remove(&(channel, id)),
        }
        cx.emit(Changed::Message(channel, id));
    }

    fn ask(
        &mut self,
        channel: Key,
        id: Snowflake,
        texts: Vec<String>,
        from: Option<Language>,
        automatic: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(translator) = self.translator.as_ref().filter(|_| !texts.is_empty()) else { return };
        let text = hash(&texts);
        let to = self.wanted.to;
        let known = if automatic { self.wanted.read.clone() } else { Vec::new() };
        let answer = translator.ask(Ask { texts, from, guess: None, to, known, automatic });
        let task = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(Err(failure)) = &answer {
                    this.failed(failure, cx);
                }
                let Some(entry) = this.entries.get_mut(&(channel, id)) else { return };
                entry.shown = match answer {
                    Ok(Ok(done)) => {
                        let texts = Rc::new(done.texts.iter().map(|t| parse(t)).collect());
                        Shown::Done { from: done.from, to, texts }
                    }
                    Ok(Err(failure)) => Shown::Failed(failure),
                    // Too many were waiting. It is asked again when it comes back on screen.
                    Err(_) if automatic => {
                        this.entries.remove(&(channel, id));
                        return;
                    }
                    Err(_) => Shown::Failed(Failure::Broken),
                };
                cx.emit(Changed::Message(channel, id));
            });
        });
        self.keep((channel, id), text, automatic, task);
    }

    /// Remembers what was asked, and forgets the oldest when there is too much.
    fn keep(&mut self, message: (Key, Snowflake), text: u64, automatic: bool, task: Task<()>) {
        self.count += 1;
        let entry = Entry { text, automatic, hidden: false, shown: Shown::Working(task), number: self.count };
        self.entries.insert(message, entry);
        if self.entries.len() > KEPT
            && let Some(oldest) = self.entries.iter().min_by_key(|(_, e)| e.number).map(|(key, _)| *key)
        {
            self.entries.remove(&oldest);
        }
    }

    /// Translates a text of the message field. Dropping the answer cancels it.
    pub fn draft(&self, text: String, to: Language) -> Option<impl Future<Output = Result<String, Failure>> + use<>> {
        let ask = Ask {
            texts: vec![text],
            from: None,
            // One usually writes in one's own language.
            guess: Some(self.wanted.to).filter(|own| *own != to),
            to,
            known: Vec::new(),
            automatic: false,
        };
        let answer = self.translator.as_ref()?.ask(ask);
        Some(async move {
            let done = answer.await.unwrap_or(Err(Failure::Broken))?;
            Ok(done.texts.into_iter().next().unwrap_or_default())
        })
    }

    // ---- Conversations ----

    fn conversation(&self, channel: Key) -> Option<&Conversation> {
        self.conversations.iter().find(|c| c.channel == channel)
    }

    /// What the user chose to write in there.
    pub fn writes_in(&self, channel: Key) -> Option<Language> {
        Language::from_code(self.conversation(channel)?.to.as_deref()?)
    }

    pub fn is_automatic(&self, channel: Key) -> bool {
        let own = self.conversation(channel);
        self.translator.is_some()
            && if self.wanted.all { own.is_none_or(|c| !c.never) } else { own.is_some_and(|c| c.automatic) }
    }

    /// Translates a conversation by itself, or not any more.
    pub fn set_automatic(&mut self, channel: Key, automatic: bool, cx: &mut Context<Self>) {
        let all = self.wanted.all;
        self.choose(channel, |c| if all { c.never = !automatic } else { c.automatic = automatic }, cx);
    }

    pub fn choose(&mut self, channel: Key, change: impl FnOnce(&mut Conversation), cx: &mut Context<Self>) {
        let known = self.conversations.iter().position(|c| c.channel == channel);
        let mut conversation = match known {
            Some(i) => self.conversations.remove(i),
            None => Conversation { channel, to: None, automatic: false, never: false },
        };
        change(&mut conversation);
        if conversation.automatic || conversation.never || conversation.to.is_some() {
            self.conversations.push(conversation);
        }
        if !self.is_automatic(channel) {
            self.screens.retain(|_, (c, _)| *c != channel);
            self.forget_unseen(cx);
            // What came by itself goes the same way.
            let gone: Vec<_> =
                self.entries.iter().filter(|((c, _), e)| *c == channel && e.automatic).map(|(k, _)| *k).collect();
            for (channel, id) in gone {
                self.entries.remove(&(channel, id));
                cx.emit(Changed::Message(channel, id));
            }
        }
        let excess = self.conversations.len().saturating_sub(CONVERSATIONS);
        self.conversations.drain(..excess);
        let translated = self.conversations.clone();
        interface::update(cx, |i| i.translated = translated);
        cx.notify();
    }

    /// Whether what a pane shows has to be told with [`Self::on_screen`].
    pub fn follows(&self, pane: PaneId, channel: Key) -> bool {
        self.is_automatic(channel) || self.screens.contains_key(&pane)
    }

    /// Told by each pane after drawing: what is there gets translated if the user wants it
    /// for this conversation, and what left the screen before its turn is given up.
    pub fn on_screen(&mut self, pane: PaneId, channel: Key, messages: Vec<Snowflake>, cx: &mut Context<Self>) {
        let automatic = self.is_automatic(channel);
        let now = automatic.then_some((channel, messages));
        let asked: Vec<_> = cx.core().read(|s| {
            self.screens.retain(|pane, _| s.tabs().pane(*pane).is_some());
            let me = s.instance(channel.instance).map(|i| i.me.id);
            let shown = now.iter().flat_map(|(_, messages)| messages).filter_map(|id| s.message(channel, *id));
            // The most recent first: they are at the bottom, and answers go there.
            let others = shown.rev().filter(|i| Some(i.message.author.id) != me && !i.is_pending());
            others.map(|i| (i.message.id, texts(&i.message))).filter(|(_, t)| !t.is_empty()).collect()
        });
        match now {
            Some(now) => _ = self.screens.insert(pane, now),
            None => _ = self.screens.remove(&pane),
        }
        self.forget_unseen(cx);
        for (id, texts) in asked {
            if self.entries.get(&(channel, id)).is_none_or(|e| e.text != hash(&texts)) {
                self.ask(channel, id, texts, None, true, cx);
            }
        }
    }

    /// Gives up what is not on screen any more and that nobody asked for.
    fn forget_unseen(&mut self, _: &mut Context<Self>) {
        let seen: HashSet<_> = self.screens.values().flat_map(|(c, ids)| ids.iter().map(|id| (*c, *id))).collect();
        self.entries.retain(|key, e| !e.automatic || !matches!(e.shown, Shown::Working(_)) || seen.contains(key));
    }
}

#[cfg(test)]
mod tests {
    use super::{KEPT, Translations, Translator, hash, init, is_on, offered, shared, texts};
    use crate::{interface, shared::AppExt, testing};
    use gpui_kit::{Task, TestAppContext};
    use turbocord_core::{InstanceId, Key, Snowflake};
    use turbocord_model::Message;
    use turbocord_translate::Language;

    fn message(content: &str) -> Message {
        Message { id: Snowflake(1), content: content.into(), ..Default::default() }
    }

    #[test]
    fn what_is_worth_translating() {
        let mut m = message("Salut");
        m.embeds.push(turbocord_model::Embed { description: Some("Bonjour".into()), ..Default::default() });
        m.embeds.push(turbocord_model::Embed { description: Some("12:30".into()), ..Default::default() });
        assert_eq!(texts(&m), ["Salut", "Bonjour"]);
        assert!(texts(&message(" 😀 12 ")).is_empty());
    }

    #[gpui_kit::test]
    fn off_means_gone(cx: &mut TestAppContext) {
        let cx = testing::window(cx);
        let channel = Key::new(InstanceId(1), Snowflake(5));
        cx.update(|_, cx| {
            init(cx);
            let this = shared(cx).unwrap();
            assert!(!is_on(cx));
            assert_eq!(offered(channel, &message("Salut"), cx), None);
            this.update(cx, |this, cx| {
                this.wanted.on = true;
                this.translator = Some(Translator::new(this.packs.clone()));
                this.choose(channel, |c| (c.automatic, c.to) = (true, Some("es".into())), cx);
                assert!(this.is_automatic(channel));
                this.keep((channel, Snowflake(1)), hash(&["Salut".into()]), false, Task::ready(()));
            });
            assert_eq!(offered(channel, &message("Salut"), cx), Some(true));
            // The message was edited since.
            assert_eq!(offered(channel, &message("Bonsoir"), cx), Some(false));
            this.update(cx, |this, cx| {
                this.follow_settings(cx);
                assert!(this.translator.is_none() && this.entries.is_empty() && !this.is_automatic(channel));
                // What was chosen is still there for the next time.
                assert_eq!(this.writes_in(channel).map(Language::code), Some("es"));
            });
            assert_eq!(interface::read(cx.core()).translated.len(), 1);
        });
    }

    #[gpui_kit::test]
    fn everything_is_translated_except_where_it_is_refused(cx: &mut TestAppContext) {
        let cx = testing::window(cx);
        let [one, other] = [5, 6].map(|id| Key::new(InstanceId(1), Snowflake(id)));
        cx.update(|_, cx| {
            init(cx);
            shared(cx).unwrap().update(cx, |this, cx| {
                this.translator = Some(Translator::new(this.packs.clone()));
                assert!(!this.is_automatic(one));
                this.wanted.all = true;
                assert!(this.is_automatic(one) && this.is_automatic(other));
                this.keep((one, Snowflake(1)), 0, true, Task::ready(()));
                this.keep((one, Snowflake(2)), 0, false, Task::ready(()));
                this.set_automatic(one, false, cx);
                assert!(!this.is_automatic(one) && this.is_automatic(other));
                let left: Vec<_> = this.entries.keys().map(|(_, id)| id.0).collect();
                assert_eq!(left, [2], "what was asked by hand stays");
                this.set_automatic(one, true, cx);
                assert!(this.is_automatic(one) && this.conversations.is_empty());
                // What was chosen for one conversation still counts without it.
                this.set_automatic(one, false, cx);
                this.wanted.all = false;
                this.set_automatic(one, true, cx);
                assert!(this.is_automatic(one) && !this.is_automatic(other));
            });
        });
    }

    #[gpui_kit::test]
    fn what_leaves_the_screen_is_given_up(cx: &mut TestAppContext) {
        let cx = testing::window(cx);
        let channel = Key::new(InstanceId(1), Snowflake(5));
        cx.update(|_, cx| {
            init(cx);
            let pane = cx.core().read(|s| s.tabs().panes()[0].id);
            shared(cx).unwrap().update(cx, |this, cx| {
                this.translator = Some(Translator::new(this.packs.clone()));
                this.choose(channel, |c| c.automatic = true, cx);
                let all = [1, 2, 3].map(Snowflake);
                this.on_screen(pane, channel, all.to_vec(), cx);
                for (id, automatic) in all.into_iter().zip([true, true, false]) {
                    this.keep((channel, id), 0, automatic, Task::ready(()));
                }
                let left = |this: &Translations| {
                    let mut left: Vec<_> = this.entries.keys().map(|(_, id)| id.0).collect();
                    left.sort_unstable();
                    left
                };
                // The last one was asked by hand.
                this.on_screen(pane, channel, vec![Snowflake(2)], cx);
                assert_eq!(left(this), [2, 3]);
                // The other conversations are not translated by themselves.
                this.on_screen(pane, Key::new(InstanceId(1), Snowflake(6)), vec![Snowflake(2)], cx);
                assert_eq!(left(this), [3]);
                assert!(this.screens.is_empty());
                for i in 10..10 + KEPT as u64 {
                    this.keep((channel, Snowflake(i)), 0, false, Task::ready(()));
                }
                assert_eq!((this.entries.len(), left(this)[0]), (KEPT, 10));
            });
        });
    }
}
