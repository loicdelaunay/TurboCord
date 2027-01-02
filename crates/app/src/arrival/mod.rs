//! What a guild asks of those who join it: its questions, shown once on arrival then under
//! "Channels & Roles", and its rules, in place of the message field until they are accepted.

mod questions;
mod rules;

use crate::{
    bridge::Batch,
    i18n::{Lang, arrival as t},
    overlay,
    shared::{AppExt, with_window},
    shell::with_shell,
};
use gpui_kit::{prelude::*, *};
use questions::Questions;
use std::collections::HashSet;
use turbocord_core::{Change, Key, state::Waiting};

pub use rules::open as read_rules;

/// Guilds whose questions were shown since the application started: closing them is an answer.
#[derive(Default)]
struct Greeted(HashSet<Key>);

impl Global for Greeted {}

/// Why one cannot write in a guild yet, for the message field.
pub fn why(waiting: &Waiting, lang: Lang) -> SharedString {
    match waiting {
        Waiting::Rules => t::WAIT_RULES.get(lang).into(),
        Waiting::Moderators => t::WAIT_MODERATORS.get(lang).into(),
        Waiting::Refused(Some(reason)) if !reason.is_empty() => t::refused_because(lang, reason).into(),
        Waiting::Refused(_) => t::WAIT_REFUSED.get(lang).into(),
    }
}

/// Shows the questions of the guild on screen to who just joined it. Nothing happens where there
/// is none, or where the server does not know of them.
pub fn greet(batch: &Batch, cx: &mut App) {
    let may = |c: &Change| matches!(c, Change::Tabs | Change::Guild(_) | Change::Guilds | Change::Channels(_));
    if !batch.any(may) {
        return;
    }
    let guild = cx.core().read(|s| s.shown_guild().filter(|g| !s.view.covered && s.is_arriving(*g)));
    let Some(guild) = guild.filter(|g| cx.default_global::<Greeted>().0.insert(*g)) else { return };
    let core = cx.core().clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let Ok(known) = core.onboarding(guild).await else { return };
        if !known.enabled || !known.prompts.iter().any(|p| p.in_onboarding && !p.options.is_empty()) {
            return;
        }
        cx.update(|cx| {
            with_window(cx, move |window, cx| {
                // Gone elsewhere meanwhile, or busy: next time.
                let there = cx.core().read(|s| !s.view.covered && s.shown_guild() == Some(guild));
                if !there || overlay::is_open(cx) {
                    cx.default_global::<Greeted>().0.remove(&guild);
                    return;
                }
                let page = cx.new(|cx| Questions::arriving(guild, known, cx));
                with_shell(window, cx, |shell, window, cx| shell.open_page(page, window, cx));
            });
        });
    })
    .detach();
}

/// The questions of a guild with our answers, to change them.
pub fn open(guild: Key, window: &mut Window, cx: &mut App) {
    let page = cx.new(|cx| Questions::later(guild, cx));
    with_shell(window, cx, |shell, window, cx| shell.open_page(page, window, cx));
}
