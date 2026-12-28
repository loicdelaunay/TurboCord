//! What happens once, as opposed to a state to look at.

use crate::{
    background, dialogs, i18n::Translate, interactions, overlay::toast, shared::with_window, shell::with_composer,
};
use gpui_kit::App;
use turbocord_core::Notice;

pub fn received(notice: Notice, cx: &mut App) {
    match notice {
        Notice::Notify(notification) => background::notify::message(notification, cx),
        // The banner of the instance says it, for as long as it lasts.
        Notice::LoginExpired(_) => {}
        Notice::ActionRequired(_, message) => toast(message, cx),
        Notice::SaveFailed => toast(cx.t(crate::i18n::errors::SAVE_FAILED), cx),
        Notice::Autocomplete { nonce, choices, .. } => with_window(cx, move |window, cx| {
            with_composer(window, cx, |c, _, cx| c.offered(nonce.as_deref(), choices, cx));
        }),
        Notice::Form(form) => with_window(cx, move |window, cx| dialogs::app_form::open(*form, window, cx)),
        Notice::InteractionDone { instance, nonce } => interactions::answered(instance, nonce.as_deref(), true, cx),
        Notice::InteractionFailed { instance, nonce } => interactions::answered(instance, nonce.as_deref(), false, cx),
    }
}
