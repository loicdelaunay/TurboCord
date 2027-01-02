//! What appears under a message that was translated, or that could not be.

use super::{Progress, Shown, Translations, shared};
use crate::{
    format,
    i18n::{Translate, common, languages, translate as t},
    overlay,
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_core::Key;
use turbocord_model::Message;
use turbocord_translate::{Failure, Language, Packs};
use turbocord_ui::{
    UiExt,
    icons::{Glyph, icon},
    markdown::{TextResolver, render},
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color},
};

/// A word to press within a line.
fn link(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    on_click: impl Fn(&mut Translations, &ClickEvent, &mut Window, &mut Context<Translations>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .role(Role::Button)
        .tab_index(0)
        .flex_none()
        .text_color(color(ColorRole::PRIMARY))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(|s| s.underline())
        .focus_visible(|s| s.underline())
        .child(text.into())
        .on_click(move |e, window, cx| {
            if let Some(translations) = shared(cx) {
                translations.update(cx, |this, cx| on_click(this, e, window, cx));
            }
        })
}

/// Why there is no translation.
pub fn reason(failure: &Failure, cx: &App) -> SharedString {
    let lang = cx.lang();
    match failure {
        Failure::Unknown => cx.t(t::UNKNOWN),
        Failure::Known(language) => t::already(lang, languages::name(lang, *language)).into(),
        Failure::Missing(_, needed) => {
            let names: Vec<_> = needed.iter().map(|l| languages::title(lang, *l)).collect();
            t::missing(lang, names.join(", ")).into()
        }
        Failure::TooLong => cx.t(t::TOO_LONG),
        Failure::TooSlow => cx.t(t::TOO_SLOW),
        Failure::Damaged => cx.t(t::DAMAGED),
        Failure::Broken => cx.t(t::BROKEN),
    }
}

/// `None` when nobody wants this message translated.
pub fn note(channel: Key, message: &Message, names: &Rc<dyn TextResolver>, cx: &App) -> Option<AnyElement> {
    let translations = shared(cx)?;
    let this = translations.read(cx);
    let entry = this.visible(channel, message)?;
    let id = message.id;
    let lang = cx.lang();
    let m = cx.ui().metrics();
    let line = || {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(m.gap))
            .type_scale(Type::Small)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
    };
    let hide = || link("hide", cx.t(t::HIDE_SHORT), move |this, _, _, cx| this.hide(channel, id, cx));
    let choose = |label| {
        link("choose", cx.t(label), move |this, e, window, cx| {
            let ready: Vec<_> = languages::all(cx.lang()).filter(|l| this.has(*l)).collect();
            let at = e.position();
            window.defer(cx, move |window, cx| {
                overlay::menu(at, window, cx, move |_, cx| {
                    let entry = |language: &Language| {
                        let language = *language;
                        MenuEntry::new(languages::title(cx.lang(), language), move |_, cx| {
                            if let Some(translations) = shared(cx) {
                                translations.update(cx, |this, cx| this.translate(channel, id, Some(language), cx));
                            }
                        })
                    };
                    ready.iter().map(entry).collect()
                });
            });
        })
    };
    let glyph = |ink| icon(Glyph::Translate, px(14.0)).text_color(color(ink));
    let quiet = ColorRole::ON_SURFACE_VARIANT;
    let (head, texts) = match &entry.shown {
        Shown::Working(_) => (line().child(glyph(quiet)).child(cx.t(t::TRANSLATING)).child(hide()), None),
        Shown::Done { from, to, texts } => {
            let title = t::translated(lang, languages::name(lang, *from), languages::name(lang, *to));
            (line().child(glyph(ColorRole::PRIMARY)).child(title).child(hide()), Some(texts))
        }
        Shown::Failed(failure @ Failure::Missing(_, needed)) => {
            let head = line().child(glyph(quiet));
            let note = match needed.as_slice() {
                [language] => {
                    let (state, action) = missing(this, *language, cx);
                    head.child(state.map_or_else(|| reason(failure, cx), Into::into)).child(action).child(hide())
                }
                several => {
                    let packs = several.iter().map(|language| {
                        let (state, action) = missing(this, *language, cx);
                        line().child(state.unwrap_or_else(|| languages::title(lang, *language))).child(action)
                    });
                    let packs: Vec<_> = packs.collect();
                    let head = head.child(reason(failure, cx)).child(hide());
                    div().flex().flex_col().child(head).children(packs)
                }
            };
            (note, None)
        }
        Shown::Failed(failure) => {
            let head = line().child(glyph(quiet)).child(reason(failure, cx));
            let head = match failure {
                Failure::Unknown => head.child(choose(t::CHOOSE)),
                // The detection may be wrong.
                Failure::Known(_) => head.child(choose(t::OTHER)),
                Failure::TooLong => head,
                _ => head.child(link("again", cx.t(common::RETRY), move |this, _, _, cx| {
                    this.translate(channel, id, None, cx);
                })),
            };
            (head.child(hide()), None)
        }
    };
    let texts = texts.into_iter().flat_map(|texts| texts.iter().enumerate());
    let texts = texts.map(|(i, text)| render(("translation", i), text, names, None));
    Some(
        div()
            .id("translation")
            .flex()
            .w_full()
            .gap(px(10.0))
            .child(div().flex_none().w(px(3.0)).rounded_full().bg(color(ColorRole::PRIMARY)).opacity(0.6))
            .child(div().flex().flex_col().flex_1().min_w_0().gap(px(2.0)).child(head).children(texts))
            .into_any_element(),
    )
}

/// What a translation waits for, for something that is not a message: each pack with the way to get it. Nothing
/// once they came.
pub fn waits_for(failure: &Failure, cx: &App) -> Vec<(SharedString, AnyElement)> {
    let (Failure::Missing(_, needed), Some(translations)) = (failure, shared(cx)) else { return Vec::new() };
    let this = translations.read(cx);
    let absent = needed.iter().filter(|language| !this.has(**language));
    let offer = |language: &Language| {
        let (state, action) = missing(this, *language, cx);
        let alone = || t::missing(cx.lang(), languages::title(cx.lang(), *language));
        (state.unwrap_or_else(alone).into(), action)
    };
    absent.map(offer).collect()
}

/// How the download of a pack goes, if there is one, and what to press.
fn missing(this: &Translations, language: Language, cx: &App) -> (Option<String>, AnyElement) {
    let lang = cx.lang();
    let size = format::bytes(lang, Packs::size(language));
    let about = |state: String| Some(t::about_pack(lang, languages::title(lang, language), state));
    let id = |what: &str| ElementId::Name(format!("{what}-{}", language.code()).into());
    let download = |label| link(id("download"), label, move |this, _, _, cx| this.download(language, cx));
    match this.progress(language) {
        Some(Progress::Running(done)) => (
            about(t::downloading(lang, format::bytes(lang, done), size)),
            link(id("cancel"), cx.t(t::CANCEL), move |this, _, _, cx| this.cancel(language, cx)).into_any_element(),
        ),
        Some(Progress::Failed(why)) => {
            (about(why.get(lang).to_owned()), download(cx.t(common::RETRY)).into_any_element())
        }
        // The settings brought it meanwhile.
        None if this.has(language) => (None, div().into_any_element()),
        None => (None, download(t::download(lang, size).into()).into_any_element()),
    }
}
