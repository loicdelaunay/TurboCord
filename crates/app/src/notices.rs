//! What happens once, as opposed to a state to look at.

use crate::{dialogs, i18n::Translate, interactions, overlay::toast, shared::with_window, shell::with_composer};
use gpui_kit::{App, SystemNotification};
use turbocord_core::{Notice, state::Notification};

pub fn received(notice: Notice, cx: &mut App) {
    match notice {
        Notice::Notify(notification) => notify(notification, cx),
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

fn notify(n: Notification, cx: &mut App) {
    let place = [n.channel_name.map(|c| format!("#{c}")), n.guild_name];
    let place: Vec<_> = place.into_iter().flatten().collect();
    let title = if place.is_empty() { n.author } else { format!("{} ({})", n.author, place.join(", ")) };
    // One per channel: a new message replaces the former one.
    let tag = n.channel.map_or_else(|| format!("user-{}", n.user), |c| format!("{}-{}", c.instance.0, c.id));
    cx.show_system_notification(SystemNotification {
        title: title.into(),
        body: n.text.into(),
        tag: tag.into(),
        actions: Vec::new(),
    });
}
