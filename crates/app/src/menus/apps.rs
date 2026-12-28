//! What applications can do with a message or a person.

use crate::{
    i18n::{Translate, bots as t},
    interactions,
    shared::AppExt,
};
use gpui_kit::App;
use turbocord_core::{Key, Snowflake};
use turbocord_model::Permissions;
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

/// Kinds of commands.
pub const USER: u8 = 2;
pub const MESSAGE: u8 = 3;

/// Asks for the commands when they are not known, so that the menu has them soon.
pub fn prepare(channel: Key, cx: &mut App) {
    let wanted = cx.core().read(|s| s.permissions(channel).contains(Permissions::USE_APPLICATION_COMMANDS));
    if !wanted || cx.core().known_commands(channel).is_some() {
        return;
    }
    let core = cx.core().clone();
    cx.spawn(async move |cx| {
        if core.commands(channel).await.is_ok() {
            cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();
}

/// "Apps", with the commands of `kind`. Absent when there is none.
pub fn entry(channel: Key, kind: u8, target: Snowflake, cx: &App) -> Option<MenuEntry> {
    let index = cx.core().known_commands(channel)?;
    let commands = index.application_commands.iter().filter(|c| c.kind == kind);
    let entries: Vec<_> = commands
        .map(|command| {
            let name = crate::chat::localized(&command.name, &command.name_localized).to_owned();
            let application = crate::chat::application(&index, command.application_id);
            let command = command.clone();
            MenuEntry::new(name, move |_, cx| {
                interactions::command(channel, command.clone(), Vec::new(), Vec::new(), Some(target), cx);
            })
            .detail(application)
        })
        .collect();
    (!entries.is_empty()).then(|| MenuEntry::submenu(cx.t(t::APPS), entries).icon(Glyph::Extension).separated())
}
