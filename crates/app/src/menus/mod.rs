//! Context menus, with the entries and the order of Discord. One file each: a
//! function `open` that takes what the menu is about and where it appears.

pub mod apps;
pub mod category;
pub mod channel;
pub mod conversation;
pub mod guild;
pub mod message;
pub mod notifications;
pub mod status;
pub mod tab;
pub mod user;

use crate::{
    i18n::{Text, Translate, menus as t},
    shared::{AppExt, copy},
};
use gpui_kit::App;
use turbocord_core::{Key, Location, Snowflake};
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

/// Shown in developer mode only, as in Discord.
fn copy_id(label: Text, id: Snowflake, cx: &App) -> Option<MenuEntry> {
    cx.core()
        .read(|s| s.settings.developer_mode)
        .then(|| MenuEntry::new(cx.t(label), move |_, cx| copy(id.to_string(), cx)).icon(Glyph::Code).separated())
}

fn open_in_tab(location: Location, cx: &App) -> MenuEntry {
    MenuEntry::new(cx.t(t::OPEN_IN_TAB), move |_, cx| {
        crate::shell::open_in_new_tab(location.clone(), false, cx);
    })
    .icon(Glyph::Tab)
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
