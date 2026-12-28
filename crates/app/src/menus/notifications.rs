//! Muting, and what is worth a notification.

use crate::{
    dialogs,
    i18n::{Text, Translate, menus as t, preferences},
    overlay,
    shared::{AppExt, act},
};
use gpui_kit::{App, Pixels, Point, Window};
use std::time::Duration;
use turbocord_core::{Key, client::ChannelNotificationEdit};
use turbocord_model::NotificationLevel;
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

pub fn open(channel: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| {
        let mut entries = vec![mute(channel, is_muted(channel, cx), cx)];
        for (i, entry) in levels(channel, cx).into_iter().enumerate() {
            entries.push(if i == 0 { entry.separated() } else { entry });
        }
        entries.push(options(channel, cx).separated());
        entries
    });
}

/// Opens the dialog with everything.
pub fn options(channel: Key, cx: &App) -> MenuEntry {
    MenuEntry::new(cx.t(preferences::MORE), move |window, cx| dialogs::notifications::channel(channel, window, cx))
        .icon(Glyph::Tune)
}

fn is_muted(channel: Key, cx: &App) -> bool {
    cx.core().read(|s| s.instance(channel.instance).is_some_and(|i| i.channel_settings(channel.id).muted))
}

const HOUR: u64 = 3600;
const CHOICES: [(Text, Option<u64>); 6] = [
    (t::MUTE_15M, Some(900)),
    (t::MUTE_1H, Some(HOUR)),
    (t::MUTE_3H, Some(3 * HOUR)),
    (t::MUTE_8H, Some(8 * HOUR)),
    (t::MUTE_24H, Some(24 * HOUR)),
    (t::MUTE_ALWAYS, None),
];

/// "Mute" with its durations, or "Unmute". `target` is a channel, a category,
/// a conversation or a guild.
pub fn mute(target: Key, muted: bool, cx: &App) -> MenuEntry {
    if muted {
        let unmute =
            MenuEntry::new(cx.t(t::UNMUTE), move |_, cx| act(cx, |core| async move { core.unmute(target).await }));
        return unmute.icon(Glyph::Bell);
    }
    MenuEntry::submenu(cx.t(t::MUTE), choices(target, cx)).icon(Glyph::BellOff)
}

/// Asks for how long to mute, in a menu of its own.
pub fn durations(target: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| choices(target, cx));
}

fn choices(target: Key, cx: &App) -> Vec<MenuEntry> {
    let choices = CHOICES.into_iter().map(|(label, seconds)| {
        let duration = seconds.map(Duration::from_secs);
        MenuEntry::new(cx.t(label), move |_, cx| act(cx, |core| async move { core.mute(target, duration).await }))
    });
    choices.collect()
}

/// What to be told of in a channel. What was chosen for it is ticked.
pub fn levels(channel: Key, cx: &App) -> Vec<MenuEntry> {
    let current = cx.core().read(|s| Some(s.instance(channel.instance)?.own_level(channel.id)));
    [
        (t::NOTIFY_DEFAULT, NotificationLevel::Inherit),
        (t::NOTIFY_ALL, NotificationLevel::All),
        (t::NOTIFY_MENTIONS, NotificationLevel::Mentions),
        (t::NOTIFY_NOTHING, NotificationLevel::Nothing),
    ]
    .into_iter()
    .map(|(label, level)| {
        MenuEntry::new(cx.t(label), move |_, cx| {
            let edit = ChannelNotificationEdit { message_notifications: Some(level), ..Default::default() };
            act(cx, |core| async move { core.edit_channel_notifications(channel, edit).await });
        })
        .checked(current == Some(level))
    })
    .collect()
}
