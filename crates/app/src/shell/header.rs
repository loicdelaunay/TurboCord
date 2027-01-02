//! Above the messages: where we are, and what the place offers.

use super::{Drawer, members, sidebar::channel_icon, with_shell};
use crate::{
    bridge::follow,
    calls::status,
    dialogs,
    i18n::{Translate, calls, shell as t},
    images, menus, overlay,
    people::presence,
    plugins::shown as added,
    popups,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_core::{Change, Key, Location, PaneId, State, Tab, markup, state::Instance};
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
    pane: PaneId,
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

/// Where the search is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Search {
    Field,
    Button,
    Menu,
}

/// What stays out of the menu, by order of what goes there last.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Kept {
    /// How many of the last actions.
    actions: usize,
    search: Search,
    inbox: bool,
}

impl Around<'_> {
    /// Left to the name, next to `actions` buttons of which these are kept.
    fn name(&self, actions: usize, kept: Kept) -> f32 {
        let m = self.metrics;
        let button = m.touch_target + m.gap;
        let menu = if self.menu { button } else { 0.0 };
        let search = match kept.search {
            _ if !self.messages => 0.0,
            Search::Field => self.search_field() + m.gap,
            Search::Button => button,
            Search::Menu => 0.0,
        };
        let more = usize::from(kept.actions < actions || kept.search == Search::Menu || !kept.inbox);
        let buttons = (kept.actions + more) as f32 * (m.touch_target + m.gap * 0.5) + m.gap * 0.5;
        let inbox = if kept.inbox { m.touch_target } else { 0.0 };
        self.width - (m.padding * 2.0 + menu + self.leading + m.gap * 2.0 + buttons + search + inbox)
    }

    /// With less, a name says little.
    fn fits(&self, actions: usize, kept: Kept) -> bool {
        self.name(actions, kept) >= 88.0 * self.metrics.text_scale
    }

    fn search_field(&self) -> f32 {
        self.metrics.sidebar_width * 0.6
    }

    /// The first that leaves room for the name. `members`: the last action is their list.
    fn kept(&self, actions: usize, members: bool) -> Kept {
        const ROOMY: f32 = 560.0;
        let members = usize::from(members);
        let all = Kept { actions, search: Search::Button, inbox: true };
        let field = (self.width >= ROOMY).then_some(Kept { search: Search::Field, ..all });
        // A menu of a single button saves nothing.
        let some = (actions - members >= 2).then_some(Kept { actions: members, ..all });
        let none = (actions >= 2).then_some(Kept { actions: 0, ..all });
        let inbox = Kept { actions: 0, search: Search::Menu, inbox: true };
        let mut tried = [field, Some(all), some, none, Some(inbox)].into_iter().flatten();
        tried.find(|k| self.fits(actions, *k)).unwrap_or(Kept { inbox: false, ..inbox })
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
    /// The guild and the server, next to panes of others.
    origin: Option<SharedString>,
    topic: Option<SharedString>,
    muted: bool,
    /// In a guild, as opposed to a private conversation.
    guild: bool,
    /// Whether there is a call in this private conversation. `None` when we are in it, or where nobody
    /// can be called.
    call: Option<bool>,
    /// Holds messages, which can be pinned and searched.
    messages: bool,
    voice: bool,
    threads: bool,
}

fn origin(state: &State, instance: &Instance, channel: Key) -> String {
    let guild = instance.guild_of(channel.id).map(|g| g.info.name.as_str());
    let server = (state.instances.len() > 1).then_some(instance.config.name.as_str());
    [guild, server].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn shown(state: &State, tab: &Tab, side: f32, lang: crate::i18n::Lang) -> Shown {
    let several = state.laid_out().count() > 1;
    let nowhere = |glyph, name: SharedString| Shown {
        channel: None,
        leading: Leading::Icon(glyph),
        name,
        origin: None,
        topic: None,
        muted: false,
        guild: false,
        call: None,
        messages: false,
        voice: false,
        threads: false,
    };
    let key = match &tab.location {
        Location::Channel(key) => *key,
        Location::Guild(key) => {
            let name = state.guild(*key).map(|g| g.info.name.clone()).unwrap_or_default();
            return nowhere(Glyph::Dns, name.into());
        }
        page if page.is_requests() => {
            return nowhere(Glyph::Mail, crate::i18n::people::REQUESTS.get(lang).into());
        }
        _ => return nowhere(Glyph::Friends, t::FRIENDS.get(lang).into()),
    };
    let known = state.instance(key.instance).and_then(|i| Some((i, i.channel(key.id)?)));
    let Some((instance, channel)) = known else {
        return nowhere(Glyph::Text, tab.title.clone().into());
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
    // What goes on in a voice channel now says more than what it is for.
    let words = status::words(state, key);
    let topic =
        words.as_deref().or(channel.topic.as_deref()).map(|t| markup::plain(state, key, t)).filter(|t| !t.is_empty());
    Shown {
        channel: Some(key),
        leading,
        name: state.channel_name(key).into(),
        origin: several.then(|| origin(state, instance, key)).filter(|o| !o.is_empty()).map(SharedString::from),
        topic: topic.map(SharedString::from),
        muted: instance.channel_settings(key.id).muted,
        guild: !channel.kind.is_dm(),
        call: state
            .call_refused(key)
            .is_none()
            .then(|| state.private_call(key).is_some())
            .filter(|_| channel.kind.is_dm() && state.call.as_ref().is_none_or(|call| call.channel != key)),
        // Voice channels have some too, but no list to show them yet.
        messages: channel.kind.has_messages() && !channel.kind.is_voice(),
        voice: channel.kind.is_voice(),
        threads: matches!(channel.kind, ChannelKind::Text | ChannelKind::Announcement),
    }
}

impl Header {
    pub fn new(pane: PaneId, cx: &mut Context<Self>) -> Self {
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
                        | Change::Call
                )
            };
            if batch.any(mine) || batch.instances() {
                cx.notify();
            }
        });
        let ornaments = added::follow(cx, |_, t| matches!(t, Target::Channel(_)));
        let follow = Subscription::join(follow, ornaments);
        Self { pane, narrow: false, members_docked: true, width: f32::MAX, _follow: follow }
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
        let pane = self.pane;
        let found = cx.core().read(|s| {
            let tab = s.tabs().pane(pane)?.active();
            let members = (members::applies(s, &tab.location), s.settings.show_member_list && self.members_docked);
            Some((shown(s, tab, m.avatar_list, lang), members, s.total_badge().mentions))
        });
        let Some((shown, (has_members, members_open), waiting)) = found else { return div() };
        let menu = self.narrow.then(|| {
            IconBtn::new("drawer", Glyph::Menu, cx.t(t::OPEN_MENU)).on_click(|_, window, cx| {
                with_shell(window, cx, |shell, _, cx| shell.toggle_drawer(Drawer::Channels, cx));
            })
        });
        // In the order of Discord: calling, threads, notifications, pins, members, search, inbox.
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
                if let Some(going_on) = shown.call {
                    let label = cx.t(if going_on { calls::JOIN_VOICE } else { calls::START });
                    actions.push(Action::new("call", Glyph::Call, label, move |_, _, cx| {
                        crate::calls::start(channel, cx)
                    }));
                    if !going_on {
                        let label = cx.t(crate::i18n::video::VIDEO_CALL);
                        actions.push(Action::new("video-call", Glyph::Camcorder, label, move |_, _, cx| {
                            crate::calls::video::start_with_camera(channel, cx);
                        }));
                    }
                }
                let label = cx.t(crate::i18n::social::ADD_PEOPLE);
                actions.push(Action::new("add-people", Glyph::GroupAdd, label, move |_, window, cx| {
                    dialogs::group::add(channel, window, cx);
                }));
            }
            if shown.messages {
                actions.push(Action::new("pins", Glyph::Pin, cx.t(t::PINS), move |at, window, cx| {
                    popups::pins::open(channel, Some(at), window, cx);
                }));
            }
        }
        if shown.voice {
            let open = crate::look::sizes(cx).voice_chat;
            let label = if open { t::HIDE_VOICE_CHAT } else { t::SHOW_VOICE_CHAT };
            let toggle = |_, window: &mut Window, cx: &mut App| {
                with_shell(window, cx, |shell, window, cx| shell.toggle_voice_chat(window, cx));
            };
            actions.push(Action { selected: open, ..Action::new("voice-chat", Glyph::Direct, cx.t(label), toggle) });
        }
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
        let kept = around.kept(actions.len(), has_members);
        let room = around.name(actions.len(), kept);
        let small = kept.search != Search::Field;
        let shown_actions = actions.split_off(actions.len() - kept.actions);
        if let Some(channel) = shown.channel.filter(|_| shown.messages && kept.search == Search::Menu) {
            actions.push(Action::new("search", Glyph::Search, cx.t(t::SEARCH), move |_, window, cx| {
                popups::search::open(channel, window, cx);
            }));
        }
        if !kept.inbox {
            actions.push(Action::new("inbox", Glyph::Inbox, cx.t(t::INBOX), |at, window, cx| {
                popups::inbox::open(Some(at), window, cx);
            }));
        }
        let more = (!actions.is_empty()).then(|| {
            let more = more(actions, cx.t(crate::i18n::menus::MORE));
            if kept.inbox { more } else { more.badge(waiting) }
        });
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
        // The topic gives way first, then where the conversation is: its name says more.
        let shrink = |mut d: Div, factor: f32| {
            d.style().flex_shrink = Some(factor);
            d.min_w_0().truncate()
        };
        // Next to both names, or not at all: a few letters of it say nothing.
        let before = if shown.origin.is_some() { 360.0 } else { 200.0 };
        let topic = shown.topic.filter(|_| !small && room >= before * m.text_scale).map(|topic| {
            let full = topic.clone();
            [
                div()
                    .flex_none()
                    .w(px(1.0))
                    .h(px(m.header_height * 0.45))
                    .bg(color(ColorRole::OUTLINE_VARIANT))
                    .into_any_element(),
                shrink(div(), 10_000.0)
                    .id("topic")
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
        let search = channel.filter(|_| shown.messages && kept.search != Search::Menu).map(|channel| {
            if small {
                return IconBtn::new("search", Glyph::Search, cx.t(t::SEARCH))
                    .on_click(move |_, window, cx| popups::search::open(channel, window, cx))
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
                .on_click(move |_, window, cx| popups::search::open(channel, window, cx))
                .into_any_element()
        });
        let inbox = kept.inbox.then(|| {
            IconBtn::new("inbox", Glyph::Inbox, cx.t(t::INBOX))
                .badge(waiting)
                .on_click(|e, window, cx| popups::inbox::open(Some(e.position()), window, cx))
        });
        let described = topic.is_some();
        let origin = shown.origin.filter(|_| room >= 150.0 * m.text_scale).map(|origin| {
            shrink(div(), 100.0)
                .when(described, |d| d.max_w(relative(0.3)))
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(origin)
        });
        div()
            .flex()
            .size_full()
            .items_center()
            .px(px(m.padding))
            .gap(px(m.gap))
            .children(menu)
            .child(leading)
            .child(
                shrink(div(), 1.0)
                    .when(described, |d| d.max_w(relative(0.4)))
                    .type_scale(Type::Title)
                    .child(shown.name),
            )
            .children(origin)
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
                    .children(shown_actions.into_iter().map(Action::button)),
            )
            .children(search)
            .children(inbox)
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
    fn the_name_keeps_its_room() {
        for density in Density::ALL {
            let metrics = metrics(density.metrics(), 1.0);
            for menu in [true, false] {
                for width in (260..1400).step_by(20).map(|w| w as f32) {
                    let around = Around { menu, ..around(&metrics, width) };
                    // The largest buttons leave less in a pane that no window gives.
                    if width < 320.0 && metrics.touch_target > 40.0 {
                        continue;
                    }
                    let kept = around.kept(4, true);
                    assert!(around.fits(4, kept), "{density:?} in {width}: {kept:?}, {}", around.name(4, kept));
                }
            }
        }
    }

    #[test]
    fn buttons_only_go_when_they_must() {
        let (normal, large) = (metrics(Density::Normal.metrics(), 1.0), metrics(Density::Large.metrics(), 1.0));
        let button = |actions| Kept { actions, search: Search::Button, inbox: true };
        assert_eq!(around(&normal, 420.0).kept(4, true), button(4));
        assert_eq!(around(&large, 480.0).kept(4, true), button(1), "the list of members stays longer");
        assert_eq!(around(&large, 420.0).kept(4, true), button(0));
        assert_eq!(around(&large, 1000.0).kept(4, true), Kept { search: Search::Field, ..button(4) });
        assert_eq!(around(&large, 580.0).kept(4, true).search, Search::Button);
        assert_eq!(around(&large, 300.0).kept(1, false).search, Search::Menu, "never a menu of one button");
    }
}
