//! What fills the middle of the window when it is not a conversation.

pub mod discover;
mod forum;
mod friends;

pub use forum::{Forum, tag_name};
pub use friends::Friends;

use crate::{
    i18n::{Translate, pages as t},
    shared::AppExt,
};
use gpui_kit::{App, IntoElement};
use turbocord_core::Key;
use turbocord_ui::{icons::Glyph, page::EmptyState};

/// A voice channel: it is listed so that nobody looks for it, with the truth about it.
pub fn voice(channel: Key, cx: &App) -> impl IntoElement + use<> {
    let name = cx.core().read(|s| s.channel_name(channel));
    EmptyState::new(Glyph::Voice, cx.t(t::VOICE_TITLE)).detail(t::voice_detail(cx.lang(), name))
}

pub fn nothing(cx: &App) -> impl IntoElement + use<> {
    EmptyState::new(Glyph::Explore, cx.t(t::NOTHING)).detail(cx.t(t::NOTHING_DETAIL))
}
