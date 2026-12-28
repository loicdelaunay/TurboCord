use super::copy_id;
use crate::{
    i18n::{Translate, dialogs as d, menus as t},
    overlay::{self, Confirm},
    popups,
    shared::{AppExt, act},
    shell::with_shell,
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::{Key, Location, Snowflake};
use turbocord_model::{ChannelKind, RelationshipKind};
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

/// `place` is the channel, or the guild, where the person was clicked.
pub fn open(place: Key, user: Snowflake, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| entries(place, user, at, cx));
}

/// Opens the private conversation with someone.
pub fn message(user: Key, cx: &mut App) {
    act(cx, |core| async move {
        let channel = core.open_private_channel(user.instance, vec![user.id]).await?;
        core.go(Location::Channel(channel));
        Ok(())
    });
}

fn entries(place: Key, user: Snowflake, at: Point<Pixels>, cx: &App) -> Vec<MenuEntry> {
    let person = place.with(user);
    let known = cx.core().read(|s| {
        let instance = s.instance(place.instance)?;
        let known = s.user(person)?;
        let name = s.display_name(place, known).to_owned();
        let private = instance.channel(place.id).is_some_and(|c| c.kind == ChannelKind::Dm);
        Some((name, instance.relationship(user), instance.me.id == user, known.bot, private))
    });
    let mut entries = vec![
        MenuEntry::new(cx.t(t::PROFILE), move |window, cx| popups::profile::open(place, user, at, window, cx))
            .icon(Glyph::Person),
    ];
    let Some((name, relationship, me, bot, private)) = known else { return entries };
    let mentioned = name.clone();
    entries.push(
        MenuEntry::new(cx.t(t::MENTION), move |window, cx| {
            let (label, wire) = (format!("@{mentioned}"), format!("<@{user}>"));
            with_shell(window, cx, |shell, window, cx| {
                shell.composer().update(cx, |c, cx| c.insert_name(label, wire, window, cx));
            });
        })
        .icon(Glyph::Text),
    );
    if !me && !private {
        entries.push(MenuEntry::new(cx.t(t::MESSAGE), move |_, cx| message(person, cx)).icon(Glyph::Direct));
    }
    if !me && !bot {
        let ask = move |_: &mut Window, cx: &mut App| act(cx, |core| async move { core.add_friend(person).await });
        let undo = move |_: &mut Window, cx: &mut App| {
            act(cx, |core| async move { core.remove_relationship(person).await });
        };
        let friend = match relationship {
            RelationshipKind::Friend => {
                let name = name.clone();
                Some(
                    MenuEntry::new(cx.t(t::REMOVE_FRIEND), move |window, cx| remove(person, &name, window, cx))
                        .icon(Glyph::Close),
                )
            }
            RelationshipKind::Incoming => Some(MenuEntry::new(cx.t(t::ACCEPT_FRIEND), ask).icon(Glyph::PersonAdd)),
            RelationshipKind::Outgoing => Some(MenuEntry::new(cx.t(t::CANCEL_REQUEST), undo).icon(Glyph::Close)),
            RelationshipKind::Blocked => None,
            _ => Some(MenuEntry::new(cx.t(t::ADD_FRIEND), ask).icon(Glyph::PersonAdd)),
        };
        entries.extend(friend.map(MenuEntry::separated));
        entries.push(if relationship == RelationshipKind::Blocked {
            MenuEntry::new(cx.t(t::UNBLOCK), undo).icon(Glyph::Undo)
        } else {
            MenuEntry::new(cx.t(t::BLOCK), move |window, cx| block(person, &name, window, cx))
                .icon(Glyph::Cancel)
                .danger()
        });
    }
    entries.extend(copy_id(t::COPY_USER_ID, user, cx));
    entries.extend(crate::dev::raw::entry(crate::dev::raw::Object::User { channel: place, id: user }, cx));
    entries
}

fn remove(person: Key, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: d::remove_friend_title(cx.lang(), name).into(),
        text: cx.t(d::REMOVE_FRIEND_TEXT),
        action: cx.t(t::REMOVE_FRIEND),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.remove_relationship(person).await });
    });
}

fn block(person: Key, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: d::block_title(cx.lang(), name).into(),
        text: cx.t(d::BLOCK_TEXT),
        action: cx.t(t::BLOCK),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.block(person).await });
    });
}
