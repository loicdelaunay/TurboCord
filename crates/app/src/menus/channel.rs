use super::{copy_id, copy_link, notifications, open_in_tab};
use crate::{
    dialogs,
    i18n::{Translate, dialogs as d, menus as t},
    overlay::{self, Confirm},
    shared::{AppExt, act},
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::{Key, Location};
use turbocord_model::Permissions;
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

pub fn open(channel: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| entries(channel, cx));
}

fn entries(channel: Key, cx: &App) -> Vec<MenuEntry> {
    struct Known {
        name: String,
        unread: bool,
        muted: bool,
        thread: bool,
        follows: bool,
        category: Option<Key>,
        guild: Option<Key>,
        permissions: Permissions,
    }
    let known = cx.core().read(|s| {
        let instance = s.instance(channel.instance)?;
        let info = instance.channel(channel.id)?;
        let badge = instance.channel_badge(channel.id);
        Some(Known {
            name: s.channel_name(channel),
            unread: badge.unread || badge.mentions > 0 || instance.is_unread(channel.id),
            muted: instance.is_own_muted(channel.id),
            thread: info.kind.is_thread(),
            follows: instance.follows(channel.id),
            category: info.parent_id.map(|id| channel.with(id)),
            guild: s.guild_of(channel),
            permissions: s.permissions(channel),
        })
    });
    let Some(k) = known else { return Vec::new() };
    let manages = k.permissions.contains(Permissions::MANAGE_CHANNELS);
    let mut entries = vec![
        MenuEntry::new(cx.t(t::MARK_READ), move |_, cx| cx.core().mark_read(channel))
            .icon(Glyph::MarkRead)
            .disabled(!k.unread),
        open_in_tab(Location::Channel(channel), cx),
    ];
    if k.permissions.contains(Permissions::CREATE_INSTANT_INVITE) && !k.thread {
        let invite = MenuEntry::new(cx.t(t::INVITE), move |window, cx| dialogs::invite::open(channel, window, cx));
        entries.push(invite.icon(Glyph::PersonAdd).separated());
    }
    entries.extend(copy_link(channel, cx));
    entries.push(notifications::mute(channel, k.muted, cx).separated());
    let mut levels = notifications::levels(channel, cx);
    levels.push(notifications::options(channel, cx).separated());
    entries.push(MenuEntry::submenu(cx.t(t::NOTIFICATIONS), levels).icon(Glyph::Tune));
    if k.thread {
        let (label, glyph) = if k.follows { (t::LEAVE_THREAD, Glyph::Logout) } else { (t::JOIN_THREAD, Glyph::Add) };
        let follow = MenuEntry::new(cx.t(label), move |_, cx| {
            act(cx, |core| async move {
                if k.follows { core.leave_thread(channel).await } else { core.join_thread(channel).await }
            });
        });
        entries.push(follow.icon(glyph).separated());
    } else if manages {
        entries.push(
            MenuEntry::new(cx.t(t::EDIT_CHANNEL), move |window, cx| dialogs::edit_channel::open(channel, window, cx))
                .icon(Glyph::Edit)
                .separated(),
        );
        if let Some(guild) = k.guild {
            entries.push(
                MenuEntry::new(cx.t(t::CREATE_TEXT_CHANNEL), move |window, cx| {
                    dialogs::create_channel::open_in(guild, k.category, window, cx);
                })
                .icon(Glyph::Add),
            );
        }
        let name = k.name;
        entries.push(
            MenuEntry::new(cx.t(t::DELETE_CHANNEL), move |window, cx| delete(channel, &name, window, cx))
                .icon(Glyph::Delete)
                .danger(),
        );
    }
    entries.extend(copy_id(t::COPY_CHANNEL_ID, channel.id, cx));
    entries.extend(crate::dev::raw::entry(crate::dev::raw::Object::Channel(channel), cx));
    entries
}

/// Asks first: nothing brings a channel back. Also for categories.
pub fn delete(channel: Key, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: d::delete_title(cx.lang(), name).into(),
        text: cx.t(d::DELETE_CHANNEL_TEXT),
        action: cx.t(t::DELETE_CHANNEL),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.delete_channel(channel).await });
    });
}
