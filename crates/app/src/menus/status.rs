//! Our own status, from the panel at the bottom of the sidebar.

use crate::{
    dialogs,
    i18n::{Translate, menus as t, shell},
    overlay, settings,
    shared::{AppExt, act, copy},
    shell::user_panel,
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::InstanceId;
use turbocord_model::Status;
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

pub fn open(instance: InstanceId, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| entries(instance, cx));
}

fn entries(instance: InstanceId, cx: &App) -> Vec<MenuEntry> {
    let known = cx.core().read(|s| {
        let i = s.instance(instance)?;
        Some((i.account.status.unwrap_or(Status::Online), i.account.custom_status.clone(), i.me.username.clone()))
    });
    let Some((current, custom, username)) = known else { return Vec::new() };
    let mut entries: Vec<_> = [Status::Online, Status::Idle, Status::Dnd, Status::Invisible]
        .into_iter()
        .map(|status| {
            let custom = custom.clone();
            MenuEntry::new(shell::status(status, cx.lang()), move |_, cx| {
                let custom = custom.clone();
                act(cx, |core| async move { core.set_status(instance, status, custom).await });
            })
            .checked(current == status)
        })
        .collect();
    let has_custom = custom.as_ref().is_some_and(|c| c.text.is_some());
    entries.push(
        MenuEntry::new(cx.t(t::CUSTOM_STATUS), move |window, cx| dialogs::status::open(instance, window, cx))
            .icon(Glyph::Emoji)
            .separated(),
    );
    if has_custom {
        entries.push(
            MenuEntry::new(cx.t(t::CLEAR_STATUS), move |_, cx| {
                act(cx, |core| async move { core.set_status(instance, current, None).await });
            })
            .icon(Glyph::Close),
        );
    }
    // Also where its button has no room, or was turned off.
    if let Some(shown) = cx.core().read(|s| user_panel::shows_game(s, instance)) {
        let change = move |_: &mut Window, cx: &mut App| user_panel::show_game(instance, !shown, cx);
        entries.push(MenuEntry::new(cx.t(shell::GAME), change).checked(shown).separated());
    }
    entries.push(
        MenuEntry::new(cx.t(t::COPY_USERNAME), move |_, cx| copy(username.clone(), cx)).icon(Glyph::Copy).separated(),
    );
    entries.push(
        MenuEntry::new(cx.t(t::ACCOUNTS), |window, cx| settings::open(settings::Page::Accounts, window, cx))
            .icon(Glyph::Person),
    );
    entries
}
