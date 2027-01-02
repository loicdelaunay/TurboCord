//! The menu of a message, by a right click or its "…" button.

use super::{copy_id, link};
use crate::{
    dialogs,
    i18n::{Translate, dialogs as d, menus as t, translate},
    overlay::{self, Confirm},
    popups,
    shared::{AppExt, act, copy},
    shell::with_composer_of,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, Snowflake};
use turbocord_model::{ChannelKind, Emoji, MessageFlags, MessageKind, Permissions};
use turbocord_ui::{
    Label, UiExt,
    base::emoji_glyph,
    icons::Glyph,
    overlay::MenuEntry,
    theme::{ColorRole, color, tint},
};

/// What the keyboard can do with a message, as in Discord.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Quick {
    Edit,
    Reply,
    React,
    Delete,
    Pin,
    Forward,
    Thread,
    Copy,
    MarkUnread,
    Menu,
}

/// Does nothing when the account may not, as if the entry of the menu was absent.
pub fn quick(channel: Key, id: Snowflake, what: Quick, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    if what == Quick::Menu {
        return open(channel, id, at, window, cx);
    }
    let Some(k) = known(channel, id, cx) else { return };
    if what == Quick::Copy {
        if !k.text.is_empty() {
            copy(k.text, cx);
        }
        return;
    }
    if k.deleted || k.ephemeral {
        return;
    }
    let can = |permission| k.permissions.contains(permission);
    match what {
        Quick::Edit if k.mine && k.editable => {
            with_composer_of(channel, window, cx, |c, window, cx| c.edit(channel, id, window, cx))
        }
        Quick::Reply if can(Permissions::SEND_MESSAGES) => {
            with_composer_of(channel, window, cx, |c, window, cx| c.reply(channel, id, window, cx));
        }
        Quick::React if can(Permissions::ADD_REACTIONS) => popups::emoji::react(channel, id, at, window, cx),
        Quick::Delete if k.mine || can(Permissions::MANAGE_MESSAGES) => ask_delete(channel, id, window, cx),
        Quick::Pin if k.can_pin() => pin(channel, id, k.pinned, window, cx),
        Quick::Forward if k.written => dialogs::forward::open(channel, id, window, cx),
        Quick::Thread if k.can_start_thread() => dialogs::thread::open(channel, Some(id), window, cx),
        Quick::MarkUnread => act(cx, |core| async move { core.mark_unread(channel, id).await }),
        _ => {}
    }
}

pub fn open(channel: Key, message: Snowflake, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    open_with(channel, message, at, window, cx, |_| Vec::new());
}

/// The same below entries about a part of the message, which are alone when it is only
/// shown in a list.
pub fn open_with(
    channel: Key,
    message: Snowflake,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    first: impl Fn(&App) -> Vec<MenuEntry> + 'static,
) {
    super::apps::prepare(channel, cx);
    let entries = move |_: &mut Window, cx: &mut App| {
        let mut all = first(cx);
        super::add_group(&mut all, entries(channel, message, at, cx));
        all
    };
    let can_react = cx.core().read(|s| {
        let live = s.message(channel, message).is_some_and(|i| i.deleted_at.is_none());
        live && s.permissions(channel).contains(Permissions::ADD_REACTIONS)
    });
    if can_react {
        overlay::menu_with(at, window, cx, move |_, cx| quick_reactions(channel, message, cx), entries);
    } else {
        overlay::menu(at, window, cx, entries);
    }
}

/// The emoji used last, one click away.
fn quick_reactions(channel: Key, message: Snowflake, cx: &App) -> AnyElement {
    const SHOWN: usize = 4;
    const USUAL: [&str; SHOWN] = ["👍", "❤️", "😂", "🎉"];
    let recent = cx.core().read(|s| {
        // Custom ones are kept as numbers.
        let unicode = s.saved.recent_emojis.iter().filter(|e| e.parse::<u64>().is_err());
        unicode.take(SHOWN).map(|e| SharedString::from(e.clone())).collect::<Vec<_>>()
    });
    let mut shown = recent;
    for usual in USUAL {
        if shown.len() < SHOWN && !shown.iter().any(|e| e == usual) {
            shown.push(usual.into());
        }
    }
    let buttons = shown.into_iter().enumerate().map(|(i, emoji)| {
        let reaction = Emoji { name: Some(emoji.to_string()), ..Default::default() };
        div()
            .id(("quick", i))
            .role(Role::Button)
            .aria_label(emoji.clone())
            .p(px(8.0))
            .rounded_full()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.16)))
            .child(emoji_glyph(emoji.clone(), 22.0, cx))
            .on_click(move |_, window, cx| {
                overlay::close(window, cx);
                cx.core().used_emoji(&emoji);
                let reaction = reaction.clone();
                act(cx, |core| async move { core.toggle_reaction(channel, message, reaction).await });
            })
    });
    div().flex().justify_between().px(px(10.0)).pb(px(6.0)).children(buttons.collect::<Vec<_>>()).into_any_element()
}

/// For a message that the server does not have.
pub fn open_unsent(channel: Key, nonce: String, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| {
        let (again, gone) = (nonce.clone(), nonce.clone());
        vec![
            MenuEntry::new(cx.tr(Label::Retry), move |_, cx| {
                let (core, nonce) = (cx.core().clone(), again.clone());
                cx.spawn(async move |_| _ = core.retry(channel, &nonce).await).detach();
            })
            .icon(Glyph::Refresh),
            MenuEntry::new(cx.t(t::DELETE_MESSAGE), move |_, cx| cx.core().cancel(channel, &gone))
                .icon(Glyph::Delete)
                .danger(),
        ]
    });
}

struct Known {
    text: String,
    mine: bool,
    pinned: bool,
    has_thread: bool,
    deleted: bool,
    ephemeral: bool,
    written: bool,
    /// A voice message has nothing to change.
    editable: bool,
    private: bool,
    can_thread: bool,
    permissions: Permissions,
    /// Whether its translation shows, if there can be one.
    translated: Option<bool>,
}

impl Known {
    fn can_pin(&self) -> bool {
        self.private || self.permissions.intersects(Permissions::MANAGE_MESSAGES | Permissions::PIN_MESSAGES)
    }

    fn can_start_thread(&self) -> bool {
        self.can_thread && !self.has_thread && self.permissions.contains(Permissions::CREATE_PUBLIC_THREADS)
    }
}

fn known(channel: Key, id: Snowflake, cx: &App) -> Option<Known> {
    cx.core().read(|s| {
        let item = s.message(channel, id)?;
        let instance = s.instance(channel.instance)?;
        let m = &item.message;
        let kind = s.channel(channel).map(|c| c.kind)?;
        Some(Known {
            text: m.content.clone(),
            mine: m.author.id == instance.me.id && m.webhook_id.is_none(),
            pinned: m.pinned,
            has_thread: m.thread.is_some() || m.flags.contains(MessageFlags::HAS_THREAD),
            deleted: item.deleted_at.is_some(),
            ephemeral: m.flags.contains(MessageFlags::EPHEMERAL),
            written: matches!(m.kind, MessageKind::Default | MessageKind::Reply),
            editable: matches!(m.kind, MessageKind::Default | MessageKind::Reply)
                && !m.flags.contains(MessageFlags::IS_VOICE_MESSAGE),
            private: kind.is_dm(),
            can_thread: matches!(kind, ChannelKind::Text | ChannelKind::Announcement),
            permissions: s.permissions(channel),
            translated: crate::translate::offered(channel, m, cx),
        })
    })
}

fn entries(channel: Key, id: Snowflake, at: Point<Pixels>, cx: &App) -> Vec<MenuEntry> {
    let Some(k) = known(channel, id, cx) else { return Vec::new() };
    let copy_text = (!k.text.is_empty()).then(|| {
        let text = k.text.clone();
        MenuEntry::new(cx.t(t::COPY_TEXT), move |_, cx| copy(text.clone(), cx)).icon(Glyph::Copy)
    });
    if k.deleted || k.ephemeral {
        // The server knows nothing about it any more.
        let dismiss = MenuEntry::new(cx.t(t::DISMISS_MESSAGE), move |_, cx| cx.core().dismiss_message(channel, id));
        return copy_text.into_iter().chain([dismiss.icon(Glyph::VisibilityOff)]).collect();
    }
    let can = |permission| k.permissions.contains(permission);
    let mut entries = Vec::new();
    if can(Permissions::ADD_REACTIONS) {
        entries.push(
            MenuEntry::new(cx.t(t::ADD_REACTION), move |window, cx| {
                popups::emoji::react(channel, id, at, window, cx);
            })
            .icon(Glyph::AddReaction),
        );
        entries.extend(popups::super_reaction::entry(channel, id, at, cx));
    }
    let mut group = Vec::new();
    if k.mine && k.editable {
        group.push(
            MenuEntry::new(cx.t(t::EDIT), move |window, cx| {
                with_composer_of(channel, window, cx, |c, window, cx| c.edit(channel, id, window, cx));
            })
            .icon(Glyph::Edit),
        );
    }
    if can(Permissions::SEND_MESSAGES) {
        group.push(
            MenuEntry::new(cx.t(t::REPLY), move |window, cx| {
                with_composer_of(channel, window, cx, |c, window, cx| c.reply(channel, id, window, cx));
            })
            .icon(Glyph::Reply),
        );
    }
    if k.written {
        group.push(
            MenuEntry::new(cx.t(t::FORWARD), move |window, cx| dialogs::forward::open(channel, id, window, cx))
                .icon(Glyph::Forward),
        );
    }
    if k.can_start_thread() {
        group.push(
            MenuEntry::new(cx.t(t::CREATE_THREAD), move |window, cx| {
                dialogs::thread::open(channel, Some(id), window, cx);
            })
            .icon(Glyph::Thread),
        );
    }
    super::add_group(&mut entries, group);

    let mut group: Vec<_> = copy_text.into_iter().collect();
    if let Some(shown) = k.translated {
        let label = if shown { translate::HIDE } else { translate::TRANSLATE };
        group.push(
            MenuEntry::new(cx.t(label), move |_, cx| crate::translate::toggle(channel, id, cx)).icon(Glyph::Translate),
        );
    }
    if k.can_pin() {
        let label = if k.pinned { t::UNPIN } else { t::PIN };
        group.push(
            MenuEntry::new(cx.t(label), move |window, cx| pin(channel, id, k.pinned, window, cx)).icon(Glyph::Pin),
        );
    }
    group.push(
        MenuEntry::new(cx.t(t::MARK_UNREAD), move |_, cx| {
            act(cx, |core| async move { core.mark_unread(channel, id).await });
        })
        .icon(Glyph::MarkUnread),
    );
    if let Some(link) = link(channel, Some(id), cx) {
        group.push(MenuEntry::new(cx.t(t::COPY_LINK), move |_, cx| copy(link.clone(), cx)).icon(Glyph::Link));
    }
    super::add_group(&mut entries, group);
    entries.extend(super::apps::entry(channel, super::apps::MESSAGE, id, cx));

    if k.mine || can(Permissions::MANAGE_MESSAGES) {
        let delete = MenuEntry::new(cx.t(t::DELETE_MESSAGE), move |window, cx| {
            if window.modifiers().shift { delete(channel, id, cx) } else { ask_delete(channel, id, window, cx) }
        });
        entries.push(delete.icon(Glyph::Delete).danger().separated());
    }
    if dialogs::purge::applies(channel, cx) {
        entries.push(
            MenuEntry::new(cx.t(crate::i18n::moderation::DELETE_MESSAGES), move |window, cx| {
                dialogs::purge::open(channel, Some(id), window, cx);
            })
            .icon(Glyph::Delete)
            .danger(),
        );
    }
    entries.extend(copy_id(t::COPY_MESSAGE_ID, id, cx));
    entries.extend(crate::dev::raw::entry(crate::dev::raw::Object::Message { channel, id }, cx));
    entries
}

fn pin(channel: Key, message: Snowflake, pinned: bool, window: &mut Window, cx: &mut App) {
    if pinned {
        return act(cx, |core| async move { core.unpin(channel, message).await });
    }
    let question = Confirm { title: cx.t(d::PIN_TITLE), text: cx.t(d::PIN_TEXT), action: cx.t(t::PIN), danger: false };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.pin(channel, message).await });
    });
}

fn delete(channel: Key, message: Snowflake, cx: &mut App) {
    act(cx, |core| async move { core.delete_message(channel, message).await });
}

pub fn ask_delete(channel: Key, message: Snowflake, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: cx.t(d::DELETE_MESSAGE_TITLE),
        text: cx.t(d::DELETE_MESSAGE_TEXT),
        action: cx.t(d::DELETE),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| delete(channel, message, cx));
}
