//! What happens once, as opposed to a state to look at.

use crate::{i18n::Translate, overlay::toast};
use gpui_kit::{App, SystemNotification};
use turbocord_core::{Notice, state::Notification};

pub fn received(notice: Notice, cx: &mut App) {
    match notice {
        Notice::Notify(notification) => notify(notification, cx),
        // The banner of the instance says it, for as long as it lasts.
        Notice::LoginExpired(_) => {}
        Notice::ActionRequired(_, message) => toast(message, cx),
        Notice::SaveFailed => toast(cx.t(crate::i18n::errors::SAVE_FAILED), cx),
        // Answers to commands and forms: for the view that asked.
        Notice::Autocomplete { .. } | Notice::Form(_) | Notice::InteractionFailed { .. } => {}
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
