//! Context menus, with the entries and the order of Discord. One file each: a
//! function `open` that takes what the menu is about and where it appears.

pub mod apps;
pub mod category;
pub mod channel;
pub mod conversation;
pub mod guild;
pub mod ignoring;
pub mod message;
pub mod notifications;
pub mod picture;
pub mod role;
pub mod status;
pub mod tab;
pub mod user;

use crate::{
    i18n::{Text, Translate, menus as t},
    shared::{AppExt, copy},
};
use gpui_kit::App;
use turbocord_core::{Key, Location, Side, Snowflake};
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

/// Adds entries that go together, below a line.
fn add_group(entries: &mut Vec<MenuEntry>, group: Vec<MenuEntry>) {
    let mut group = group.into_iter();
    if let Some(first) = group.next() {
        entries.push(first.separated());
        entries.extend(group);
    }
}

/// Shown in developer mode only, as in Discord.
fn copy_id(label: Text, id: Snowflake, cx: &App) -> Option<MenuEntry> {
    cx.core()
        .read(|s| s.settings.developer_mode)
        .then(|| MenuEntry::new(cx.t(label), move |_, cx| copy(id.to_string(), cx)).icon(Glyph::Code).separated())
}

/// For the menu of an event, which is next to its card.
pub fn copy_event_id(event: Snowflake, cx: &App) -> Option<MenuEntry> {
    copy_id(t::COPY_EVENT_ID, event, cx)
}

fn open_in_tab(location: Location, cx: &App) -> MenuEntry {
    MenuEntry::new(cx.t(t::OPEN_IN_TAB), move |_, cx| {
        crate::shell::open_in_new_tab(location.clone(), false, cx);
    })
    .icon(Glyph::Tab)
}

/// In another pane: the one on the right, or a new one while there is room.
fn open_beside(location: Location, cx: &App) -> MenuEntry {
    MenuEntry::new(cx.t(t::OPEN_BESIDE), move |_, cx| {
        let may_split = crate::shell::may_split(Side::Right, cx).is_ok();
        cx.core().tabs(|t| t.open_beside(location.clone(), may_split));
    })
    .icon(Glyph::SplitRight)
    // It would only be one more tab.
    .disabled(cx.core().read(|s| s.tabs().panes().len()) == 1 && crate::shell::may_split(Side::Right, cx).is_err())
}

/// The address of a channel or a message, which official and other clients open.
pub fn link(channel: Key, message: Option<Snowflake>, cx: &App) -> Option<String> {
    cx.core().read(|s| {
        let endpoints = &s.instance(channel.instance)?.config.endpoints;
        let guild = s.guild_of(channel).map_or_else(|| "@me".to_owned(), |g| g.id.to_string());
        let site = endpoints.api.origin().ascii_serialization();
        let message = message.map(|m| format!("/{m}")).unwrap_or_default();
        Some(format!("{site}/channels/{guild}/{}{message}", channel.id))
    })
}

fn copy_link(channel: Key, cx: &App) -> Option<MenuEntry> {
    let link = link(channel, None, cx)?;
    Some(MenuEntry::new(cx.t(t::COPY_LINK), move |_, cx| copy(link.clone(), cx)).icon(Glyph::Link))
}
