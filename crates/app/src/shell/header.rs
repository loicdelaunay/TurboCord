//! Above the messages: where we are, and what the place offers.

use super::{Drawer, members, sidebar::channel_icon, with_shell};
use crate::{
    bridge::follow,
    dialogs,
    i18n::{Translate, shell as t},
    images, menus, overlay,
    people::presence,
    plugins::shown as added,
    popups,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_core::{Change, Key, Location, State, markup};
use turbocord_model::ChannelKind;
use turbocord_plugin_host::Target;
use turbocord_ui::{
    Metrics, UiExt,
    avatar::{Avatar, Presence},
    base::IconBtn,
    icons::{Glyph, icon},
    media::Source,
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub struct Header {
    narrow: bool,
    members_docked: bool,
    width: f32,
    _follow: Subscription,
}

/// `Point` is where the button is.
type Run = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

/// A button, or a line of the menu that gathers them when there is no room.
struct Action {
    id: &'static str,
    glyph: Glyph,
    label: SharedString,
    selected: bool,
    run: Run,
}

impl Action {
    fn new(
        id: &'static str,
        glyph: Glyph,
        label: SharedString,
        run: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self { id, glyph, label, selected: false, run: Rc::new(run) }
    }

    fn button(self) -> IconBtn {
        IconBtn::new(self.id, self.glyph, self.label)
            .selected(self.selected)
            .on_click(move |e, window, cx| (self.run)(e.position(), window, cx))
    }
}

/// Opens `actions` in a menu. What they open appears where the button is.
fn more(actions: Vec<Action>, label: SharedString) -> IconBtn {
    let actions: Rc<[Action]> = actions.into();
    IconBtn::new("more", Glyph::MoreVert, label).on_click(move |e, window, cx| {
        let (actions, at) = (actions.clone(), e.position());
        overlay::menu(at, window, cx, move |_, _| {
            let line = |a: &Action| {
                let run = a.run.clone();
                MenuEntry::new(a.label.clone(), move |window, cx| run(at, window, cx)).icon(a.glyph)
            };
            actions.iter().map(line).collect()
        });
    })
}

/// What is around the name takes its width whatever happens.
struct Around<'a> {
    metrics: &'a Metrics,
    width: f32,
    /// The button of the drawer.
    menu: bool,
    /// The width of the icon or the picture.
    leading: f32,
    messages: bool,
}

impl Around<'_> {
    /// Left to the name, next to this many buttons and a search of this width.
    fn name(&self, buttons: usize, search: f32) -> f32 {
        let m = self.metrics;
        let button = m.touch_target + m.gap;
        let menu = if self.menu { button } else { 0.0 };
        let search = if self.messages { search + m.gap } else { 0.0 };
        let buttons = buttons as f32 * (m.touch_target + m.gap * 0.5) + m.gap * 0.5;
        let fixed = m.padding * 2.0 + menu + self.leading + m.gap * 2.0 + buttons + search + m.touch_target;
        self.width - fixed
    }

    /// With less, a name says little.
    fn fits(&self, buttons: usize, search: f32) -> bool {
        self.name(buttons, search) >= 88.0 * self.metrics.text_scale
    }

    fn search_field(&self) -> f32 {
        self.metrics.sidebar_width * 0.6
    }

    /// Wide enough for the topic and the search field.
    fn is_roomy(&self, actions: usize) -> bool {
        const ROOMY: f32 = 560.0;
        self.width >= ROOMY && self.fits(actions, self.search_field())
    }

    /// How many of the last actions stay out of the menu: all of them, then the list of
    /// members alone, then none.
    fn kept(&self, actions: usize, members: bool) -> usize {
        let search = if self.is_roomy(actions) { self.search_field() } else { self.metrics.touch_target };
        let members = usize::from(members);
        if actions < 2 || self.fits(actions, search) {
            actions
        } else if actions - members >= 2 && self.fits(1 + members, search) {
            members
        } else {
            0
        }
    }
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
        Self { narrow: false, members_docked: true, width: f32::MAX, _follow: follow }
    }

    /// Without a docked sidebar, a button opens it.
    pub fn set_layout(&mut self, narrow: bool, members_docked: bool, width: f32, cx: &mut Context<Self>) {
        let layout = (narrow, members_docked, width);
        if layout != (self.narrow, self.members_docked, self.width) {
            (self.narrow, self.members_docked, self.width) = layout;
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
        let menu = self.narrow.then(|| {
            IconBtn::new("drawer", Glyph::Menu, cx.t(t::OPEN_MENU)).on_click(|_, window, cx| {
                with_shell(window, cx, |shell, _, cx| shell.toggle_drawer(Drawer::Channels, cx));
            })
        });
        // In the order of Discord: threads, notifications, pins, members, search, inbox.
        let mut actions = Vec::new();
        if let Some(channel) = shown.channel {
            if shown.threads {
                actions.push(Action::new("threads", Glyph::Thread, cx.t(t::THREADS), move |at, window, cx| {
                    popups::threads::open(channel, at, window, cx);
                }));
            }
            if shown.guild {
                let bell = if shown.muted { Glyph::BellOff } else { Glyph::Bell };
                actions.push(Action::new("bell", bell, cx.t(t::NOTIFICATIONS), move |at, window, cx| {
                    menus::notifications::open(channel, at, window, cx);
                }));
            } else {
                let label = cx.t(crate::i18n::social::ADD_PEOPLE);
                actions.push(Action::new("add-people", Glyph::GroupAdd, label, move |_, window, cx| {
                    dialogs::group::add(channel, window, cx);
                }));
            }
            if shown.messages {
                actions.push(Action::new("pins", Glyph::Pin, cx.t(t::PINS), |at, window, cx| {
                    popups::pins::open(Some(at), window, cx);
                }));
            }
        }
        let has_members = members::applies(cx);
        if has_members {
            let label = if members_open { t::HIDE_MEMBERS } else { t::SHOW_MEMBERS };
            let toggle = |_, window: &mut Window, cx: &mut App| {
                with_shell(window, cx, |shell, _, cx| shell.toggle_members(cx));
            };
            let members = Action::new("members", Glyph::Members, cx.t(label), toggle);
            actions.push(Action { selected: members_open, ..members });
        }
        let avatar = m.avatar_list * 0.85;
        let around = Around {
            metrics: &m,
            width: self.width,
            menu: self.narrow,
            leading: if matches!(shown.leading, Leading::Icon(_)) { m.icon } else { avatar },
            messages: shown.messages,
        };
        let small = !around.is_roomy(actions.len());
        let kept = actions.split_off(actions.len() - around.kept(actions.len(), has_members));
        let more = (!actions.is_empty()).then(|| more(actions, cx.t(crate::i18n::menus::MORE)));
        let leading = match shown.leading {
            Leading::Icon(glyph) => {
                icon(glyph, px(m.icon)).text_color(color(ColorRole::ON_SURFACE_VARIANT)).into_any_element()
            }
            Leading::Person(image, presence) => {
                Avatar::new("avatar", shown.name.clone(), avatar).image(image).presence(presence).into_any_element()
            }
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
                .w(px(around.search_field()))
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
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(m.gap * 0.5))
                    .children(more)
                    .children(kept.into_iter().map(Action::button)),
            )
            .children(search)
            .child(inbox)
    }
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::*;
    use crate::look::metrics;
    use core::prelude::v1::test;
    use turbocord_theme::Density;

    fn around(metrics: &Metrics, width: f32) -> Around<'_> {
        Around { metrics, width, menu: true, leading: metrics.icon, messages: true }
    }

    #[test]
    fn the_name_and_the_inbox_keep_their_room() {
        for density in Density::ALL {
            let metrics = metrics(density.metrics(), 1.0);
            for width in [320.0, 420.0, 560.0, 700.0, 1280.0] {
                let around = around(&metrics, width);
                let kept = around.kept(4, true);
                let shown = if kept == 4 { 4 } else { kept + 1 };
                let search = if around.is_roomy(4) { around.search_field() } else { metrics.touch_target };
                let left = around.name(shown, search);
                // The narrowest window has no room for a name between the largest buttons,
                // which only eat into the margin.
                let fine = around.fits(shown, search) || width < 420.0 && left >= -metrics.padding;
                assert!(fine, "{density:?} in {width}: {left}");
            }
        }
    }

    #[test]
    fn buttons_only_go_when_they_must() {
        let (normal, large) = (metrics(Density::Normal.metrics(), 1.0), metrics(Density::Large.metrics(), 1.0));
        assert_eq!(around(&normal, 420.0).kept(4, true), 4);
        assert_eq!(around(&large, 480.0).kept(4, true), 1, "the list of members stays longer");
        assert_eq!(around(&large, 420.0).kept(4, true), 0);
        assert_eq!(around(&large, 420.0).kept(1, false), 1, "a menu of one button saves nothing");
        assert!(around(&large, 1000.0).is_roomy(4) && !around(&large, 580.0).is_roomy(4));
    }
}
