//! What happens once, as opposed to a state to look at.

use crate::{
    background, calls, dialogs, i18n::Translate, interactions, overlay::toast, shared::with_window,
    shell::with_composers,
};
use gpui_kit::App;
use turbocord_core::Notice;

pub fn received(notice: Notice, cx: &mut App) {
    match notice {
        Notice::Notify(notification) => background::notify::message(notification, cx),
        // The banner of the instance says it, for as long as it lasts.
        Notice::LoginExpired(_) => {}
        Notice::CallEnded { channel, why } => calls::ended(channel, &why, cx),
        Notice::NobodyCalled { .. } => toast(cx.t(crate::i18n::calls::NOBODY_CALLED), cx),
        Notice::VideoEnded { why, .. } => toast(calls::video::end(&why, cx.lang()), cx),
        Notice::ActionRequired(_, message) => toast(message, cx),
        Notice::SaveFailed => toast(cx.t(crate::i18n::errors::SAVE_FAILED), cx),
        Notice::Autocomplete { nonce, choices, .. } => {
            with_composers(cx, |c, cx| c.offered(nonce.as_deref(), choices.clone(), cx));
        }
        Notice::Form(form) => with_window(cx, move |window, cx| dialogs::app_form::open(*form, window, cx)),
        Notice::InteractionDone { instance, nonce } => interactions::answered(instance, nonce.as_deref(), true, cx),
        Notice::InteractionFailed { instance, nonce } => interactions::answered(instance, nonce.as_deref(), false, cx),
    }
}
