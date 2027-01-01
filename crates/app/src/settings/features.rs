//! What TurboCord has and Discord has not, each with its own switch.

use super::{chat::toggle, translator::TranslatorSettings};
use crate::{
    bridge::follow,
    i18n::{Translate, calls, features as t, people},
    player,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::Change;
use turbocord_ui::{
    UiExt,
    controls::switch,
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct Features {
    translator: Entity<TranslatorSettings>,
    /// As it was last drawn everywhere.
    decorations: bool,
    _follow: Subscription,
}

impl Features {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            if batch.has(Change::Settings) {
                let now = cx.core().read(|s| s.settings.features.decorations);
                if std::mem::replace(&mut this.decorations, now) != now {
                    // People are everywhere.
                    cx.refresh_windows();
                }
                cx.notify();
            }
        });
        let decorations = cx.core().read(|s| s.settings.features.decorations);
        Self { decorations, translator: cx.new(TranslatorSettings::new), _follow: follow }
    }
}

impl Render for Features {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on = cx.core().read(|s| s.settings.features.clone());
        // One field of the settings, with its texts.
        macro_rules! feature {
            ($field:ident, $title:ident, $detail:ident) => {
                toggle(stringify!($field), t::$title, Some(t::$detail), on.$field, |s, on| s.features.$field = on, cx)
            };
        }
        let writing = [
            feature!(typing_button, TYPING_BUTTON, TYPING_BUTTON_DETAIL),
            feature!(split_long, SPLIT, SPLIT_DETAIL),
            feature!(hide_locked_emojis, LOCKED_EMOJIS, LOCKED_EMOJIS_DETAIL),
        ];
        let reading =
            [feature!(read_all_button, READ_ALL, READ_ALL_DETAIL), feature!(translator, TRANSLATOR, TRANSLATOR_DETAIL)];
        let player = if player::AVAILABLE {
            feature!(player, PLAYER, PLAYER_DETAIL)
        } else {
            let control = switch("player", cx.t(t::PLAYER), false, |_, _, _| ()).disabled(true);
            SettingRow::new(cx.t(t::PLAYER)).detail(cx.t(t::PLAYER_UNAVAILABLE)).control(control).into_any_element()
        };
        let media = [
            feature!(gallery, GALLERY, GALLERY_DETAIL),
            feature!(save_button, SAVE, SAVE_DETAIL),
            feature!(reverse_search, REVERSE, REVERSE_DETAIL),
            player,
        ];
        let decorations = toggle(
            "decorations",
            people::DECORATIONS,
            Some(people::DECORATIONS_DETAIL),
            on.decorations,
            |s, on| s.features.decorations = on,
            cx,
        );
        let timer = toggle(
            "call_timer",
            calls::TIMER,
            Some(calls::TIMER_DETAIL),
            on.call_timer,
            |s, on| s.features.call_timer = on,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(div().type_scale(Type::Body).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::INTRO)))
            .child(setting_group(Some(cx.t(t::WRITING)), writing, cx))
            .child(setting_group(Some(cx.t(t::READING)), reading, cx))
            .children(on.translator.then(|| self.translator.clone()))
            .child(setting_group(Some(cx.t(t::MEDIA)), media, cx))
            .child(setting_group(Some(cx.t(people::DECORATIONS)), [decorations], cx))
            .child(setting_group(Some(cx.t(calls::CALLS)), [timer], cx))
    }
}
