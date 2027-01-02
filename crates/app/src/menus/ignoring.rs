//! Ignoring someone: what they write is folded and silent here, and they are not told.

use crate::{
    i18n::{Translate, people as t},
    overlay::{self, Confirm},
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::Key;
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color},
};

pub fn is_ignored(person: Key, cx: &App) -> bool {
    cx.core().read(|s| s.instance(person.instance).is_some_and(|i| i.is_ignored(person.id)))
}

pub fn stop(person: Key, cx: &mut App) {
    act(cx, |core| async move { core.ignore(person, false).await });
}

/// Above blocking, which is the stronger of the two.
pub fn entry(person: Key, name: &str, cx: &App) -> MenuEntry {
    if is_ignored(person, cx) {
        return MenuEntry::new(cx.t(t::STOP_IGNORING), move |_, cx| stop(person, cx)).icon(Glyph::Visibility);
    }
    let title: SharedString = t::ignore_title(cx.lang(), name).into();
    MenuEntry::new(cx.t(t::IGNORE), move |window, cx| {
        let question =
            Confirm { title: title.clone(), text: cx.t(t::IGNORE_TEXT), action: cx.t(t::IGNORE), danger: false };
        overlay::confirm(question, window, cx, move |_, cx| {
            act(cx, |core| async move { core.ignore(person, true).await });
        });
    })
    .icon(Glyph::VisibilityOff)
}

/// In the profile of someone we ignore: it says so, and how to stop.
pub fn note(person: Key, cx: &App) -> Option<AnyElement> {
    let m = cx.ui().metrics();
    is_ignored(person, cx).then(|| {
        div()
            .flex()
            .items_center()
            .gap(px(m.gap))
            .type_scale(Type::Small)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .child(icon(Glyph::VisibilityOff, px(m.icon_small)))
            .child(div().flex_1().min_w_0().child(cx.t(t::IGNORED_MARK)))
            .child(
                button("stop-ignoring", cx.t(t::STOP_IGNORING), Emphasis::Text, cx)
                    .on_click(move |_, _, cx| stop(person, cx)),
            )
            .into_any_element()
    })
}
