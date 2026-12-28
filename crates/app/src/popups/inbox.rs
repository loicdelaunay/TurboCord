use super::panel;
use crate::{
    bridge::follow,
    chat::{Preview, preview},
    i18n::{Translate, find, popups as t},
    images, overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::collections::HashMap;
use turbocord_core::{Change, InstanceId, Key, Location, Snowflake, state::Badge};
use turbocord_ui::{
    base::IconBtn,
    channels::{ChannelIcon, ChannelRow},
    controls::{Emphasis, button, chip},
    icons::Glyph,
    media::Source,
    page::{EmptyState, message_skeletons, search_result},
};

/// What calls us and what is unread, on every server.
pub fn open(at: Option<Point<Pixels>>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let follow = follow(cx, |_, batch, cx| {
            if batch.any(|c| matches!(c, Change::Unread(_) | Change::Guilds | Change::PrivateChannels)) {
                cx.notify();
            }
        });
        let mut this =
            Inbox { page: Page::Mentions, mentions: Vec::new(), before: HashMap::new(), loading: 0, _follow: follow };
        let servers = cx.core().read(|s| s.instances.iter().filter(|i| i.ready).map(|i| i.id()).collect::<Vec<_>>());
        for server in servers {
            this.load(server, None, cx);
        }
        this
    });
    panel::open(view, at, window, cx);
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Mentions,
    Unreads,
}

struct Inbox {
    page: Page,
    /// Of every server, most recent first.
    mentions: Vec<Preview>,
    /// The oldest one received from each server that may have more.
    before: HashMap<InstanceId, Snowflake>,
    /// Servers that did not answer yet.
    loading: usize,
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

impl Inbox {
    fn load(&mut self, server: InstanceId, before: Option<Snowflake>, cx: &mut Context<Self>) {
        self.loading += 1;
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            // A server without this list has nothing to add; the others still show.
            let found = core.mentions(server, before).await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.loading -= 1;
                const PAGE: usize = 25;
                match found.last().filter(|_| found.len() >= PAGE) {
                    Some(last) => _ = this.before.insert(server, last.id),
                    None => _ = this.before.remove(&server),
                }
                let shown = found.into_iter().filter_map(|m| preview(Key::new(server, m.channel_id), m, cx));
                this.mentions.extend(shown);
                // Every server counts time from the same day.
                this.mentions.sort_by_key(|p| std::cmp::Reverse(p.message.id));
                cx.notify();
            });
        })
        .detach();
    }

    fn mentions(&self, cx: &Context<Self>) -> AnyElement {
        if self.mentions.is_empty() {
            return if self.loading > 0 {
                message_skeletons(4, cx).into_any_element()
            } else {
                EmptyState::new(Glyph::At, cx.t(find::NO_MENTIONS))
                    .detail(cx.t(find::NO_MENTIONS_DETAIL))
                    .into_any_element()
            };
        }
        let rows = self.mentions.iter().map(|found| {
            let (channel, id) = (found.channel, found.message.id);
            search_result(
                ("mention", id.0),
                panel::place(channel, cx),
                found.render(cx),
                move |_, window, cx| {
                    overlay::close(window, cx);
                    crate::shell::jump(channel, id, window, cx);
                },
                cx,
            )
            .flex_none()
        });
        let more = (!self.before.is_empty()).then(|| {
            div().flex().flex_none().justify_center().child(
                button("more", cx.t(find::LOAD_MORE), Emphasis::Tonal, cx).disabled(self.loading > 0).on_click(
                    cx.listener(|this, _, _, cx| {
                        for (server, before) in this.before.clone() {
                            this.load(server, Some(before), cx);
                        }
                        cx.notify();
                    }),
                ),
            )
        });
        panel::list("mentions").children(rows.collect::<Vec<_>>()).children(more).into_any_element()
    }

    fn unreads(&self, unread: Vec<Unread>, cx: &App) -> AnyElement {
        if unread.is_empty() {
            return EmptyState::new(Glyph::Inbox, cx.t(t::NOTHING_NEW))
                .detail(cx.t(t::NOTHING_NEW_DETAIL))
                .into_any_element();
        }
        let rows = unread.into_iter().map(|u| {
            let key = u.key;
            let id = ElementId::Name(format!("{}-{}", key.instance.0, key.id).into());
            let name = panel::place(key, cx);
            let row = match u.person {
                Some(picture) => {
                    let own = cx.core().read(|s| s.channel_name(key));
                    ChannelRow::conversation(id, name, picture, None).called(own)
                }
                None => ChannelRow::new(id, name, u.icon),
            };
            row.unread(u.badge.unread)
                .mentions(u.badge.mentions)
                .actions(move |cx| {
                    let read = IconBtn::new("read", Glyph::Check, cx.t(crate::i18n::chat::MARK_READ));
                    vec![read.on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        cx.core().mark_read(key);
                    })]
                })
                .on_click(move |_, window, cx| {
                    overlay::close(window, cx);
                    crate::shell::go(Location::Channel(key), cx);
                })
        });
        panel::list("inbox").children(rows.collect::<Vec<_>>()).into_any_element()
    }
}

impl Render for Inbox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let unread = unread(cx);
        let read = (!unread.is_empty()).then(|| {
            let keys: Vec<_> = unread.iter().map(|u| u.key).collect();
            IconBtn::new("read", Glyph::MarkRead, cx.t(t::MARK_ALL_READ))
                .on_click(move |_, _, cx| keys.iter().for_each(|k| cx.core().mark_read(*k)))
                .into_any_element()
        });
        let unreads = match unread.len() {
            0 => cx.t(find::UNREADS),
            n => format!("{} ({n})", cx.t(find::UNREADS)).into(),
        };
        let tabs = [(Page::Mentions, cx.t(find::TAB_MENTIONS)), (Page::Unreads, unreads)];
        let tabs = tabs.into_iter().enumerate().map(|(i, (page, label))| {
            chip(
                ("tab", i),
                label,
                self.page == page,
                cx.listener(move |this, _: &bool, _, cx| {
                    this.page = page;
                    cx.notify();
                }),
            )
        });
        let tabs = div().flex().flex_none().gap(px(8.0)).px(px(12.0)).pb(px(4.0)).children(tabs.collect::<Vec<_>>());
        let content = match self.page {
            Page::Mentions => self.mentions(cx),
            Page::Unreads => self.unreads(unread, cx),
        };
        let body = div().flex().flex_col().flex_1().min_h_0().child(tabs).child(content);
        panel::frame(cx.t(t::INBOX), Glyph::Inbox, read.into_iter().collect(), body.into_any_element(), window, cx)
    }
}
