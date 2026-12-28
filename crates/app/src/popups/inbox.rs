use super::panel;
use crate::{
    bridge::follow,
    i18n::{Translate, popups as t},
    images, overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Key, Location, state::Badge};
use turbocord_ui::{
    base::IconBtn,
    channels::{ChannelIcon, ChannelRow},
    icons::Glyph,
    media::Source,
    page::EmptyState,
};

/// Everything unread, on every server.
pub fn open(at: Option<Point<Pixels>>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Inbox {
        _follow: follow(cx, |_, batch, cx| {
            if batch.any(|c| matches!(c, Change::Unread(_) | Change::Guilds | Change::PrivateChannels)) {
                cx.notify();
            }
        }),
    });
    panel::open(view, at, window, cx);
}

struct Inbox {
    _follow: Subscription,
}

struct Unread {
    key: Key,
    icon: ChannelIcon,
    /// The picture of a private conversation, which has no icon of its own.
    person: Option<Option<Source>>,
    badge: Badge,
}

/// Mentions first, then the most recent.
fn unread(cx: &App) -> Vec<Unread> {
    const SHOWN: usize = 50;
    cx.core().read(|s| {
        let mut all = Vec::new();
        for instance in &s.instances {
            let guilds = instance.guilds.values().flat_map(|g| g.channels.values().chain(g.threads.values()));
            for channel in guilds.chain(instance.private_channels.values()) {
                let badge = instance.channel_badge(channel.id);
                let quiet = instance.channel_settings(channel.id);
                if badge.mentions > 0 || (badge.unread && !quiet.muted && !quiet.guild_muted) {
                    let icon = crate::shell::channel_icon(channel.kind);
                    let person = channel.kind.is_dm().then(|| images::conversation(instance, channel, 32.0));
                    all.push((channel.last_message_id, Unread { key: instance.key(channel.id), icon, person, badge }));
                }
            }
        }
        all.sort_by_key(|(last, u)| std::cmp::Reverse((u.badge.mentions > 0, *last)));
        all.into_iter().map(|(_, u)| u).take(SHOWN).collect()
    })
}

impl Render for Inbox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let unread = unread(cx);
        let title = if unread.is_empty() { cx.t(t::INBOX) } else { t::unread(cx.lang(), unread.len() as u64).into() };
        let read = (!unread.is_empty()).then(|| {
            let keys: Vec<_> = unread.iter().map(|u| u.key).collect();
            IconBtn::new("read", Glyph::MarkRead, cx.t(t::MARK_ALL_READ))
                .on_click(move |_, _, cx| keys.iter().for_each(|k| cx.core().mark_read(*k)))
                .into_any_element()
        });
        let content = if unread.is_empty() {
            EmptyState::new(Glyph::Inbox, cx.t(t::NOTHING_NEW)).detail(cx.t(t::NOTHING_NEW_DETAIL)).into_any_element()
        } else {
            let rows = unread.into_iter().map(|u| {
                let key = u.key;
                let id = ElementId::Name(format!("{}-{}", key.instance.0, key.id).into());
                let name = panel::place(key, cx);
                let row = match u.person {
                    Some(picture) => ChannelRow::conversation(id, name, picture, None),
                    None => ChannelRow::new(id, name, u.icon),
                };
                row.unread(u.badge.unread).mentions(u.badge.mentions).on_click(move |_, window, cx| {
                    overlay::close(window, cx);
                    crate::shell::go(Location::Channel(key), cx);
                })
            });
            panel::list("inbox").children(rows.collect::<Vec<_>>()).into_any_element()
        };
        panel::frame(title, Glyph::Inbox, read.into_iter().collect(), content, cx)
    }
}
