use super::{channel, copy_id, notifications};
use crate::{
    dialogs,
    i18n::{Translate, menus as t},
    manage, overlay,
    shared::AppExt,
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::Key;
use turbocord_model::{ChannelKind, Permissions};
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

pub fn open(category: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| entries(category, cx));
}

fn entries(category: Key, cx: &App) -> Vec<MenuEntry> {
    let known = cx.core().read(|s| {
        let guild = s.guild_of(category)?;
        let channels = &s.guild(guild)?.channels;
        let instance = s.instance(category.instance)?;
        let inside: Vec<_> =
            channels.values().filter(|c| c.parent_id == Some(category.id)).map(|c| category.with(c.id)).collect();
        let all: Vec<_> =
            channels.values().filter(|c| c.kind == ChannelKind::Category).map(|c| category.with(c.id)).collect();
        let unread: Vec<_> = inside.into_iter().filter(|c| instance.is_unread(c.id)).collect();
        let muted = instance.is_own_muted(category.id);
        let manages = s.permissions(category).contains(Permissions::MANAGE_CHANNELS);
        Some((guild, s.channel_name(category), all, unread, muted, manages, s.saved.collapsed.contains(&category)))
    });
    let Some((guild, name, all, unread, muted, manages, collapsed)) = known else { return Vec::new() };
    let mut entries = vec![
        MenuEntry::new(cx.t(t::MARK_READ), {
            let unread = unread.clone();
            move |_, cx| unread.iter().for_each(|c| cx.core().mark_read(*c))
        })
        .icon(Glyph::MarkRead)
        .disabled(unread.is_empty()),
        MenuEntry::new(cx.t(if collapsed { t::EXPAND } else { t::COLLAPSE }), move |_, cx| {
            cx.core().set_collapsed(category, !collapsed);
        })
        .icon(if collapsed { Glyph::ChevronDown } else { Glyph::ChevronRight })
        .separated(),
        MenuEntry::new(cx.t(t::COLLAPSE_ALL), move |_, cx| {
            all.iter().for_each(|c| cx.core().set_collapsed(*c, true));
        }),
        notifications::mute(category, muted, cx).separated(),
        MenuEntry::submenu(cx.t(t::NOTIFICATIONS), notifications::levels(category, cx)).icon(Glyph::Tune),
    ];
    if manage::channel::applies(category, cx) {
        entries.push(
            MenuEntry::new(cx.t(t::EDIT_CATEGORY), move |window, cx| {
                manage::channel::open(category, None, window, cx);
            })
            .icon(Glyph::Settings)
            .separated(),
        );
    }
    if manages {
        entries.push(
            MenuEntry::new(cx.t(t::CREATE_CHANNEL), move |window, cx| {
                dialogs::create_channel::open_in(guild, Some(category), window, cx);
            })
            .icon(Glyph::Add),
        );
        entries.push(
            MenuEntry::new(cx.t(t::DELETE_CATEGORY), move |window, cx| channel::delete(category, &name, window, cx))
                .icon(Glyph::Delete)
                .danger(),
        );
    }
    entries.extend(copy_id(t::COPY_CATEGORY_ID, category.id, cx));
    entries.extend(crate::dev::raw::entry(crate::dev::raw::Object::Channel(category), cx));
    entries
}
