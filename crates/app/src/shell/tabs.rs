//! The open places of a pane, as the tabs of a browser.

use crate::{
    bridge::follow,
    i18n::{Translate, people, settings as settings_t, shell as t},
    images,
    keys::{GoBack, GoForward},
    menus,
    shared::AppExt,
    shell::{
        drag::{DraggedPlace, Held},
        pane::copies,
        sidebar::channel_icon,
    },
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Key, Location, PaneId, State, Tab as Known, TabId};
use turbocord_model::ChannelKind;
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    icons::Glyph,
    tabs::{DraggedTab, Tab, TabStrip, tab_height},
};

pub struct TabBar {
    pane: PaneId,
    /// Not the pane in use.
    quiet: bool,
    /// Left free at the end.
    trailing: f32,
    moves_window: bool,
    scroll: ScrollHandle,
    active: Option<TabId>,
    _follow: Subscription,
}

fn tab(state: &State, known: &Known, lang: crate::i18n::Lang) -> Tab {
    let mut tab = Tab::new(known.id.0, known.title.clone(), Glyph::Text);
    tab.pinned = known.pinned;
    match &known.location {
        Location::Friends => {
            tab.title = t::FRIENDS.get(lang).into();
            tab.icon = Glyph::Friends;
        }
        Location::Channel(key) => channel(state, *key, &mut tab),
        Location::Guild(key) => {
            tab.icon = Glyph::Dns;
            if let Some(guild) = state.guild(*key) {
                tab.title = guild.info.name.clone().into();
            }
        }
        Location::Settings(_) => {
            tab.title = settings_t::TITLE.get(lang).into();
            tab.icon = Glyph::Settings;
        }
        page if page.is_requests() => {
            tab.title = people::REQUESTS.get(lang).into();
            tab.icon = Glyph::Mail;
        }
        Location::Page(name) => tab.title = name.clone().into(),
    }
    tab
}

fn channel(state: &State, key: Key, tab: &mut Tab) {
    let Some(instance) = state.instance(key.instance) else { return };
    let name = state.channel_name(key);
    if !name.is_empty() {
        tab.title = name.into();
    }
    let badge = instance.channel_badge(key.id);
    (tab.unread, tab.mentions) = (badge.unread, badge.mentions);
    let Some(channel) = instance.channel(key.id) else { return };
    tab.icon = if channel.kind == ChannelKind::Dm { Glyph::Person } else { channel_icon(channel.kind).glyph() };
    if channel.kind.is_dm() {
        tab.icon = if channel.kind == ChannelKind::GroupDm { Glyph::Members } else { Glyph::Person };
        tab.image = images::conversation(instance, channel, 24.0);
    }
    let guild = instance.guild_of(key.id).map(|g| g.info.name.as_str());
    let server = (state.instances.len() > 1).then_some(instance.config.name.as_str());
    let place: Vec<_> = [guild, server].into_iter().flatten().collect();
    tab.origin = (!place.is_empty()).then(|| place.join(" · ").into());
}

impl TabBar {
    pub fn new(pane: PaneId, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            let mine = |c: &Change| {
                matches!(c, Change::Tabs | Change::Unread(_) | Change::Channels(_) | Change::PrivateChannels)
            };
            if batch.any(mine) || batch.instances() {
                cx.notify();
            }
        });
        Self {
            pane,
            quiet: false,
            trailing: 0.0,
            moves_window: false,
            scroll: ScrollHandle::new(),
            active: None,
            _follow: follow,
        }
    }

    /// The strip changed size or stands out otherwise: its current tab stays in view.
    pub fn arrange(&mut self, quiet: bool, trailing: f32, moves_window: bool, cx: &mut Context<Self>) {
        (self.quiet, self.active) = (quiet, None);
        (self.trailing, self.moves_window) = (trailing, moves_window);
        cx.notify();
    }
}

impl Render for TabBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let pane = self.pane;
        let found = cx.core().read(|s| {
            let pane = s.tabs().pane(pane)?;
            let tabs: Vec<_> = pane.list().iter().map(|known| tab(s, known, lang)).collect();
            let active = pane.active();
            Some((tabs, active.id, active.can_go_back(), active.can_go_forward()))
        });
        let Some((tabs, active, back, forward)) = found else { return div() };
        if self.active != Some(active) {
            self.active = Some(active);
            if let Some(index) = tabs.iter().position(|t| t.key == active.0) {
                self.scroll.scroll_to_item(index);
            }
        }
        let side = tab_height(cx) - 6.0;
        let arrow = |id: &'static str, glyph, label, enabled: bool, action: fn() -> Box<dyn Action>| {
            IconBtn::new(id, glyph, cx.t(label)).size(side).disabled(!enabled).on_click(move |_, window, cx| {
                window.dispatch_action(action(), cx);
            })
        };
        let strip = TabStrip::new("tabs", tabs, Some(active.0), &self.scroll)
            .on_select(|key, _, cx| cx.core().tabs(|t| t.activate(TabId(key))))
            .on_close(|key, _, cx| cx.core().tabs(|t| t.close(TabId(key))))
            .on_menu(|key, at, window, cx| menus::tab::open(TabId(key), at, window, cx))
            .quiet(self.quiet)
            .moves_window(self.moves_window)
            .on_drop::<DraggedTab>(
                |_| true,
                move |dragged, index, window, cx| {
                    Held::Tab(TabId(dragged.key())).insert(pane, index, copies(window, cx), cx);
                },
            )
            .on_drop::<DraggedPlace>(
                |dragged| dragged.place.is_some(),
                move |dragged, index, _, cx| {
                    if let Some(place) = dragged.place.clone() {
                        Held::Place(place).insert(pane, index, false, cx);
                    }
                },
            )
            .on_new(move |_, _, cx| {
                cx.core().tabs(|t| {
                    t.focus(pane);
                    t.open(Location::Friends, true)
                });
            })
            .on_overflow(move |e, window, cx| menus::tab::open_list(pane, e.position(), window, cx));
        div()
            .flex()
            .items_center()
            .size_full()
            .pl(px(cx.ui().metrics().gap * 0.5))
            .pr(px(self.trailing))
            .child(arrow("back", Glyph::ArrowBack, t::BACK, back, || Box::new(GoBack)))
            .child(arrow("forward", Glyph::ArrowForward, t::FORWARD, forward, || Box::new(GoForward)))
            .child(div().flex_1().min_w_0().child(strip))
    }
}
