//! The open places, as the tabs of a browser.

use crate::{
    bridge::follow,
    i18n::{Translate, settings as settings_t, shell as t},
    images,
    keys::{GoBack, GoForward},
    menus,
    shared::AppExt,
    shell::{navigate::open_in_new_tab, sidebar::channel_icon},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Key, Location, State, Tab as Known, TabId};
use turbocord_model::ChannelKind;
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    icons::Glyph,
    tabs::{Tab, TabStrip, tab_height},
};

pub struct TabBar {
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
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            let mine = |c: &Change| {
                matches!(c, Change::Tabs | Change::Unread(_) | Change::Channels(_) | Change::PrivateChannels)
            };
            if batch.any(mine) || batch.instances() {
                cx.notify();
            }
        });
        Self { scroll: ScrollHandle::new(), active: None, _follow: follow }
    }
}

impl Render for TabBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let (tabs, active, back, forward) = cx.core().read(|s| {
            let tabs: Vec<_> = s.tabs().list().iter().map(|known| tab(s, known, lang)).collect();
            let active = s.tabs().active();
            (tabs, active.id, active.can_go_back(), active.can_go_forward())
        });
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
            .on_move(|moved, target, after, _, cx| {
                cx.core().tabs(|t| {
                    let place = |id| t.list().iter().position(|tab| tab.id == TabId(id));
                    if let (Some(from), Some(to)) = (place(moved), place(target)) {
                        // Taking the tab out shifts those that followed it.
                        let to = to + usize::from(after) - usize::from(from < to + usize::from(after));
                        t.reorder(TabId(moved), to);
                    }
                });
            })
            .on_new(|_, _, cx| open_in_new_tab(Location::Friends, true, cx))
            .on_overflow(|e, window, cx| menus::tab::open_list(e.position(), window, cx));
        div()
            .flex()
            .items_center()
            .size_full()
            .pl(px(cx.ui().metrics().gap * 0.5))
            .child(arrow("back", Glyph::ArrowBack, t::BACK, back, || Box::new(GoBack)))
            .child(arrow("forward", Glyph::ArrowForward, t::FORWARD, forward, || Box::new(GoForward)))
            .child(div().flex_1().min_w_0().child(strip))
    }
}
