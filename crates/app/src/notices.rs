//! What happens once, as opposed to a state to look at.

use crate::{background, i18n::Translate, overlay::toast};
use gpui_kit::App;
use turbocord_core::Notice;

pub fn received(notice: Notice, cx: &mut App) {
    match notice {
        Notice::Notify(notification) => background::notify::message(notification, cx),
        // The banner of the instance says it, for as long as it lasts.
        Notice::LoginExpired(_) => {}
        Notice::ActionRequired(_, message) => toast(message, cx),
        Notice::SaveFailed => toast(cx.t(crate::i18n::errors::SAVE_FAILED), cx),
        // Answers to commands and forms: for the view that asked.
        Notice::Autocomplete { .. } | Notice::Form(_) | Notice::InteractionFailed { .. } => {}
    }
}
