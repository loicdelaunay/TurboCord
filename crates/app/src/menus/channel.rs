use super::{copy_id, copy_link, notifications, open_beside, open_in_tab};
use crate::{
    calls,
    dialogs::{self, form::Form},
    i18n::{Translate, calls as c, dialogs as d, live as l, menus as t, notes as nt},
    manage, notes,
    overlay::{self, Confirm},
    shared::{AppExt, act},
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::{Key, Location, Snowflake, client::ChannelEdit};
use turbocord_model::{ChannelKind, ForumTag, Permissions};
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

pub fn open(channel: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| entries(channel, cx));
}

struct Known {
    name: String,
    unread: bool,
    muted: bool,
    kind: ChannelKind,
    thread: bool,
    follows: bool,
    /// For threads.
    mine: bool,
    archived: bool,
    locked: bool,
    category: Option<Key>,
    guild: Option<Key>,
    permissions: Permissions,
}

fn entries(channel: Key, cx: &App) -> Vec<MenuEntry> {
    let known = cx.core().read(|s| {
        let instance = s.instance(channel.instance)?;
        let info = instance.channel(channel.id)?;
        let badge = instance.channel_badge(channel.id);
        Some(Known {
            name: s.channel_name(channel),
            unread: badge.unread || badge.mentions > 0 || instance.is_unread(channel.id),
            muted: instance.is_own_muted(channel.id),
            kind: info.kind,
            thread: info.kind.is_thread(),
            follows: instance.follows(channel.id),
            mine: info.owner_id == Some(instance.me.id),
            archived: info.thread_metadata.as_ref().is_some_and(|m| m.archived),
            locked: info.thread_metadata.as_ref().is_some_and(|m| m.locked),
            category: info.parent_id.map(|id| channel.with(id)),
            guild: s.guild_of(channel),
            permissions: s.permissions(channel),
        })
    });
    let Some(k) = known else { return Vec::new() };
    let manages = k.permissions.contains(Permissions::MANAGE_CHANNELS);
    // The messages of a voice channel are not shown yet: there is nothing to have read.
    let first = if !k.kind.is_voice() {
        MenuEntry::new(cx.t(t::MARK_READ), move |_, cx| cx.core().mark_read(channel))
            .icon(Glyph::MarkRead)
            .disabled(!k.unread)
    } else if calls::is_in(channel, cx) {
        MenuEntry::new(cx.t(c::LEAVE), |_, cx| cx.core().leave_call()).icon(Glyph::CallEnd).danger()
    } else {
        // When it cannot be, that is said.
        MenuEntry::new(cx.t(c::JOIN_VOICE), move |_, cx| calls::join(channel, cx)).icon(Glyph::Voice)
    };
    let mut entries =
        vec![first, open_in_tab(Location::Channel(channel), cx), open_beside(Location::Channel(channel), cx)];
    if k.permissions.contains(Permissions::CREATE_INSTANT_INVITE) && !k.thread {
        let invite = MenuEntry::new(cx.t(t::INVITE), move |window, cx| dialogs::invite::open(channel, window, cx));
        entries.push(invite.icon(Glyph::PersonAdd).separated());
    }
    if cx.core().read(|s| s.may_set_status(channel)) {
        let known = cx.core().read(|s| s.voice_status(channel).is_some());
        let label = if known { l::EDIT_STATUS } else { l::SET_STATUS };
        let set = MenuEntry::new(cx.t(label), move |window, cx| calls::status::edit(channel, window, cx));
        entries.push(set.icon(Glyph::Note));
        if known {
            let clear = MenuEntry::new(cx.t(l::CLEAR_STATUS), move |_, cx| {
                act(cx, |core| async move { core.set_voice_status(channel, None).await });
            });
            entries.push(clear.icon(Glyph::Close));
        }
    }
    super::add_group(&mut entries, calls::stage::entries(channel, cx));
    if notes::is_on(cx) && calls::is_in(channel, cx) {
        let on = notes::going(channel, None, cx).is_some();
        let label = if on { nt::STOP_CHANNEL } else { nt::NOTE_CHANNEL };
        let note = MenuEntry::new(cx.t(label), move |_, cx| notes::toggle(channel, None, cx)).icon(Glyph::Note);
        entries.push(note.separated());
        entries.push(MenuEntry::new(cx.t(nt::TITLE), |window, cx| notes::open(None, window, cx)).icon(Glyph::Inbox));
    }
    entries.extend(copy_link(channel, cx));
    entries.push(notifications::mute(channel, k.muted, cx).separated());
    let mut levels = notifications::levels(channel, cx);
    levels.push(notifications::options(channel, cx).separated());
    entries.push(MenuEntry::submenu(cx.t(t::NOTIFICATIONS), levels).icon(Glyph::Tune));
    if k.thread {
        super::add_group(&mut entries, thread(channel, &k, cx));
        entries.extend(copy_id(t::COPY_CHANNEL_ID, channel.id, cx));
        return entries;
    }
    let mut group = Vec::new();
    if manage::channel::applies(channel, cx) {
        group.push(
            MenuEntry::new(cx.t(t::EDIT_CHANNEL), move |window, cx| manage::channel::open(channel, None, window, cx))
                .icon(Glyph::Settings),
        );
    }
    if let Some(guild) = k.guild.filter(|_| manages) {
        let name = k.name.clone();
        group.push(
            MenuEntry::new(cx.t(t::DUPLICATE_CHANNEL), move |window, cx| duplicate(channel, guild, &name, window, cx))
                .icon(Glyph::Copy),
        );
        let (label, kind) = if k.kind.is_voice() {
            (c::CREATE_VOICE_CHANNEL, ChannelKind::Voice)
        } else {
            (t::CREATE_TEXT_CHANNEL, ChannelKind::Text)
        };
        group.push(
            MenuEntry::new(cx.t(label), move |window, cx| {
                dialogs::create_channel::open_kind(guild, k.category, kind, window, cx);
            })
            .icon(Glyph::Add),
        );
    }
    if dialogs::purge::applies(channel, cx) && cx.core().read(|s| s.messages(channel).is_some()) {
        group.push(
            MenuEntry::new(cx.t(crate::i18n::moderation::DELETE_MESSAGES), move |window, cx| {
                dialogs::purge::open(channel, None, window, cx);
            })
            .icon(Glyph::Check),
        );
    }
    super::add_group(&mut entries, group);
    if manages {
        let name = k.name;
        entries.push(
            MenuEntry::new(cx.t(t::DELETE_CHANNEL), move |window, cx| delete(channel, &name, window, cx))
                .icon(Glyph::Delete)
                .danger()
                .separated(),
        );
    }
    entries.extend(copy_id(t::COPY_CHANNEL_ID, channel.id, cx));
    entries.extend(crate::dev::raw::entry(crate::dev::raw::Object::Channel(channel), cx));
    entries
}

fn thread(channel: Key, k: &Known, cx: &App) -> Vec<MenuEntry> {
    let (label, glyph) = if k.follows { (t::LEAVE_THREAD, Glyph::Logout) } else { (t::JOIN_THREAD, Glyph::Add) };
    let follows = k.follows;
    let mut group = vec![
        MenuEntry::new(cx.t(label), move |_, cx| {
            act(cx, |core| async move {
                if follows { core.leave_thread(channel).await } else { core.join_thread(channel).await }
            });
        })
        .icon(glyph),
    ];
    let set = |label, glyph, edit: ChannelEdit| {
        MenuEntry::new(cx.t(label), move |_, cx| {
            let edit = edit.clone();
            act(cx, |core| async move { core.edit_channel(channel, edit).await });
        })
        .icon(glyph)
    };
    let moderates = k.permissions.contains(Permissions::MANAGE_THREADS);
    if moderates || k.mine && !k.locked {
        let (label, glyph) = if k.archived { (t::REOPEN_THREAD, Glyph::Undo) } else { (t::CLOSE_THREAD, Glyph::Close) };
        group.push(set(label, glyph, ChannelEdit { archived: Some(!k.archived), ..Default::default() }));
        let name = k.name.clone();
        group.push(
            MenuEntry::new(cx.t(t::EDIT_THREAD), move |window, cx| dialogs::thread::rename(channel, &name, window, cx))
                .icon(Glyph::Edit),
        );
    }
    if moderates {
        let label = if k.locked { t::UNLOCK_THREAD } else { t::LOCK_THREAD };
        group.push(set(label, Glyph::Lock, ChannelEdit { locked: Some(!k.locked), ..Default::default() }));
        let name = k.name.clone();
        group.push(
            MenuEntry::new(cx.t(t::DELETE_THREAD), move |window, cx| delete(channel, &name, window, cx))
                .icon(Glyph::Delete)
                .danger(),
        );
    }
    group
}

/// A new channel with the settings of this one, and no messages.
fn duplicate(channel: Key, guild: Key, name: &str, window: &mut Window, cx: &mut App) {
    let form = Form::new(cx.t(t::DUPLICATE_CHANNEL), cx.t(d::CREATE)).field(cx.t(d::CHANNEL_NAME), name);
    form.open(window, cx, move |values, core| async move {
        let model = core.read(|s| s.channel(channel).cloned()).ok_or(turbocord_core::Error::NotFound)?;
        // Tags get an identifier of their own.
        let tags = model.available_tags.into_iter().map(|tag| ForumTag { id: Snowflake(0), ..tag });
        let edit = ChannelEdit {
            name: values
                .into_iter()
                .next()
                .map(|n| if model.kind.is_voice() { n } else { n.to_lowercase().replace(' ', "-") }),
            kind: Some(model.kind),
            topic: model.topic.map(Some),
            nsfw: Some(model.nsfw),
            parent_id: Some(model.parent_id),
            rate_limit_per_user: Some(model.rate_limit_per_user),
            permission_overwrites: Some(model.permission_overwrites),
            bitrate: model.bitrate,
            user_limit: model.user_limit,
            available_tags: model.kind.is_forum().then(|| tags.collect()),
            default_auto_archive_duration: model.default_auto_archive_duration,
            ..Default::default()
        };
        let made = core.create_channel(guild, edit).await?;
        core.go_to_channel(guild.with(made.id)).await
    });
}

/// Asks first: nothing brings a channel back. Also for categories.
pub fn delete(channel: Key, name: &str, window: &mut Window, cx: &mut App) {
    let kind = cx.core().read(|s| s.channel(channel).map(|c| c.kind)).unwrap_or_default();
    let (text, action) = match kind {
        ChannelKind::Category => (d::DELETE_CATEGORY_TEXT, t::DELETE_CATEGORY),
        kind if kind.is_thread() => (d::DELETE_CHANNEL_TEXT, t::DELETE_THREAD),
        _ => (d::DELETE_CHANNEL_TEXT, t::DELETE_CHANNEL),
    };
    let question = Confirm {
        title: d::delete_title(cx.lang(), name).into(),
        text: cx.t(text),
        action: cx.t(action),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.delete_channel(channel).await });
    });
}
