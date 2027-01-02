//! What is said in a voice message, below it: a word to press, then the text and its translation.

use super::{Changed, Speech, Trouble, hear, shared, usual};
use crate::{
    files,
    i18n::{Translate, common, invites, languages, speech as t, translate as tr},
    overlay,
    shared::{AppExt, copy},
    translate,
};
use gpui_kit::{prelude::*, *};
use std::time::Duration;
use turbocord_core::{Key, Snowflake, audio::Clip};
use turbocord_model::{Attachment, Message, MessageFlags};
use turbocord_speech::{Ask, Failure, Heard, LONGEST, Language, Need, Packs};
use turbocord_ui::{
    UiExt,
    icons::{Glyph, icon},
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color},
};

/// Kept in memory.
const KEPT: usize = 200;
/// An hour at twice the usual quality: no voice message is heavier.
const HEAVIEST: u64 = 32 << 20;

pub(super) struct Entry {
    shown: Shown,
    /// Nobody pressed the button: a failure is not worth a word.
    automatic: bool,
    /// Its age.
    number: u64,
}

enum Shown {
    Working(#[allow(dead_code, reason = "dropping it gives up")] Task<()>),
    Done(Heard, Translation),
    Failed(Trouble),
}

enum Translation {
    Nothing,
    Working(#[allow(dead_code, reason = "dropping it gives up")] Task<()>),
    Done(SharedString),
    Failed(turbocord_translate::Failure),
}

impl Entry {
    pub fn is_working(&self) -> bool {
        matches!(self.shown, Shown::Working(_))
    }
}

fn voice(message: &Message) -> Option<&Attachment> {
    let first = message.attachments.first().filter(|file| !file.url.is_empty());
    first.filter(|_| message.flags.contains(MessageFlags::IS_VOICE_MESSAGE))
}

impl Speech {
    /// Writes what is said in a voice message. By itself, only with the models that are there.
    fn write(
        &mut self,
        channel: Key,
        id: Snowflake,
        language: Option<Language>,
        automatic: bool,
        cx: &mut Context<Self>,
    ) {
        let known = cx.core().read(|s| {
            let message = &s.message(channel, id)?.message;
            let names = vec![s.display_name(channel, &message.author).to_owned(), s.channel_name(channel)];
            Some((voice(message)?.url.clone(), names))
        });
        let (Some((url, names)), Some(files)) = (known, cx.try_global::<files::Downloader>()) else { return };
        let (downloads, likely) = (files.downloads.clone(), usual(cx));
        let task = cx.spawn(async move |this, cx| {
            let sound = async {
                let file = downloads.bytes(url, HEAVIEST).await.ok()?;
                let read = move || Some(Clip::read(&file, LONGEST + Duration::from_secs(1)).ok()?.words());
                cx.background_spawn(async move { read() }).await
            };
            let result = match sound.await {
                Some(sound) => {
                    let ask = Ask { sound: sound.into(), language, likely, names, automatic };
                    hear(&this, ask, !automatic, cx).await
                }
                None => Err(Trouble::Download(t::UNREADABLE)),
            };
            let _ = this.update(cx, |this, cx| {
                let Some(entry) = this.messages.get_mut(&(channel, id)) else { return };
                let done = result.is_ok();
                entry.shown = match result {
                    Ok(heard) => Shown::Done(heard, Translation::Nothing),
                    Err(trouble) => Shown::Failed(trouble),
                };
                cx.emit(Changed::Message(channel, id));
                if done && translate::shared(cx).is_some_and(|t| t.read(cx).is_automatic(channel)) {
                    this.translate(channel, id, true, cx);
                }
            });
        });
        self.count += 1;
        let entry = Entry { shown: Shown::Working(task), automatic, number: self.count };
        self.messages.insert((channel, id), entry);
        if self.messages.len() > KEPT
            && let Some(oldest) = self.messages.iter().min_by_key(|(_, e)| e.number).map(|(key, _)| *key)
        {
            self.messages.remove(&oldest);
        }
        cx.emit(Changed::Message(channel, id));
    }

    fn translate(&mut self, channel: Key, id: Snowflake, automatic: bool, cx: &mut Context<Self>) {
        let Some(Entry { shown: Shown::Done(heard, translation), .. }) = self.messages.get_mut(&(channel, id)) else {
            return;
        };
        let Some(answer) = translate::spoken(heard.text.clone(), heard.language.code(), automatic, cx) else { return };
        let task = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                let entry = this.messages.get_mut(&(channel, id));
                if let Some(Entry { shown: Shown::Done(_, translation), .. }) = entry {
                    *translation = match answer {
                        Ok(text) => Translation::Done(text.into()),
                        Err(_) if automatic => Translation::Nothing,
                        Err(failure) => Translation::Failed(failure),
                    };
                    cx.emit(Changed::Message(channel, id));
                }
            });
        });
        *translation = Translation::Working(task);
        cx.emit(Changed::Message(channel, id));
    }

    fn hide(&mut self, channel: Key, id: Snowflake, cx: &mut Context<Self>) {
        self.messages.remove(&(channel, id));
        cx.emit(Changed::Message(channel, id));
    }
}

/// Told by each pane after drawing: voice messages are written by themselves if the user wants it.
pub fn on_screen(channel: Key, messages: &[Snowflake], cx: &mut App) {
    let Some(speech) = shared(cx).filter(|_| super::is_automatic(cx)) else { return };
    let new: Vec<_> = cx.core().read(|s| {
        let speech = speech.read(cx);
        let unknown = messages.iter().filter(|id| !speech.messages.contains_key(&(channel, **id)));
        unknown.filter(|id| s.message(channel, **id).is_some_and(|i| voice(&i.message).is_some())).copied().collect()
    });
    if !new.is_empty() {
        speech.update(cx, |speech, cx| new.into_iter().for_each(|id| speech.write(channel, id, None, true, cx)));
    }
}

/// What a word does when it is pressed.
fn link(
    id: &'static str,
    text: impl Into<SharedString>,
    on_click: impl Fn(&mut Speech, &mut Context<Speech>) + 'static,
) -> impl IntoElement {
    word(id, text).on_click(move |_, _, cx| {
        if let Some(speech) = shared(cx) {
            speech.update(cx, |this, cx| on_click(this, cx));
        }
    })
}

/// A word to press within a line.
fn word(id: &'static str, text: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .tab_index(0)
        .flex_none()
        .text_color(color(ColorRole::PRIMARY))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(|s| s.underline())
        .focus_visible(|s| s.underline())
        .child(text.into())
}

/// For when the language was not recognised: a list, those of the user first.
fn other_language(channel: Key, id: Snowflake, cx: &App) -> impl IntoElement + use<> {
    word("other-language", cx.t(t::OTHER_LANGUAGE)).on_click(move |e, window, cx| {
        overlay::menu(e.position(), window, cx, move |_, cx| {
            let lang = cx.lang();
            let entry = |language: Language| {
                MenuEntry::new(languages::spoken(lang, language), move |_, cx| {
                    if let Some(speech) = shared(cx) {
                        speech.update(cx, |this, cx| this.write(channel, id, Some(language), false, cx));
                    }
                })
            };
            let (usual, mut others) = (usual(cx), Language::all().collect::<Vec<_>>());
            others.retain(|l| !usual.contains(l));
            others.sort_by_key(|l| languages::spoken(lang, *l));
            usual.into_iter().chain(others).map(entry).collect()
        });
    })
}

/// Why nothing was written.
pub fn why(trouble: &Trouble, cx: &App) -> SharedString {
    let lang = cx.lang();
    match trouble {
        Trouble::Download(text) => cx.t(*text),
        Trouble::Speech(failure) => match failure {
            Failure::Silence => cx.t(t::SILENCE),
            Failure::Missing(Need::Language(language)) => t::missing(lang, languages::spoken(lang, *language)).into(),
            Failure::Missing(Need::Ears) => cx.t(t::MISSING_EARS),
            Failure::TooLong => cx.t(t::TOO_LONG),
            Failure::Damaged => cx.t(t::DAMAGED),
            Failure::Broken => cx.t(t::BROKEN),
        },
    }
}

/// `None` for what is not a voice message, and while the feature is off.
pub fn note(channel: Key, message: &Message, cx: &App) -> Option<AnyElement> {
    voice(message)?;
    let speech = shared(cx).filter(|_| cx.core().read(|s| s.settings.features.transcribe))?;
    let (this, id, lang) = (speech.read(cx), message.id, cx.lang());
    let m = cx.ui().metrics();
    let quiet = color(ColorRole::ON_SURFACE_VARIANT);
    let line = || {
        let line = div().flex().flex_wrap().items_center().gap_x(px(m.gap)).type_scale(Type::Small).text_color(quiet);
        line.child(icon(Glyph::Note, px(14.0)))
    };
    let write = move |label| link("transcribe", cx.t(label), move |this, cx| this.write(channel, id, None, false, cx));
    let hide = || link("hide", cx.t(tr::HIDE_SHORT), move |this, cx| this.hide(channel, id, cx));
    let entry = this.messages.get(&(channel, id));
    let entry = entry.filter(|e| !e.automatic || !matches!(e.shown, Shown::Failed(_)));
    let (head, text, translation) = match entry.map(|e| &e.shown) {
        None => (line().child(write(t::TRANSCRIBE)), None, None),
        Some(Shown::Working(_)) => {
            let said = match this.downloads.iter().next() {
                Some((need, download)) => t::downloading(
                    lang,
                    crate::format::bytes(lang, download.received),
                    crate::format::bytes(lang, Packs::size(*need)),
                )
                .into(),
                None => cx.t(t::TRANSCRIBING),
            };
            (line().child(said).child(hide()), None, None)
        }
        Some(Shown::Failed(trouble)) => {
            let again = !matches!(trouble, Trouble::Speech(Failure::Silence | Failure::TooLong));
            let head = line().child(why(trouble, cx)).children(again.then(|| write(common::RETRY)));
            let other = matches!(trouble, Trouble::Speech(Failure::Silence | Failure::Missing(Need::Language(_))));
            let other = other.then(|| other_language(channel, id, cx));
            (head.children(other).child(hide()), None, None)
        }
        Some(Shown::Done(heard, translation)) => {
            let text = heard.text.clone();
            let copy = link("copy", cx.t(invites::COPY), move |_, cx| copy(text.clone(), cx));
            let can = translate::is_foreign(heard.language.code(), cx);
            let packs = match translation {
                Translation::Failed(failure) => translate::waits_for(failure, cx),
                _ => Vec::new(),
            };
            let waits = match translation {
                Translation::Nothing => false,
                // Once its pack is there, it is worth another try.
                Translation::Failed(turbocord_translate::Failure::Missing(..)) => !packs.is_empty(),
                _ => true,
            };
            let offer = (can && !waits).then(|| {
                link("translate", cx.t(tr::TRANSLATE), move |this, cx| this.translate(channel, id, false, cx))
            });
            let title = t::transcribed(lang, languages::spoken(lang, heard.language));
            let head =
                line().child(title).child(other_language(channel, id, cx)).child(copy).children(offer).child(hide());
            let below = match translation {
                Translation::Nothing => None,
                Translation::Working(_) => Some(line().child(cx.t(tr::TRANSLATING)).into_any_element()),
                Translation::Failed(turbocord_translate::Failure::Missing(..)) => (!packs.is_empty()).then(|| {
                    let packs = packs.into_iter().map(|(state, action)| line().child(state).child(action));
                    div().flex().flex_col().children(packs).into_any_element()
                }),
                Translation::Failed(failure) => Some(line().child(translate::reason(failure, cx)).into_any_element()),
                Translation::Done(text) => {
                    let sign = icon(Glyph::Translate, px(14.0)).text_color(color(ColorRole::PRIMARY));
                    let place = div().flex().gap(px(6.0)).child(div().pt(px(3.0)).child(sign));
                    Some(place.child(div().flex_1().min_w_0().child(text.clone())).into_any_element())
                }
            };
            (head, Some(heard.text.clone()), below)
        }
    };
    let bar =
        text.is_some().then(|| div().flex_none().w(px(3.0)).rounded_full().bg(color(ColorRole::PRIMARY)).opacity(0.6));
    let text = text.map(|text| div().debug_selector(|| "transcript".into()).child(text));
    let column =
        div().flex().flex_col().flex_1().min_w_0().gap(px(2.0)).child(head).children(text).children(translation);
    Some(div().id("speech").flex().w_full().gap(px(10.0)).children(bar).child(column).into_any_element())
}
