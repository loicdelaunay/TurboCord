//! What TurboCord has and Discord has not, each with its own switch.

use super::{chat::toggle, translator::TranslatorSettings};
use crate::{
    bridge::follow,
    games::Games,
    i18n::{Text, Translate, calls, features as t, people},
    player,
    shared::AppExt,
    speech::SpeechSettings,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, EditsShown};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, segmented, switch},
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct Features {
    translator: Entity<TranslatorSettings>,
    speech: Entity<SpeechSettings>,
    games: Option<Entity<Games>>,
    _games: Option<Subscription>,
    /// As it was last drawn everywhere.
    decorations: bool,
    _follow: Subscription,
}

impl Features {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            if batch.has(Change::Settings) || batch.has(Change::Instances) {
                let now = cx.core().read(|s| s.settings.features.decorations);
                if std::mem::replace(&mut this.decorations, now) != now {
                    // People are everywhere.
                    cx.refresh_windows();
                }
                cx.notify();
            }
        });
        let games = crate::games::entity(cx);
        let told = games.as_ref().map(|games| cx.observe(games, |_, _, cx| cx.notify()));
        let decorations = cx.core().read(|s| s.settings.features.decorations);
        Self {
            decorations,
            translator: cx.new(TranslatorSettings::new),
            speech: cx.new(SpeechSettings::new),
            games,
            _games: told,
            _follow: follow,
        }
    }
}

const EDITS: [(&str, Text, EditsShown); 3] = [
    ("below", t::EDITS_BELOW, EditsShown::Below),
    ("inline", t::EDITS_INLINE, EditsShown::Inline),
    ("hover", t::EDITS_HOVER, EditsShown::Hover),
];

fn edits_shown(chosen: EditsShown, cx: &App) -> AnyElement {
    let selected = EDITS.iter().find(|(.., look)| *look == chosen).map_or("below", |(name, ..)| *name);
    let options = EDITS.iter().map(|(name, label, _)| (SharedString::from(*name), cx.t(*label))).collect::<Vec<_>>();
    let set = |name: &SharedString, _: &mut Window, cx: &mut App| {
        if let Some((.., look)) = EDITS.iter().find(|(known, ..)| *known == name.as_ref()) {
            cx.core().update_settings(|s| s.features.edits_shown = *look);
        }
    };
    let choice = segmented("edits-shown", cx.t(t::EDITS_SHOWN), options, selected, set, cx);
    let row = SettingRow::new(cx.t(t::EDITS_SHOWN)).detail(cx.t(t::EDITS_SHOWN_DETAIL)).below();
    row.control(choice).into_any_element()
}

/// How many deleted messages to keep.
const MOST: [u32; 4] = [100, 500, 1000, 5000];

fn kept(most: u32, cx: &App) -> AnyElement {
    let options = MOST.iter().map(|n| (SharedString::from(n.to_string()), SharedString::from(n.to_string())));
    let set = |chosen: &SharedString, _: &mut Window, cx: &mut App| {
        if let Ok(most) = chosen.parse() {
            cx.core().update_settings(|s| s.features.keep_most = most);
        }
    };
    let choice = segmented("keep-most", cx.t(t::KEEP_MOST), options, most.to_string(), set, cx);
    let now = cx.core().read(|s| s.ghosts());
    let forget = button("forget", cx.t(t::FORGET), Emphasis::Text, cx).disabled(now == 0).on_click(|_, window, cx| {
        cx.core().forget_deleted();
        window.refresh();
    });
    let control = div().flex().flex_wrap().items_center().gap(px(cx.ui().metrics().gap)).child(choice).child(forget);
    let row = SettingRow::new(cx.t(t::KEEP_MOST)).detail(t::kept(cx.lang(), now)).below();
    row.control(control).into_any_element()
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
        let mut reading = vec![
            feature!(read_all_button, READ_ALL, READ_ALL_DETAIL),
            feature!(translator, TRANSLATOR, TRANSLATOR_DETAIL),
        ];
        if on.translator {
            reading.push(feature!(translate_all, TRANSLATE_ALL, TRANSLATE_ALL_DETAIL));
        }
        let mut voices = vec![feature!(transcribe, TRANSCRIBE, TRANSCRIBE_DETAIL)];
        if on.transcribe {
            voices.push(feature!(transcribe_all, TRANSCRIBE_ALL, TRANSCRIBE_ALL_DETAIL));
        }
        voices.push(feature!(take_notes, NOTES, NOTES_DETAIL));
        if on.take_notes {
            let open = button("notes", cx.t(t::OPEN_NOTES), Emphasis::Tonal, cx)
                .on_click(|_, window, cx| crate::notes::open(None, window, cx));
            voices.push(SettingRow::new(cx.t(crate::i18n::notes::TITLE)).control(open).into_any_element());
        }
        let mut past = vec![feature!(keep_deleted, KEEP_DELETED, KEEP_DELETED_DETAIL)];
        if on.keep_deleted {
            past.push(feature!(deletion_on_hover, DELETION_HOVER, DELETION_HOVER_DETAIL));
        }
        past.push(feature!(keep_edits, KEEP_EDITS, KEEP_EDITS_DETAIL));
        if on.keep_edits {
            past.push(edits_shown(on.edits_shown, cx));
        }
        if on.keep_deleted || on.keep_edits {
            past.push(feature!(keep_own, KEEP_OWN, KEEP_OWN_DETAIL));
            past.push(feature!(keep_bots, KEEP_BOTS, KEEP_BOTS_DETAIL));
        }
        if on.keep_deleted {
            past.push(kept(on.keep_most, cx));
        }
        let player = if player::AVAILABLE {
            feature!(player, PLAYER, PLAYER_DETAIL)
        } else {
            let control = switch("player", cx.t(t::PLAYER), false, |_, _, _| ()).disabled(true);
            SettingRow::new(cx.t(t::PLAYER)).detail(cx.t(t::PLAYER_UNAVAILABLE)).control(control).into_any_element()
        };
        let decorations = toggle(
            "decorations",
            people::DECORATIONS,
            Some(people::DECORATIONS_DETAIL),
            on.decorations,
            |s, on| s.features.decorations = on,
            cx,
        );
        let media = [
            feature!(gallery, GALLERY, GALLERY_DETAIL),
            feature!(save_button, SAVE, SAVE_DETAIL),
            feature!(reverse_search, REVERSE, REVERSE_DETAIL),
            decorations,
            player,
        ];
        let timer = toggle(
            "call_timer",
            calls::TIMER,
            Some(calls::TIMER_DETAIL),
            on.call_timer,
            |s, on| s.features.call_timer = on,
            cx,
        );
        let mut games = vec![feature!(detect_games, DETECT_GAMES, DETECT_GAMES_DETAIL)];
        if on.detect_games {
            let trouble = self.games.as_ref().and_then(|games| games.read(cx).trouble());
            let playing = cx.core().read(|s| s.playing.as_ref().map(|game| game.name.clone()));
            let now = match (playing, trouble) {
                (Some(name), _) => t::game_found(cx.lang(), name).into(),
                (None, Some(trouble)) => cx.t(trouble),
                (None, None) => cx.t(t::GAME_NONE),
            };
            games.push(SettingRow::new(now).into_any_element());
        }
        games.push(feature!(game_button, GAME_BUTTON, GAME_BUTTON_DETAIL));
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(div().type_scale(Type::Body).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::INTRO)))
            .child(setting_group(Some(cx.t(t::WRITING)), writing, cx))
            .child(setting_group(Some(cx.t(t::READING)), reading, cx))
            .children(on.translator.then(|| self.translator.clone()))
            .child(setting_group(Some(cx.t(t::VOICES)), voices, cx))
            .children((on.transcribe || on.take_notes).then(|| self.speech.clone()))
            .child(setting_group(Some(cx.t(t::PAST)), past, cx))
            .child(setting_group(Some(cx.t(t::MEDIA)), media, cx))
            .child(setting_group(Some(cx.t(calls::CALLS)), [timer], cx))
            .child(setting_group(Some(cx.t(t::GAMES)), games, cx))
    }
}
