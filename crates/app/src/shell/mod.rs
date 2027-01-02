//! The window: rail, sidebar, panes with their tabs, members. Each part is a view
//! of its own, drawn again only when something it shows has changed. Around the
//! panes, everything follows the active one.

mod banners;
mod channel_order;
pub mod chrome;
mod drag;
mod edges;
mod header;
mod members;
pub mod navigate;
mod pane;
pub mod rail;
mod rail_order;
mod rows;
mod sidebar;
mod split;
mod tabs;
#[cfg(test)]
mod tests;
mod title;
pub mod user_panel;
pub mod window;

pub use navigate::{go, jump, open_in_new_tab};
pub use rows::Rows;
pub use sidebar::channel_icon;
use split::fits;
pub use split::may_split;
pub use user_panel::account;

use crate::{
    accounts::Accounts,
    bridge::Batch,
    calls::{self, CallPanel, IncomingCalls, Strip},
    chat::{Composer, Desk},
    dev, dialogs, keys, look,
    overlay::{self, Overlays},
    player::PlayerCard,
    popups, settings,
    shared::AppExt,
};
use edges::Edge;
use gpui_kit::{prelude::*, *};
use pane::{Pane, Setting};
use turbocord_core::{Appearance, Change, Key, Location, PaneId, State};
use turbocord_theme::{Panels, Placement};
use turbocord_ui::{
    Metrics, UiExt,
    overlay::OverlayPanel,
    tabs::tab_height,
    theme::{ColorRole, color},
};

/// Width of what comes in place of the members.
const ASIDE: f32 = 420.0;
/// How far the window has to grow before the panes that had no room come back.
const MARGIN: f32 = 24.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Drawer {
    Channels,
    Members,
}

/// Shown on the right of the panes, about a guild or a conversation: the search.
struct Aside {
    place: Key,
    /// Where it was asked, as long as something of the same place is there.
    pane: PaneId,
    view: AnyView,
}

pub struct Shell {
    rail: Entity<rail::Rail>,
    sidebar: Entity<sidebar::Sidebar>,
    call: Entity<CallPanel>,
    /// What we show, while the panel is not there to say it.
    strip: Entity<Strip>,
    incoming: Entity<IncomingCalls>,
    player: Entity<PlayerCard>,
    user: Entity<user_panel::UserPanel>,
    banners: Entity<banners::Banners>,
    members: Entity<members::Members>,
    /// Those of the core, in the same places.
    panes: Vec<(PaneId, Entity<Pane>)>,
    /// What they hand over to each other.
    desk: Desk,
    split: split::Split,
    overlays: Entity<Overlays>,
    downloads: Entity<crate::files::Transfers>,
    tools: Entity<dev::Tools>,
    /// The active pane and what it shows, as last followed.
    here: (PaneId, Location),
    panels: Option<Panels>,
    drawer: Option<Drawer>,
    /// Width of the servers, then of the channels, and of what is on the right; nothing when they
    /// are not docked.
    left: (f32, f32),
    right: f32,
    /// The edge of a panel is being moved.
    moving: Option<edges::Moving>,
    /// In place of the members.
    aside: Option<Aside>,
    /// Covers everything: settings, accounts.
    page: Option<AnyView>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    fn new(overlays: Entity<Overlays>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = cx.hub();
        let subscriptions = vec![
            cx.subscribe_in(&hub, window, |this, _, batch: &Batch, window, cx| {
                if batch.has(Change::Settings) {
                    crate::shared::with_window(cx, look::apply);
                    cx.notify();
                }
                if batch.has(Change::Tabs) || batch.any(|c| matches!(c, Change::Channels(_) | Change::PrivateChannels))
                {
                    this.relocate(window, cx);
                }
                if batch.has(Change::Instances) {
                    this.welcome(cx);
                }
                title::refresh(cx);
                crate::arrival::greet(batch, cx);
            }),
            drag::cancel_with_escape(cx),
            cx.observe_window_bounds(window, |this, window, cx| {
                look::apply(window, cx);
                window::remember(window, cx);
                this.fit(window, cx);
                cx.notify();
            }),
            cx.observe_window_activation(window, |_, window, cx| {
                let focused = window.is_window_active();
                cx.core().view(|v| v.focused = focused);
            }),
            cx.observe_window_visibility(window, |_, visibility, _, cx| {
                cx.core().view(|v| v.visible = visibility.is_visible());
            }),
            // What had the focus is gone, such as the row of a removed account:
            // without this the shortcuts would stop working.
            // Also in a dialog, whose next step may lack the button just pressed:
            // Escape must still reach us.
            cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus, cx)),
            cx.observe_window_appearance(window, |_, window, cx| {
                if cx.core().read(|s| s.settings.appearance == Appearance::System) {
                    look::apply(window, cx);
                }
            }),
        ];
        let focused = window.is_window_active();
        // The former window may have been closed on a page.
        cx.core().view(|v| (v.visible, v.focused, v.covered) = (true, focused, false));
        let mut this = Self {
            rail: cx.new(rail::Rail::new),
            sidebar: cx.new(|cx| sidebar::Sidebar::new(window, cx)),
            call: cx.new(|cx| CallPanel::new(window, cx)),
            strip: cx.new(Strip::new),
            incoming: cx.new(IncomingCalls::new),
            player: cx.new(|cx| PlayerCard::new(window, cx)),
            user: cx.new(user_panel::UserPanel::new),
            banners: cx.new(banners::Banners::new),
            members: cx.new(members::Members::new),
            panes: Vec::new(),
            desk: Desk::default(),
            split: split::Split::default(),
            overlays,
            downloads: crate::files::transfers(cx),
            tools: cx.new(dev::Tools::new),
            here: (PaneId(u64::MAX), Location::default()),
            panels: None,
            drawer: None,
            left: (0.0, 0.0),
            right: 0.0,
            moving: None,
            aside: None,
            page: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.relocate(window, cx);
        this.fit(window, cx);
        this.welcome(cx);
        this
    }

    fn pane(&self, id: PaneId) -> Option<&Entity<Pane>> {
        self.panes.iter().find(|(known, _)| *known == id).map(|(_, pane)| pane)
    }

    /// The pane in use. The core knows of a change before this follows it.
    fn active(&self, cx: &App) -> &Entity<Pane> {
        let id = cx.core().read(|s| s.tabs().active_pane().id);
        // There is always one, see `relocate`.
        self.pane(id).unwrap_or(&self.panes[0].1)
    }

    /// Without any account there is nothing else to show.
    fn welcome(&mut self, cx: &mut Context<Self>) {
        if self.page.is_none() && cx.core().read(|s| s.instances.is_empty()) {
            let this = cx.weak_entity();
            crate::shared::with_window(cx, move |window, cx| {
                let page = cx.new(|cx| Accounts::welcome(window, cx));
                let _ = this.update(cx, |this, cx| this.open_page(page, window, cx));
            });
        }
    }

    /// Covers the window with a page, until [`Self::close_page`].
    pub fn open_page(&mut self, page: impl Into<AnyView>, window: &mut Window, cx: &mut Context<Self>) {
        overlay::hide_tooltip(window);
        self.page = Some(page.into());
        // What arrives behind it is not read.
        cx.core().view(|v| v.covered = true);
        self.drawer = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn close_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = None;
        cx.core().view(|v| v.covered = false);
        self.focus_content(window, cx);
        cx.notify();
        // Still no account: back to the welcome page.
        self.welcome(cx);
    }

    /// Shows what is behind the page that covers the window, if any. Returns whether
    /// it does: unsaved changes keep the page.
    pub fn uncover(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.page.is_some() {
            if crate::manage::draft::keeps(window, cx) {
                return false;
            }
            self.close_page(window, cx);
        }
        true
    }

    /// Shows something on the right of the messages, about `place`.
    pub fn open_aside(&mut self, place: Key, pane: PaneId, view: impl Into<AnyView>, cx: &mut Context<Self>) {
        self.aside = Some(Aside { place, pane, view: view.into() });
        self.drawer = None;
        cx.notify();
    }

    pub fn close_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.aside.take().is_some() {
            self.focus_content(window, cx);
            cx.notify();
        }
    }

    /// After an overlay: back to writing, or to where a page was.
    pub fn regain_focus(&self, former: Option<FocusHandle>, window: &mut Window, cx: &mut Context<Self>) {
        match former {
            _ if overlay::is_open(cx) => {}
            Some(former) if self.page.is_some() => window.focus(&former, cx),
            _ => self.focus_content(window, cx),
        }
    }

    /// Letters typed while a button has the keyboard are the start of a message.
    fn typed(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let combined = keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform;
        let letter =
            keys.key_char.as_deref().filter(|c| !combined && !c.chars().any(|c| c.is_whitespace() || c.is_control()));
        let elsewhere = window
            .context_stack()
            .iter()
            .any(|c| c.contains("Input") || c.contains(keys::MESSAGES) || c.contains(keys::COMPOSER));
        self.catch_up(window, cx);
        if let Some(letter) = letter
            && !elsewhere
            && self.page.is_none()
            && !overlay::is_open(cx)
            && let pane = self.active(cx).read(cx)
            && pane.is_chat()
        {
            pane.composer().clone().update(cx, |c, cx| c.insert(letter, window, cx));
        }
    }

    fn focus_content(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.active(cx).clone().update(cx, |pane, cx| pane.focus_content(window, cx));
    }

    /// Follows the tabs before the core tells of their change, for what is typed right
    /// after a shortcut to go where it leads.
    fn catch_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let there = cx.core().read(|s| {
            let active = s.tabs().active_pane();
            active.id == self.here.0 && active.active().location == self.here.1
        });
        if !there {
            self.relocate(window, cx);
        }
    }

    /// Follows the panes and their tabs.
    fn relocate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (wanted, here, room, accounts) = cx.core().read(|s| {
            let active = s.tabs().active_pane();
            let room: Vec<_> = s.laid_out().map(|p| p.id).collect();
            let accounts: Vec<_> = s.instances.iter().map(|i| i.id()).collect();
            (s.tabs().layout().panes(), (active.id, active.active().location.clone()), room, accounts)
        });
        // Conversations leave their panes before others show them.
        for (_, pane) in &self.panes {
            pane.update(cx, |pane, cx| pane.leave(cx));
        }
        self.panes.retain(|(id, _)| wanted.contains(id));
        self.desk.forget(&wanted, |channel| accounts.contains(&channel.instance));
        for id in wanted {
            match self.pane(id) {
                Some(pane) => pane.clone().update(cx, |pane, cx| pane.relocate(window, cx)),
                None => {
                    let pane = cx.new(|cx| Pane::new(id, &self.desk, window, cx));
                    self.panes.push((id, pane));
                }
            }
        }
        // The one in use first: a channel open twice has a single draft.
        let active = self.active(cx).clone();
        let shown = self.panes.iter().filter(|(id, _)| room.contains(id)).map(|(_, pane)| pane);
        let shown: Vec<_> = std::iter::once(&active).chain(shown.filter(|p| **p != active)).cloned().collect();
        for pane in &shown {
            pane.update(cx, |pane, cx| pane.arrive(window, cx));
        }
        for pane in shown {
            let composer = pane.read(cx).composer().clone();
            composer.update(cx, |c, cx| c.adopt_draft(window, cx));
        }
        // A search is about the place where it was asked.
        self.aside.take_if(|aside| {
            let there = cx.core().read(|s| {
                let place = s.tabs().pane(aside.pane)?.active().location.channel()?;
                Some(place == aside.place || s.guild_of(place) == Some(aside.place))
            });
            there != Some(true)
        });
        if self.here != here {
            self.desk.takes(here.0);
            self.here = here;
            self.drawer = None;
            // A click may have put the keyboard there already.
            let there = self.active(cx).read(cx).has_focus(window, cx);
            if self.page.is_none() && !overlay::is_open(cx) && !there {
                self.focus_content(window, cx);
            }
        }
        cx.notify();
    }

    /// Which panels have room next to the panes, and whether these have some.
    fn fit(&mut self, window: &Window, cx: &mut Context<Self>) {
        let metrics = look::panel_metrics(cx);
        let (open, layout, alone, active) = cx.core().read(|s| {
            let tabs = s.tabs();
            (s.settings.show_member_list, tabs.layout().clone(), s.view.alone, tabs.active_pane().id)
        });
        let size = window.bounds().size;
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let gap = split::gap(cx);
        let least = (metrics.pane_min_width, metrics.pane_min_height);
        let needed = layout.min_size(least, gap);
        let content = needed.0.max(metrics.chat_min_width);
        let panels = Panels::fit_around(content, width, &metrics, open, self.panels);
        self.panels = Some(panels);
        let docked = |place, width| if place == Placement::Docked { width } else { 0.0 };
        self.left = (docked(panels.rail, metrics.rail_width), docked(panels.sidebar, metrics.sidebar_width));
        let left = self.left.0 + self.left.1;
        let narrow = panels.sidebar == Placement::Overlay;
        self.split.room = if narrow { (0.0, 0.0) } else { (width - left, height - self.split.taken) };
        self.split.needed = content;
        // As for the panels, a small margin before they come back.
        let margin = if alone { MARGIN } else { 0.0 };
        let several = self.panes.len() > 1;
        let crowded = several && !self.split.holds((needed.0 + margin, needed.1 + margin));
        if crowded != alone {
            cx.core().view(|v| v.alone = crowded);
        }
        if !narrow && self.drawer == Some(Drawer::Channels) {
            self.drawer = None;
        }
        let several = several && !crowded;
        let beside = self.beside(panels, cx);
        let taken: f32 = beside.iter().map(|(_, width)| width).sum();
        self.right = taken;
        let whole = width - left;
        // The buttons of the window are over the end of the first line.
        let buttons = if self.has_bar(cx) { 0.0 } else { chrome::taken(window) };
        let top = if crowded { vec![active] } else { chrome::top(&layout) };
        let bare = chrome::is_bare() && !self.has_bar(cx);
        self.members.update(cx, |members, cx| members.set_first_line(bare && several, cx));
        let corner = (buttons - if several { taken } else { 0.0 }).max(0.0);
        for (id, width) in layout.widths(whole - taken, least, gap) {
            let setting = Setting {
                narrow,
                members_docked: panels.members != Placement::Overlay,
                // Alone, its header goes over what is beside it.
                width: if several { width } else { whole },
                several,
                active: id == active,
                beside: if several { Vec::new() } else { beside.clone() },
                trailing: if top.last() == Some(&id) { corner } else { 0.0 },
                moves_window: bare && top.contains(&id),
            };
            if let Some(pane) = self.pane(id) {
                pane.clone().update(cx, |pane, cx| pane.set(setting, cx));
            }
        }
    }

    /// What is docked on the right: the search, or else the members.
    fn beside(&self, panels: Panels, cx: &App) -> Vec<(AnyView, f32)> {
        if let Some(aside) = &self.aside {
            let content = self.split.needed.max(ASIDE);
            return if self.split.room.0 >= content + ASIDE { vec![(aside.view.clone(), ASIDE)] } else { Vec::new() };
        }
        let docked = panels.members == Placement::Docked && self.lists_members(cx);
        if docked { vec![(self.members.clone().into(), cx.ui().metrics().members_width)] } else { Vec::new() }
    }

    /// Without the title bar of the system, the tabs are the first line; not when something else
    /// is above them.
    fn has_bar(&self, cx: &App) -> bool {
        let narrow = self.panels.is_some_and(|p| p.sidebar != Placement::Docked);
        chrome::is_bare()
            && (self.page.is_some() || (narrow && self.strip.read(cx).is_shown()) || self.banners.read(cx).is_shown(cx))
    }

    /// With several panes the list stays as long as one of them has members: its
    /// neighbours would move under the pointer each time another pane is clicked.
    fn lists_members(&self, cx: &App) -> bool {
        cx.core().read(|s| s.laid_out().any(|pane| members::applies(s, &pane.active().location)))
    }

    pub fn toggle_drawer(&mut self, drawer: Drawer, cx: &mut Context<Self>) {
        self.drawer = (self.drawer != Some(drawer)).then_some(drawer);
        cx.notify();
    }

    /// The member list is docked when there is room, else it comes over the messages.
    pub fn toggle_members(&mut self, cx: &mut Context<Self>) {
        if self.panels.is_some_and(|p| p.members == Placement::Overlay) {
            self.toggle_drawer(Drawer::Members, cx);
        } else {
            cx.core().update_settings(|s| s.show_member_list = !s.show_member_list);
        }
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if overlay::close(window, cx) {
            return;
        }
        if self.page.is_some() {
            self.uncover(window, cx);
        } else if self.drawer.take().is_some() {
            cx.notify();
        } else if self.aside.is_some() {
            self.close_aside(window, cx);
        } else if let Some(channel) = calls::first_incoming(cx) {
            calls::decline(channel, cx);
        } else if let Some(channel) = active_channel(cx) {
            cx.core().mark_read(channel);
            self.active(cx).read(cx).messages().clone().update(cx, |m, cx| m.show_present(cx));
        }
    }

    fn side(&self, m: &Metrics, cx: &App) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(m.sidebar_width))
            .h_full()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(sidebar::Sidebar::whole(&self.sidebar, cx))
            .child(self.player.clone())
            .child(self.call.clone())
            .child(
                self.user.clone().cached(StyleRefinement::default().flex_none().w_full().h(px(user_panel::height(cx)))),
            )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_edges(cx);
        self.fit(window, cx);
        let m = *cx.ui().metrics();
        let panels = self.panels.unwrap_or(Panels {
            rail: Placement::Docked,
            sidebar: Placement::Docked,
            members: Placement::Docked,
        });
        let rail = || self.rail.clone().cached(StyleRefinement::default().flex_none().w(px(m.rail_width)).h_full());
        let this = cx.weak_entity();
        let close_drawer = move |_: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.drawer = None;
                cx.notify();
            });
        };
        let drawer = self.drawer.and_then(|drawer| match drawer {
            Drawer::Channels => {
                let rail_width = if panels.rail == Placement::Overlay { m.rail_width } else { 0.0 };
                let panel = OverlayPanel::new("drawer", px(rail_width + m.sidebar_width), true, close_drawer);
                Some(panel.when(rail_width > 0.0, |p| p.child(rail())).child(self.side(&m, cx)))
            }
            Drawer::Members => {
                let list = || self.members.clone().cached(StyleRefinement::default().size_full());
                let panel = || OverlayPanel::new("drawer", px(m.members_width), false, close_drawer);
                self.lists_members(cx).then(|| panel().child(list()))
            }
        });
        let beside = self.beside(panels, cx);
        // Without room for both, the search comes over the messages.
        let aside_over = self.aside.as_ref().filter(|_| beside.is_empty()).map(|aside| {
            let this = cx.weak_entity();
            let close = move |window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| this.close_aside(window, cx));
            };
            let width = f32::from(window.bounds().size.width);
            OverlayPanel::new("aside", px(ASIDE.min(width - 40.0)), false, close)
                .child(div().size_full().child(aside.view.clone()))
        });
        let window_content = match &self.page {
            Some(page) => div().size_full().child(page.clone()),
            None => {
                // Next to several panes; a single one has it under its header.
                let several = self.panes.len() > 1 && !cx.core().read(|s| s.view.alone);
                let beside = beside.into_iter().filter(|_| several).map(|(view, width)| {
                    let view = view.cached(StyleRefinement::default().size_full());
                    div().flex_none().w(px(width)).h_full().child(view)
                });
                let single = !several;
                let members = panels.members != Placement::Overlay && self.aside.is_none() && self.lists_members(cx);
                let hidden = members && panels.members == Placement::Hidden;
                let edges = (self.left.1 > 0.0).then(|| self.edge(Edge::Sidebar, self.left.0 + self.left.1, 0.0, cx));
                // Alone, a pane has its tabs and its header over the members.
                let under = if single { tab_height(cx) + m.header_height } else { 0.0 };
                let right = (members && !hidden).then(|| self.edge(Edge::Members, self.right, under, cx));
                div()
                    .relative()
                    .flex()
                    .size_full()
                    .when(panels.rail == Placement::Docked, |d| d.child(rail()))
                    .when(panels.sidebar == Placement::Docked, |d| d.child(self.side(&m, cx)))
                    .child(
                        div().flex().flex_col().flex_1().min_w_0().h_full().child(self.banners.clone()).child(
                            div()
                                .flex()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .child(self.measured(cx))
                                .child(div().flex_1().min_w_0().h_full().child(self.arranged(cx)))
                                .children(beside.collect::<Vec<_>>()),
                        ),
                    )
                    .children(edges)
                    .children(right)
                    .children(hidden.then(|| self.members_tab(cx)))
            }
        };
        let lists_members = self.page.is_none()
            && match self.drawer {
                Some(Drawer::Members) => true,
                _ => panels.members == Placement::Docked && self.aside.is_none(),
            };
        if !lists_members && cx.core().read(|s| s.view.members.is_some()) {
            // Nobody looks: the server can stop sending it.
            cx.core().view(|v| v.members = None);
        }
        let says_what_we_show = match (&self.page, self.drawer) {
            (Some(_), _) => false,
            (None, Some(Drawer::Channels)) => true,
            (None, _) => panels.sidebar == Placement::Docked,
        };
        let bar = self.has_bar(cx).then(chrome::bar).flatten();
        let height = if bar.is_some() { chrome::HEIGHT } else { tab_height(cx) };
        // What comes over the conversations leaves the buttons of the window alone.
        let below = |panel: AnyElement| {
            let top = if chrome::is_bare() { height } else { 0.0 };
            div().absolute().top(px(top)).left_0().right_0().bottom_0().child(panel)
        };
        let content = div()
            .key_context(keys::WINDOW)
            .track_focus(&self.focus)
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<Edge>, window, cx| {
                this.move_edge(*event.drag(cx), event.event.position.x, window, cx);
            }))
            .on_key_down(cx.listener(Self::typed))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .children(bar)
            .children((!says_what_we_show).then(|| self.strip.clone()))
            .child(div().relative().flex_1().min_h_0().w_full().child(window_content))
            .child(self.tools.clone())
            .children(drawer.filter(|_| self.page.is_none()).map(|d| below(d.into_any_element())))
            .children(aside_over.filter(|_| self.page.is_none()).map(|a| below(a.into_any_element())))
            .children(self.page.is_none().then(|| self.downloads.clone()))
            .child(self.overlays.clone())
            .child(self.incoming.clone())
            .children(chrome::buttons(height, cx));
        let content = dialogs::switcher::twice::listen(crate::voice::listen(content, window, cx));
        turbocord_ui::root(self.shortcuts(content, cx), cx)
    }
}

impl Shell {
    /// A shortcut about the conversation: it does nothing when a page or a dialog
    /// covers it.
    fn here<A: 'static>(
        &self,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &A, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        cx.listener(move |this, action, window, cx| {
            if this.page.is_none() && !overlay::is_open(cx) {
                f(this, action, window, cx);
                this.catch_up(window, cx);
            }
        })
    }

    /// A shortcut of the message field of the active pane.
    fn in_field<A: 'static>(
        &self,
        cx: &mut Context<Self>,
        f: impl Fn(&mut Composer, &A, &mut Window, &mut Context<Composer>) + 'static,
    ) -> impl Fn(&A, &mut Window, &mut App) + 'static {
        self.here(cx, move |this, action, window, cx| {
            let composer = this.active(cx).read(cx).composer().clone();
            composer.update(cx, |composer, cx| f(composer, action, window, cx));
        })
    }

    fn scroll(&self, pages: f32, cx: &mut Context<Self>) {
        self.active(cx).read(cx).messages().clone().update(cx, |m, cx| m.scroll(pages, cx));
    }

    fn shortcuts(&self, content: Div, cx: &mut Context<Self>) -> Div {
        use keys::*;
        let content = self.tabs_shortcuts(content, cx);
        let content = self.panes_shortcuts(content, cx);
        content
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.escape(window, cx)))
            .on_action(self.here(cx, |this, _: &ToggleMembers, _, cx| this.toggle_members(cx)))
            .on_action(self.here(cx, |this, _: &ScrollUp, _, cx| this.scroll(-0.9, cx)))
            .on_action(self.here(cx, |this, _: &ScrollDown, _, cx| this.scroll(0.9, cx)))
            .on_action(self.in_field(cx, |c, _: &AttachFiles, window, cx| c.browse(false, window, cx)))
            .on_action(self.in_field(cx, |c, _: &OpenEmoji, window, cx| c.pick_emoji(window, cx)))
            .on_action(self.in_field(cx, |c, _: &OpenGifs, window, cx| {
                c.express(popups::expressions::Page::Gifs, None, window, cx);
            }))
            .on_action(self.in_field(cx, |c, _: &OpenStickers, window, cx| {
                c.express(popups::expressions::Page::Stickers, None, window, cx);
            }))
            .on_action(self.here(cx, |_, _: &QuickSwitch, window, cx| dialogs::switcher::open(window, cx)))
            .on_action(self.here(cx, |_, _: &OpenPins, window, cx| {
                if let Some(channel) = active_channel(cx) {
                    popups::pins::open(channel, None, window, cx);
                }
            }))
            .on_action(self.here(cx, |_, _: &OpenSearch, window, cx| {
                if let Some(channel) = active_channel(cx) {
                    popups::search::open(channel, window, cx);
                }
            }))
            .on_action(self.here(cx, |_, _: &ToggleInbox, window, cx| popups::inbox::open(None, window, cx)))
            .on_action(|_: &ShowShortcuts, window, cx| {
                if !overlay::is_open(cx) {
                    dialogs::shortcuts::open(window, cx);
                }
            })
            // Whatever covers the conversations: a microphone does not wait.
            .on_action(|_: &ToggleMicrophone, _, cx| calls::toggle_microphone(cx))
            .on_action(|_: &AnswerCall, _, cx| match calls::first_incoming(cx) {
                Some(channel) => calls::answer(channel, cx),
                None => cx.propagate(),
            })
            .on_action(self.here(cx, |_, _: &StartCall, _, cx| {
                let private = |channel: &Key| {
                    cx.core().read(|s| {
                        s.instance(channel.instance).is_some_and(|i| i.private_channels.contains_key(&channel.id))
                    })
                };
                if let Some(channel) = active_channel(cx).filter(private) {
                    calls::start(channel, cx);
                }
            }))
            .on_action(|_: &ToggleSound, _, cx| calls::toggle_sound(cx))
            .on_action(|_: &OpenSettings, window, cx| settings::open(settings::Page::default(), window, cx))
            .on_action(|_: &Quit, _, cx| cx.quit())
            .on_action(|_: &ToggleTools, _, cx| {
                if dev::is_on(cx) {
                    dev::change(cx, |open| open.panel = !open.panel);
                }
            })
            .on_action(|_: &TogglePerformance, _, cx| {
                if dev::is_on(cx) {
                    dev::change(cx, |open| open.overlay = !open.overlay);
                }
            })
    }
}

/// Runs something on the shell, from anywhere.
pub fn with_shell(window: &mut Window, cx: &mut App, f: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)) {
    let shell = cx.shared().window.as_ref().and_then(|w| w.shell.upgrade());
    if let Some(shell) = shell {
        shell.update(cx, |shell, cx| f(shell, window, cx));
    }
}

/// The conversation of the active pane.
pub fn active_channel(cx: &App) -> Option<Key> {
    cx.core().read(|s| s.tabs().active().location.channel())
}

/// The pane where a channel is open: the active one first.
fn pane_showing(state: &State, channel: Key) -> Option<PaneId> {
    let tabs = state.tabs();
    let shows = |p: &&turbocord_core::Pane| p.active().location.channel() == Some(channel);
    Some(tabs.active_pane()).filter(shows).or_else(|| tabs.panes().iter().find(shows)).map(|p| p.id)
}

fn shell(cx: &App) -> Option<&Shell> {
    Some(cx.shared().window.as_ref()?.shell.upgrade()?.read(cx))
}

/// Runs something on the message field of a channel, from anywhere, if a pane shows
/// it: what is about a message must not reach another conversation.
pub fn with_composer_of(
    channel: Key,
    window: &mut Window,
    cx: &mut App,
    f: impl FnOnce(&mut Composer, &mut Window, &mut Context<Composer>),
) {
    let pane = cx.core().read(|s| pane_showing(s, channel));
    let pane = pane.and_then(|pane| shell(cx)?.pane(pane).cloned());
    if let Some(composer) = pane.map(|p| p.read(cx).composer().clone()) {
        composer.update(cx, |composer, cx| f(composer, window, cx));
    }
}

/// Runs something on every message field, for what does not say which one it is about.
pub fn with_composers(cx: &mut App, mut f: impl FnMut(&mut Composer, &mut Context<Composer>)) {
    let panes = shell(cx).map(|s| s.panes.clone()).unwrap_or_default();
    for (_, pane) in panes {
        pane.read(cx).composer().clone().update(cx, &mut f);
    }
}
