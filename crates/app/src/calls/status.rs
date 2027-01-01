//! What a voice channel says of itself: a few words below its name.

use crate::{
    chat,
    dialogs::form::Form,
    i18n::{Lang, Translate, common, live as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, Snowflake, State, composer::to_wire, markup, state::MAX_STATUS};
use turbocord_ui::{
    UiExt,
    base::tip,
    icons::{Glyph, icon},
    markdown::{RichText, parse_inline},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Asks what goes on there. Nothing written takes the status away.
pub fn edit(channel: Key, window: &mut Window, cx: &mut App) {
    let (text, names) = cx.core().read(|s| markup::editable(s, channel, s.voice_status(channel).unwrap_or_default()));
    let lang = cx.lang();
    Form::new(cx.t(t::STATUS), cx.t(common::SAVE))
        .text(cx.t(t::STATUS_DETAIL))
        .optional(cx.t(t::STATUS_FIELD), text)
        .check(move |values| {
            let long = values.iter().any(|text| text.chars().count() > MAX_STATUS);
            long.then(|| t::too_long(lang, MAX_STATUS).into())
        })
        .open(window, cx, move |values, core| {
            let status = values.into_iter().next().map(|text| to_wire(&text, &names));
            async move { core.set_voice_status(channel, status).await }
        });
}

/// A line below a voice channel in the sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Note {
    /// Its status, or the topic of a stage.
    Words,
    /// How many people listen to a stage.
    Audience,
}

/// Those of a channel: before the people, and after them.
pub fn notes(state: &State, channel: Key) -> (Option<Note>, Option<Note>) {
    let stage = state.stage(channel);
    let listeners = stage.as_ref().is_some_and(|stage| !stage.audience.is_empty() || !stage.asking.is_empty());
    (words(state, channel).map(|_| Note::Words), listeners.then_some(Note::Audience))
}

/// What is said of a channel, as it was written.
pub fn words(state: &State, channel: Key) -> Option<String> {
    let topic = state.stage(channel).and_then(|stage| stage.topic).filter(|topic| !topic.trim().is_empty());
    topic.or_else(|| state.voice_status(channel).map(str::to_owned))
}

fn listeners(state: &State, channel: Key, lang: Lang) -> Option<String> {
    let stage = state.stage(channel)?;
    let count = stage.audience.len() + stage.asking.len();
    Some(crate::i18n::plural(lang, count as u64, t::LISTENER, t::LISTENERS))
}

/// One of these lines, as high as a small text. `indent` is where the name of the channel starts.
pub fn line(channel: Key, note: Note, indent: f32, cx: &App) -> AnyElement {
    let m = cx.ui().metrics();
    let lang = cx.lang();
    let line = div()
        .id(("note", note as usize))
        .debug_selector(move || format!("note-{}-{}", channel.id, note as usize))
        .flex()
        .items_center()
        .w_full()
        .gap(px(m.gap * 0.5))
        .pl(px(m.gap * 2.0 + indent))
        .pr(px(m.gap))
        .overflow_hidden()
        .type_scale(Type::Small)
        .text_color(color(ColorRole::ON_SURFACE_VARIANT));
    match note {
        Note::Words => {
            let (words, plain, editable) = cx.core().read(|s| {
                let words = words(s, channel).unwrap_or_default();
                let plain = markup::plain(s, channel, &words);
                (words, plain, s.may_set_status(channel))
            });
            line.child(one_line(channel, &words)).tooltip(tip(plain)).when(editable, |line| {
                line.role(Role::Button).aria_label(cx.t(t::EDIT_STATUS)).cursor_pointer().on_click(
                    move |_, window, cx| {
                        cx.stop_propagation();
                        edit(channel, window, cx);
                    },
                )
            })
        }
        Note::Audience => {
            let listeners = cx.core().read(|s| listeners(s, channel, lang)).unwrap_or_default();
            line.child(icon(Glyph::Headphones, px(m.icon_small * 0.8))).child(div().truncate().child(listeners))
        }
    }
    .into_any_element()
}

/// The words with their emoji, whatever does not fit being left out.
fn one_line(channel: Key, words: &str) -> Div {
    let words = words.replace('\n', " ");
    let text = RichText::new("words", parse_inline(&words), chat::names(channel));
    div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text)
}

/// The same on the page of the channel, with the way to change it. `None` when there is nothing to say.
pub fn banner(channel: Key, cx: &App) -> Option<AnyElement> {
    let m = cx.ui().metrics();
    let (words, editable) = cx.core().read(|s| (words(s, channel), s.may_set_status(channel)));
    let pencil = || icon(Glyph::Edit, px(m.icon_small));
    let line = div()
        .id("words")
        .debug_selector(|| "channel-status".into())
        .flex()
        .flex_none()
        .max_w_full()
        .mx_auto()
        .items_center()
        .gap(px(m.gap * 0.75))
        .px(px(m.gap * 1.25))
        .py(px(m.gap * 0.5))
        .mt(px(m.gap))
        .rounded(cx.ui().radius(12.0))
        .text_color(color(ColorRole::ON_SURFACE_VARIANT));
    let line = if editable {
        line.role(Role::Button)
            .aria_label(cx.t(if words.is_some() { t::EDIT_STATUS } else { t::SET_STATUS }))
            .tab_index(0)
            .cursor_pointer()
            .hover(|s| s.bg(turbocord_ui::theme::tint(ColorRole::ON_SURFACE, 0.08)))
            .focus_visible(|s| s.shadow(turbocord_ui::base::focus_ring()))
            .on_click(move |_, window, cx| edit(channel, window, cx))
    } else {
        line
    };
    match words {
        Some(words) => {
            let text = RichText::new("text", parse_inline(&words), chat::names(channel));
            let text = div().min_w_0().max_h(px(66.0 * m.text_scale)).overflow_hidden().child(text);
            Some(line.child(text).children(editable.then(pencil)).into_any_element())
        }
        None if editable => Some(line.child(pencil()).child(cx.t(t::SET_STATUS)).into_any_element()),
        None => None,
    }
}

/// Who is shown below a channel: everybody, or only who speaks on a stage.
pub fn people(state: &State, channel: Key) -> Vec<Snowflake> {
    match state.stage(channel) {
        Some(stage) => stage.speakers,
        None => super::names_of(state, channel),
    }
}
