//! What fills the middle of the window when it is not a conversation.

pub mod discover;
mod forum;
mod friends;
pub mod requests;

pub use forum::{Forum, tag_name};
pub use friends::Friends;
pub use requests::Requests;

use crate::i18n::{Translate, pages as t};
use gpui_kit::{App, IntoElement};
use turbocord_ui::{icons::Glyph, page::EmptyState};

pub fn nothing(cx: &App) -> impl IntoElement + use<> {
    EmptyState::new(Glyph::Explore, cx.t(t::NOTHING)).detail(cx.t(t::NOTHING_DETAIL))
}
