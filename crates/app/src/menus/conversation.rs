use super::{copy_id, notifications, open_beside, open_in_tab};
use crate::{
    dialogs::group,
    i18n::{Translate, calls, menus as t, social, video},
    overlay, popups,
    shared::{AppExt, act},
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::{Key, Location};
use turbocord_model::ChannelKind;
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

/// Takes a conversation out of the list. Groups are left, see [`group::leave`].
pub fn close(channel: Key, cx: &mut App) {
    act(cx, |core| async move {
        let shown = core.shown_of(channel);
        core.delete_channel(channel).await?;
        core.leave(&shown);
        Ok(())
    });
}

pub fn open(channel: Key, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| entries(channel, at, cx));
}

fn entries(channel: Key, at: Point<Pixels>, cx: &App) -> Vec<MenuEntry> {
    let known = cx.core().read(|s| {
        let instance = s.instance(channel.instance)?;
        let info = instance.private_channels.get(&channel.id)?;
        let person = info.recipient_ids.first().copied().filter(|_| info.kind == ChannelKind::Dm);
        Some((person, instance.is_unread(channel.id), instance.is_own_muted(channel.id)))
    });
    let Some((person, unread, muted)) = known else { return Vec::new() };
    let mut entries = vec![
        MenuEntry::new(cx.t(t::MARK_READ), move |_, cx| cx.core().mark_read(channel))
            .icon(Glyph::MarkRead)
            .disabled(!unread),
        open_in_tab(Location::Channel(channel), cx),
        open_beside(Location::Channel(channel), cx),
    ];
    let call = cx.core().read(|s| {
        let ours = s.call.as_ref().is_some_and(|call| call.channel == channel);
        s.call_refused(channel).is_none().then(|| (ours, s.private_call(channel).is_some()))
    });
    if let Some((ours, going_on)) = call {
        entries.push(match (ours, going_on) {
            (true, _) => MenuEntry::new(cx.t(calls::LEAVE), |_, cx| cx.core().leave_call()).icon(Glyph::CallEnd),
            (_, true) => {
                MenuEntry::new(cx.t(calls::JOIN_VOICE), move |_, cx| crate::calls::join(channel, cx)).icon(Glyph::Call)
            }
            _ => MenuEntry::new(cx.t(calls::START), move |_, cx| crate::calls::start(channel, cx)).icon(Glyph::Call),
        });
        if !ours && !going_on {
            entries.push(
                MenuEntry::new(cx.t(video::VIDEO_CALL), move |_, cx| {
                    crate::calls::video::start_with_camera(channel, cx)
                })
                .icon(Glyph::Camcorder),
            );
        }
    }
    if let Some(user) = person {
        entries.push(
            MenuEntry::new(cx.t(t::PROFILE), move |window, cx| popups::profile::open(channel, user, at, window, cx))
                .icon(Glyph::Person)
                .separated(),
        );
    }
    if person.is_some() {
        entries.push(MenuEntry::new(cx.t(t::CLOSE_CONVERSATION), move |_, cx| close(channel, cx)).icon(Glyph::Close));
        entries.push(
            MenuEntry::new(cx.t(social::ADD_PEOPLE_DM), move |window, cx| group::add(channel, window, cx))
                .icon(Glyph::GroupAdd),
        );
        entries.push(notifications::mute(channel, muted, cx).separated());
    } else {
        entries.push(
            MenuEntry::new(cx.t(social::EDIT_GROUP), move |window, cx| group::edit(channel, window, cx))
                .icon(Glyph::Edit)
                .separated(),
        );
        entries.push(
            MenuEntry::new(cx.t(social::ADD_PEOPLE), move |window, cx| group::add(channel, window, cx))
                .icon(Glyph::GroupAdd),
        );
        entries.push(notifications::mute(channel, muted, cx).separated());
        entries.push(
            MenuEntry::new(cx.t(t::LEAVE_GROUP), move |window, cx| group::leave(channel, window, cx))
                .icon(Glyph::Logout)
                .danger()
                .separated(),
        );
    }
    entries.extend(copy_id(t::COPY_CHANNEL_ID, channel.id, cx));
    entries.extend(crate::dev::raw::entry(crate::dev::raw::Object::Channel(channel), cx));
    entries
}
