//! Super reactions: giving one, and why not. Official Discord keeps them for its
//! subscribers, so many a week: that is said, and nothing tries to go around it.

use super::emoji;
use crate::{
    i18n::{Translate, people as t},
    overlay,
    shared::{AppExt, act},
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::{Key, Snowflake, state::Locked};
use turbocord_model::Emoji;
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

/// Whether they exist for this message, and what is missing to give one.
fn allowed(channel: Key, message: Snowflake, cx: &App) -> Option<Result<(), Locked>> {
    cx.core().read(|s| s.super_reactions(channel, &s.message(channel, message)?.message))
}

/// A click on the chip of one: gives ours, or takes it back.
pub fn toggle(channel: Key, message: Snowflake, emoji: Emoji, cx: &mut App) {
    let mine = cx.core().read(|s| {
        let item = s.message(channel, message);
        item.is_some_and(|i| i.message.reactions.iter().any(|r| r.me_burst && r.emoji.same(&emoji)))
    });
    match allowed(channel, message, cx) {
        Some(Err(Locked::Nitro)) if !mine => overlay::toast(cx.t(t::SUPER_NEEDS_NITRO), cx),
        Some(Err(locked)) if !mine => overlay::toast(emoji::reason(locked, cx.lang()), cx),
        _ => act(cx, |core| async move { core.toggle_super_reaction(channel, message, emoji).await }),
    }
}

/// Below "Add reaction" in the menu of a message.
pub fn entry(channel: Key, message: Snowflake, at: Point<Pixels>, cx: &App) -> Option<MenuEntry> {
    let allowed = allowed(channel, message, cx)?;
    let entry = MenuEntry::new(cx.t(t::SUPER_REACTION), move |window: &mut Window, cx: &mut App| {
        emoji::super_react(channel, message, at, window, cx);
    });
    let entry = entry.icon(Glyph::StarFill);
    Some(match allowed {
        Ok(()) => entry,
        Err(locked) => entry.detail(emoji::reason(locked, cx.lang())).disabled(true),
    })
}
