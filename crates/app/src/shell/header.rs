//! Above the messages: where we are, and what the place offers.

use super::{Drawer, members, sidebar::channel_icon, with_shell};
use crate::{
    bridge::follow,
    dialogs,
    i18n::{Translate, shell as t},
    images, menus,
    people::presence,
    plugins::shown as added,
    popups,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Key, Location, State, markup};
use turbocord_model::ChannelKind;
use turbocord_plugin_host::Target;
use turbocord_ui::{
    UiExt,
    avatar::{Avatar, Presence},
    base::IconBtn,
    icons::{Glyph, icon},
    media::Source,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub struct Header {
    narrow: bool,
    members_docked: bool,
    /// Wide enough for the topic and the search field.
    roomy: bool,
    _follow: Subscription,
}

enum Leading {
    Icon(Glyph),
    Person(Option<Source>, Option<Presence>),
}

struct Shown {
    channel: Option<Key>,
    leading: Leading,
    name: SharedString,
    topic: Option<SharedString>,
    muted: bool,
    /// In a guild, as opposed to a private conversation.
    guild: bool,
    /// Holds messages, which can be pinned and searched.
    messages: bool,
    threads: bool,
}

fn shown(state: &State, side: f32, lang: crate::i18n::Lang) -> Shown {
    let nowhere = |glyph, name: SharedString| Shown {
        channel: None,
        leading: Leading::Icon(glyph),
        name,
        topic: None,
        muted: false,
        guild: false,
        messages: false,
        threads: false,
    };
    let location = &state.tabs().active().location;
    let key = match location {
        Location::Channel(key) => *key,
        Location::Guild(key) => {
            let name = state.guild(*key).map(|g| g.info.name.clone()).unwrap_or_default();
            return nowhere(Glyph::Dns, name.into());
        }
        _ => return nowhere(Glyph::Friends, t::FRIENDS.get(lang).into()),
    };
    let known = state.instance(key.instance).and_then(|i| Some((i, i.channel(key.id)?)));
    let Some((instance, channel)) = known else {
        return nowhere(Glyph::Text, state.tabs().active().title.clone().into());
    };
    let leading = match channel.kind {
        ChannelKind::Dm => {
            let other = instance.recipients(channel).next();
            let status = other.and_then(|u| instance.presences.get(&u.id)).map(|p| p.status);
            Leading::Person(images::conversation(instance, channel, side), Some(presence(status)))
        }
        ChannelKind::GroupDm => Leading::Person(images::conversation(instance, channel, side), None),
        kind => Leading::Icon(channel_icon(kind).glyph()),
    };
    let topic = channel.topic.as_deref().map(|t| markup::plain(state, key, t)).filter(|t| !t.is_empty());
    Shown {
        channel: Some(key),
        leading,
        name: state.channel_name(key).into(),
        topic: topic.map(SharedString::from),
        muted: instance.channel_settings(key.id).muted,
        guild: !channel.kind.is_dm(),
        // Voice channels have some too, but no list to show them yet.
        messages: channel.kind.has_messages() && !channel.kind.is_voice(),
        threads: matches!(channel.kind, ChannelKind::Text | ChannelKind::Announcement),
    }
}

impl Header {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            let mine = |c: &Change| {
                matches!(
                    c,
                    Change::Tabs
                        | Change::Channels(_)
                        | Change::PrivateChannels
                        | Change::Settings
                        | Change::Presence
                        | Change::Unread(_)
                        | Change::Relationships
                )
            };
            if batch.any(mine) || batch.instances() {
                cx.notify();
            }
        });
        let ornaments = added::follow(cx, |_, t| matches!(t, Target::Channel(_)));
        let follow = Subscription::join(follow, ornaments);
        Self { narrow: false, members_docked: true, roomy: true, _follow: follow }
    }

    /// Without a docked sidebar, a button opens it.
    pub fn set_layout(&mut self, narrow: bool, members_docked: bool, width: f32, cx: &mut Context<Self>) {
        const ROOMY: f32 = 560.0;
        let layout = (narrow, members_docked, width >= ROOMY);
        if layout != (self.narrow, self.members_docked, self.roomy) {
            (self.narrow, self.members_docked, self.roomy) = layout;
            cx.notify();
        }
    }
}

impl Render for Header {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let (shown, members_open, waiting) = cx.core().read(|s| {
            let waiting = s.total_badge().mentions;
            (shown(s, m.avatar_list, lang), s.settings.show_member_list && self.members_docked, waiting)
        });
        let has_members = members::applies(cx);
        let small = !self.roomy;
        let menu = self.narrow.then(|| {
            IconBtn::new("drawer", Glyph::Menu, cx.t(t::OPEN_MENU)).on_click(|_, window, cx| {
                with_shell(window, cx, |shell, _, cx| shell.toggle_drawer(Drawer::Channels, cx));
            })
        });
        let leading = match shown.leading {
            Leading::Icon(glyph) => {
                icon(glyph, px(m.icon)).text_color(color(ColorRole::ON_SURFACE_VARIANT)).into_any_element()
            }
            Leading::Person(image, presence) => Avatar::new("avatar", shown.name.clone(), m.avatar_list * 0.85)
                .image(image)
                .presence(presence)
                .into_any_element(),
        };
        let channel = shown.channel;
        let ornaments = channel.map(|c| added::ornaments(Target::Channel(c), cx)).unwrap_or_default();
        let ornaments = ornaments.iter().enumerate().map(|(i, o)| {
            o.render(("ornament", i), (m.icon_small - 2.0).max(12.0), ColorRole::SURFACE, cx).into_any_element()
        });
        let ornaments: Vec<_> = ornaments.collect();
        let topic = shown.topic.filter(|_| !small).map(|topic| {
            let full = topic.clone();
            [
                div()
                    .flex_none()
                    .w(px(1.0))
                    .h(px(m.header_height * 0.45))
                    .bg(color(ColorRole::OUTLINE_VARIANT))
                    .into_any_element(),
                div()
                    .id("topic")
                    .min_w_0()
                    .truncate()
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .cursor_pointer()
                    .hover(|s| s.text_color(color(ColorRole::ON_SURFACE)))
                    .child(topic)
                    .on_click(move |_, window, cx| {
                        if let Some(channel) = channel {
                            dialogs::topic::open(channel, full.clone(), window, cx);
                        }
                    })
                    .into_any_element(),
            ]
        });
        // In the order of Discord: threads, notifications, pins, members, search, inbox.
        let mut actions = Vec::new();
        if let Some(channel) = channel {
            if shown.threads {
                actions.push(
                    IconBtn::new("threads", Glyph::Thread, cx.t(t::THREADS))
                        .on_click(move |e, window, cx| popups::threads::open(channel, e.position(), window, cx)),
                );
            }
            if shown.guild {
                let bell = if shown.muted { Glyph::BellOff } else { Glyph::Bell };
                actions.push(
                    IconBtn::new("bell", bell, cx.t(t::NOTIFICATIONS))
                        .on_click(move |e, window, cx| menus::notifications::open(channel, e.position(), window, cx)),
                );
            }
            if !shown.guild {
                let label = crate::i18n::social::ADD_PEOPLE;
                actions.push(
                    IconBtn::new("add-people", Glyph::GroupAdd, cx.t(label))
                        .on_click(move |_, window, cx| dialogs::group::add(channel, window, cx)),
                );
            }
            if shown.messages {
                actions.push(
                    IconBtn::new("pins", Glyph::Pin, cx.t(t::PINS))
                        .on_click(|e, window, cx| popups::pins::open(Some(e.position()), window, cx)),
                );
            }
        }
        if has_members {
            let label = if members_open { t::HIDE_MEMBERS } else { t::SHOW_MEMBERS };
            actions.push(
                IconBtn::new("members", Glyph::Members, cx.t(label))
                    .selected(members_open)
                    .on_click(|_, window, cx| with_shell(window, cx, |shell, _, cx| shell.toggle_members(cx))),
            );
        }
        let search = shown.messages.then(|| {
            if small {
                return IconBtn::new("search", Glyph::Search, cx.t(t::SEARCH))
                    .on_click(|_, window, cx| popups::search::open(window, cx))
                    .into_any_element();
            }
            // Looks like the field it opens: the text is typed in the panel of results.
            let height = (m.header_height * 0.6).clamp(20.0, 36.0);
            div()
                .id("search")
                .role(Role::Button)
                .aria_label(cx.t(t::SEARCH))
                .tab_index(0)
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .w(px(m.sidebar_width * 0.6))
                .h(px(height))
                .px(px(m.gap * 1.25))
                .rounded_full()
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.16)))
                .cursor_pointer()
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(cx.t(t::SEARCH))
                .child(icon(Glyph::Search, px(m.icon_small)))
                .on_click(|_, window, cx| popups::search::open(window, cx))
                .into_any_element()
        });
        let inbox = IconBtn::new("inbox", Glyph::Inbox, cx.t(t::INBOX))
            .badge(waiting)
            .on_click(|e, window, cx| popups::inbox::open(Some(e.position()), window, cx));
        div()
            .flex()
            .size_full()
            .items_center()
            .px(px(m.padding))
            .gap(px(m.gap))
            .children(menu)
            .child(leading)
            .child(
                div()
                    .min_w_0()
                    .when(topic.is_some(), |d| d.flex_none().max_w(relative(0.4)))
                    .truncate()
                    .type_scale(Type::Title)
                    .child(shown.name),
            )
            .children(ornaments)
            .children(topic.into_iter().flatten())
            .child(div().flex_1())
            .child(div().flex().flex_none().items_center().gap(px(m.gap * 0.5)).children(actions))
            .children(search)
            .child(inbox)
    }
}
