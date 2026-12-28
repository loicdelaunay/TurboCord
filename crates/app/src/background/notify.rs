//! Notifications: one per conversation, replaced by the next, which can be
//! opened, answered or marked as read.

use super::{Background, system};
use crate::{
    chat::failure as chat_failure,
    i18n::{Lang, Text, Translate, background as t, chat},
    shared::AppExt,
    shell::{self, window},
};
use gpui_kit::{App, AsyncApp, SharedString, Window};
use std::collections::VecDeque;
use turbocord_core::{
    Key, Location, Outgoing, Snowflake,
    state::{Notification, SendFailure},
};

/// Conversations whose notification can still be used.
const MAX_SHOWN: usize = 64;

/// How the user answers a notification.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Answer {
    Open,
    /// Asks for the message field: the desktop has none of its own.
    Reply,
    /// Typed in the notification itself.
    #[cfg_attr(not(target_os = "linux"), expect(dead_code, reason = "GPUI has no such field there"))]
    Send(String),
    MarkRead,
}

impl Answer {
    pub const BUTTONS: [(&str, Text); 2] = [("reply", t::REPLY), ("read", t::MARK_READ)];

    pub fn of(action: Option<&str>) -> Self {
        match action {
            Some("reply") => Self::Reply,
            Some("read") => Self::MarkRead,
            _ => Self::Open,
        }
    }
}

/// Ready for the desktop.
pub(crate) struct Bubble {
    pub tag: String,
    pub title: String,
    pub body: String,
    pub sound: bool,
    /// A message, which can be answered.
    pub message: bool,
    pub lang: Lang,
}

/// What the notifications on screen are about, by tag.
#[derive(Default)]
pub(crate) struct Shown(VecDeque<(String, Option<Key>, Option<Snowflake>)>);

/// Something said by the application itself.
pub fn plain(tag: String, title: String, body: String, cx: &App) {
    if cx.core().read(|s| s.settings.notifications.enabled) {
        let bubble = Bubble { tag, title, body, sound: false, message: false, lang: cx.lang() };
        cx.global::<Background>().system.notify(bubble, cx);
    }
}

fn text(n: &Notification, lang: Lang) -> String {
    if !n.text.is_empty() {
        return n.text.clone();
    }
    let only = if n.stickers > 0 {
        chat::STICKER_ONLY
    } else if n.attachments > 0 {
        chat::ATTACHMENT_ONLY
    } else {
        return String::new();
    };
    only.get(lang).to_owned()
}

/// What using this notification will be about.
fn remember(tag: String, channel: Option<Key>, message: Option<Snowflake>, cx: &mut App) {
    let shown = &mut cx.global_mut::<Background>().notify.0;
    shown.retain(|(t, ..)| *t != tag);
    if shown.len() == MAX_SHOWN {
        shown.pop_front();
    }
    shown.push_back((tag, channel, message));
}

/// The core already decided that the user wants it.
pub fn message(n: Notification, cx: &mut App) {
    let place = [n.channel_name.as_ref().map(|c| format!("#{c}")), n.guild_name.clone()];
    let place: Vec<_> = place.into_iter().flatten().collect();
    let title = if place.is_empty() { n.author.clone() } else { format!("{} ({})", n.author, place.join(", ")) };
    let tag = n.channel.map_or_else(|| format!("user-{}", n.user), |c| format!("{}-{}", c.instance.0, c.id));
    let bubble = Bubble {
        tag: tag.clone(),
        title,
        body: text(&n, cx.lang()),
        sound: n.sound,
        message: n.message.is_some(),
        lang: cx.lang(),
    };
    remember(tag, n.channel, n.message, cx);
    cx.global::<Background>().system.notify(bubble, cx);
    if n.message.is_some() {
        // Taskbars blink, or bounce: whatever they do for this.
        crate::shared::with_window(cx, |window, _| {
            if !window.is_window_active() {
                window.request_attention();
            }
        });
    }
}

pub(super) fn answered(tag: &str, answer: Answer, cx: &mut App) {
    let shown = &cx.global::<Background>().notify.0;
    let about = shown.iter().find(|(t, ..)| t == tag).map(|(_, channel, message)| (*channel, *message));
    let (channel, message) = about.unwrap_or_default();
    match (answer, channel) {
        (Answer::Send(text), Some(channel)) => {
            let text = text.trim().to_owned();
            if text.is_empty() {
                return;
            }
            let core = cx.core().clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                let reply_to = message.map(|m| (m, true));
                match core.send(channel, Outgoing { reply_to, ..Outgoing::text(text) }).await {
                    Ok(_) => core.mark_read(channel),
                    // Kept with the others there and marked as failed: the user is not looking.
                    Err(reason) => cx.update(|cx| not_sent(channel, &reason, cx)),
                }
            })
            .detach();
        }
        (Answer::MarkRead, Some(channel)) => cx.core().mark_read(channel),
        (answer, channel) => {
            let place = match channel {
                Some(channel) => Some(Location::Channel(channel)),
                None => tag.starts_with("user-").then_some(Location::Friends),
            };
            let reply = channel.zip(message).filter(|_| answer == Answer::Reply);
            if cx.shared().window.is_none()
                && let Some(place) = &place
            {
                // Before the window opens, which would show the former place, hence read it.
                cx.core().reveal(place.clone());
            }
            window::show(cx, move |cx| {
                crate::shared::with_window(cx, move |window, cx| arrive(place, reply, window, cx));
            });
        }
    }
    system::dismiss(tag, cx);
}

/// Shows the conversation of a notification, in front of what covers it.
fn arrive(place: Option<Location>, reply: Option<(Key, Snowflake)>, window: &mut Window, cx: &mut App) {
    let Some(place) = place else { return };
    let mut free = false;
    shell::with_shell(window, cx, |shell, window, cx| free = shell.uncover(window, cx));
    if !free {
        // Changes that are not saved: the page asks about them.
        return;
    }
    cx.core().reveal(place);
    if let Some((channel, message)) = reply {
        shell::with_composer_of(channel, window, cx, |c, window, cx| c.reply(channel, message, window, cx));
    }
}

/// An answer typed in a notification did not leave.
fn not_sent(channel: Key, reason: &SendFailure, cx: &mut App) {
    let tag = format!("unsent-{}-{}", channel.instance.0, channel.id);
    remember(tag.clone(), Some(channel), None, cx);
    let (title, body) = (cx.t(t::NOT_SENT), chat_failure(reason, cx.lang()));
    plain(tag, title.into(), body.into(), cx);
}

/// To check that this desktop shows them.
pub fn test(cx: &App) {
    let title: SharedString = "TurboCord".into();
    let sound = cx.core().read(|s| s.settings.notifications.sound);
    let bubble = Bubble {
        tag: "test".into(),
        title: title.into(),
        body: cx.t(t::TRY_TEXT).into(),
        sound,
        message: false,
        lang: cx.lang(),
    };
    cx.global::<Background>().system.notify(bubble, cx);
}
