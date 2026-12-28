use super::{copy_id, notifications, open_in_tab};
use crate::{
    dialogs,
    i18n::{Translate, dialogs as d, menus as t},
    overlay::{self, Confirm},
    shared::{AppExt, act},
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::{Key, Location, State};
use turbocord_model::Permissions;
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

pub fn is_muted(state: &State, guild: Key) -> bool {
    let instance = state.instance(guild.instance);
    // Read from any of its channels: they inherit it.
    let channel = state.guild(guild).and_then(|g| g.channels.keys().next());
    instance.zip(channel).is_some_and(|(i, c)| i.channel_settings(*c).guild_muted)
}

pub fn mark_read(guild: Key, cx: &App) {
    cx.core().mark_all_read(guild.instance, Some(guild.id));
}

/// The guild on screen, for the keyboard.
pub fn mark_shown_read(cx: &App) {
    if let Some(guild) = cx.core().read(|s| s.shown_guild()) {
        mark_read(guild, cx);
    }
}

pub fn open(guild: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| entries(guild, cx));
}

fn entries(guild: Key, cx: &App) -> Vec<MenuEntry> {
    struct Known {
        name: String,
        unread: bool,
        muted: bool,
        hides_muted: bool,
        owner: bool,
        entrance: Location,
        permissions: Permissions,
    }
    let known = cx.core().read(|s| {
        let instance = s.instance(guild.instance)?;
        let state = instance.guilds.get(&guild.id)?;
        Some(Known {
            name: state.info.name.clone(),
            unread: state.badge.unread || state.badge.mentions > 0,
            muted: is_muted(s, guild),
            hides_muted: s.saved.hide_muted.contains(&guild),
            owner: state.info.owner_id == Some(instance.me.id),
            entrance: s.entrance(guild),
            permissions: state.base_permissions(instance.me.id),
        })
    });
    let Some(k) = known else { return Vec::new() };
    let can = |permission| k.permissions.contains(permission);
    let mut entries = vec![
        MenuEntry::new(cx.t(t::MARK_READ), move |_, cx| mark_read(guild, cx)).icon(Glyph::MarkRead).disabled(!k.unread),
        open_in_tab(k.entrance.clone(), cx),
    ];
    if let Location::Channel(channel) = k.entrance
        && can(Permissions::CREATE_INSTANT_INVITE)
    {
        let invite = MenuEntry::new(cx.t(t::INVITE), move |window, cx| dialogs::invite::open(channel, window, cx));
        entries.push(invite.icon(Glyph::PersonAdd).separated());
    }
    entries.push(notifications::mute(guild, k.muted, cx).separated());
    entries.push(
        MenuEntry::new(cx.t(t::HIDE_MUTED), move |_, cx| cx.core().set_hide_muted(guild, !k.hides_muted))
            .checked(k.hides_muted),
    );
    if can(Permissions::MANAGE_CHANNELS) {
        entries.push(
            MenuEntry::new(cx.t(t::CREATE_CHANNEL), move |window, cx| {
                dialogs::create_channel::open_in(guild, None, window, cx);
            })
            .icon(Glyph::Add)
            .separated(),
        );
        entries.push(
            MenuEntry::new(cx.t(t::CREATE_CATEGORY), move |window, cx| {
                dialogs::create_channel::open_category(guild, window, cx);
            })
            .icon(Glyph::Folder),
        );
    }
    if !k.owner {
        let name = k.name;
        entries.push(
            MenuEntry::new(cx.t(t::LEAVE_GUILD), move |window, cx| leave(guild, &name, window, cx))
                .icon(Glyph::Logout)
                .danger()
                .separated(),
        );
    }
    entries.extend(copy_id(t::COPY_GUILD_ID, guild.id, cx));
    entries.extend(crate::dev::raw::entry(crate::dev::raw::Object::Guild(guild), cx));
    entries
}

fn leave(guild: Key, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: d::leave_title(cx.lang(), name).into(),
        text: cx.t(d::LEAVE_TEXT),
        action: cx.t(t::LEAVE_GUILD),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move {
            core.leave_guild(guild).await?;
            let there = core.read(|s| s.shown_guild() == Some(guild));
            if there {
                core.go(Location::Friends);
            }
            Ok(())
        });
    });
}
