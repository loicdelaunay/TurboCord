use super::{copy_id, notifications, open_in_tab};
use crate::{
    i18n::{Translate, menus as t},
    overlay, popups,
    shared::{AppExt, act},
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::{Key, Location};
use turbocord_model::ChannelKind;
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

/// Takes a conversation out of the list, or leaves a group.
pub fn close(channel: Key, cx: &mut App) {
    act(cx, |core| async move {
        core.delete_channel(channel).await?;
        if core.read(|s| s.tabs().active().location == Location::Channel(channel)) {
            core.go(Location::Friends);
        }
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
        Some((person, instance.is_unread(channel.id), instance.channel_settings(channel.id).muted))
    });
    let Some((person, unread, muted)) = known else { return Vec::new() };
    let mut entries = vec![
        MenuEntry::new(cx.t(t::MARK_READ), move |_, cx| cx.core().mark_read(channel))
            .icon(Glyph::MarkRead)
            .disabled(!unread),
        open_in_tab(Location::Channel(channel), cx),
    ];
    if let Some(user) = person {
        entries.push(
            MenuEntry::new(cx.t(t::PROFILE), move |window, cx| popups::profile::open(channel, user, at, window, cx))
                .icon(Glyph::Person)
                .separated(),
        );
    }
    let label = if person.is_some() { t::CLOSE_CONVERSATION } else { t::LEAVE_GROUP };
    let closing = MenuEntry::new(cx.t(label), move |_, cx| close(channel, cx)).icon(Glyph::Close);
    entries.push(if person.is_some() { closing } else { closing.danger().separated() });
    entries.push(notifications::mute(channel, muted, cx).separated());
    entries.extend(copy_id(t::COPY_CHANNEL_ID, channel.id, cx));
    entries.extend(crate::dev::raw::entry(crate::dev::raw::Object::Channel(channel), cx));
    entries
}
