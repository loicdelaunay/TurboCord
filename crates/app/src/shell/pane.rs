//! A pane: its tabs, its header, and what the tab on screen leads to. Several of
//! them share the window, each on the server of its own conversation.

use super::{
    drag::{DraggedPlace, Held, Zone, landing_mark, zone},
    header::Header,
    tabs::TabBar,
};
use crate::{
    bridge::follow,
    calls::VoicePage,
    chat::{Composer, Desk, Messages},
    pages::{Forum, Friends, Requests, requests},
    plugins,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Key, Location, PaneId, State, TabId};
use turbocord_plugin_host::Target;
use turbocord_ui::{
    UiExt,
    tabs::DraggedTab,
    theme::{ColorRole, color},
};

/// What fills a pane, by kind of place.
enum Center {
    Friends(Entity<Friends>),
    Requests(Entity<Requests>),
    /// The list of messages and the message field.
    Chat,
    Forum(Entity<Forum>),
    Voice(Entity<VoicePage>),
    /// A guild without channels, or a place that is gone.
    Nothing,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Friends,
    Requests,
    Chat,
    Forum(Key),
    Voice(Key),
    Nothing,
}

fn kind(state: &State, location: &Location) -> Kind {
    let key = match location {
        Location::Friends => return Kind::Friends,
        page if page.is_requests() => return Kind::Requests,
        Location::Channel(key) => *key,
        _ => return Kind::Nothing,
    };
    match state.channel(key).map(|c| c.kind) {
        Some(kind) if kind.is_forum() => Kind::Forum(key),
        Some(kind) if kind.is_voice() => Kind::Voice(key),
        None if state.is_gone(key) => Kind::Nothing,
        // Not received yet: most are text channels.
        None => Kind::Chat,
        Some(kind) if kind.has_messages() => Kind::Chat,
        Some(_) => Kind::Nothing,
    }
}

/// What the shell decides for a pane.
#[derive(Clone, Default, PartialEq)]
pub struct Setting {
    /// Without a docked sidebar, a button opens it.
    pub narrow: bool,
    pub members_docked: bool,
    pub width: f32,
    /// One of several, and the one in use.
    pub several: bool,
    pub active: bool,
    /// Docked on its right, under the header: only next to a single pane.
    pub beside: Vec<(AnyView, f32)>,
    /// At the end of its tabs, under the buttons of the window.
    pub trailing: f32,
    /// Its tabs take the place of a title bar.
    pub moves_window: bool,
}

pub struct Pane {
    id: PaneId,
    tabs: Entity<TabBar>,
    header: Entity<Header>,
    messages: Entity<Messages>,
    composer: Entity<Composer>,
    center: Center,
    /// The call of the conversation on screen, above its messages.
    call: Option<Entity<VoicePage>>,
    /// The messages of a voice channel are beside its people.
    voice_chat: bool,
    /// Whether the conversation on screen waits for our answer.
    request: bool,
    location: Location,
    setting: Setting,
    /// Where what is being dragged over it would go.
    landing: Option<Zone>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

impl Pane {
    pub fn new(id: PaneId, desk: &Desk, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let messages = cx.new(|cx| Messages::new(id, desk.clone(), window, cx));
        let composer = cx.new(|cx| Composer::new(id, desk.clone(), messages.clone(), window, cx));
        let focus = cx.focus_handle();
        let subscriptions = [
            plugins::shown::follow(
                cx,
                |this: &Self, t| matches!(t, Target::Composer(c) if this.location.channel() == Some(*c)),
            ),
            // Reached with the keyboard: a click says it before, see below.
            cx.on_focus_in(&focus, window, |this, _, cx| this.activate(cx)),
            follow(cx, |this: &mut Self, batch, cx| {
                if batch.any(|c| matches!(c, Change::Call | Change::PrivateChannels)) {
                    this.follow_call(cx);
                    this.follow_request(cx);
                }
            }),
        ];
        let mut this = Self {
            id,
            tabs: cx.new(|cx| TabBar::new(id, cx)),
            header: cx.new(|cx| Header::new(id, cx)),
            messages,
            composer,
            center: Center::Nothing,
            call: None,
            voice_chat: false,
            request: false,
            location: Location::default(),
            setting: Setting::default(),
            landing: None,
            focus,
            _subscriptions: subscriptions,
        };
        this.relocate(window, cx);
        this
    }

    /// It fills the place given to it, as it was last painted unless it changed.
    pub fn whole(this: &Entity<Self>, cx: &App) -> AnyElement {
        // GPUI draws all of a cached view again as soon as one of its parts has changed. People
        // talk all the time: the page of a call keeps its tiles instead.
        let pane = this.read(cx);
        if matches!(pane.center, Center::Voice(_)) || pane.call.is_some() {
            return this.clone().into_any_element();
        }
        this.clone().cached(StyleRefinement::default().size_full()).into_any_element()
    }

    pub fn messages(&self) -> &Entity<Messages> {
        &self.messages
    }

    pub fn composer(&self) -> &Entity<Composer> {
        &self.composer
    }

    #[cfg(test)]
    pub fn voice(&self) -> Option<&Entity<VoicePage>> {
        if let Center::Voice(page) = &self.center { Some(page) } else { self.call.as_ref() }
    }

    pub fn is_chat(&self) -> bool {
        matches!(self.center, Center::Chat) || (self.voice_chat && matches!(self.center, Center::Voice(_)))
    }

    /// Whether the keyboard is somewhere in it.
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    pub fn focus_content(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_chat() {
            self.composer.update(cx, |c, cx| c.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
    }

    /// Everything else in the window follows the active pane.
    fn activate(&self, cx: &App) {
        if cx.core().read(|s| s.tabs().active_pane().id) != self.id {
            cx.core().tabs(|t| t.focus(self.id));
        }
    }

    /// Everything else has left: the message field takes its conversation.
    pub fn arrive(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_chat() {
            self.composer.update(cx, |c, cx| c.arrive(window, cx));
        }
    }

    /// First, every pane gives up the conversation that left it: another one may be
    /// about to show it, with what was being written.
    pub fn leave(&self, cx: &mut Context<Self>) {
        self.messages.update(cx, |m, cx| m.leave(cx));
        self.composer.update(cx, |c, cx| c.leave(cx));
    }

    /// Then it follows its tab.
    pub fn relocate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.id;
        let found = cx.core().read(|s| {
            let location = s.tabs().pane(pane)?.active().location.clone();
            let kind = kind(s, &location);
            Some((location, kind))
        });
        let Some((location, wanted)) = found else { return };
        self.messages.update(cx, |m, cx| m.relocate(cx));
        let same = match (&self.center, wanted) {
            (Center::Friends(_), Kind::Friends) | (Center::Chat, Kind::Chat) | (Center::Nothing, Kind::Nothing) => true,
            (Center::Requests(_), Kind::Requests) => true,
            (Center::Forum(page), Kind::Forum(key)) => page.read(cx).channel() == key,
            (Center::Voice(page), Kind::Voice(key)) => page.read(cx).channel() == key,
            _ => false,
        };
        if !same {
            self.center = match wanted {
                Kind::Friends => Center::Friends(cx.new(|cx| Friends::new(window, cx))),
                Kind::Requests => Center::Requests(cx.new(Requests::new)),
                Kind::Chat => Center::Chat,
                Kind::Forum(key) => Center::Forum(cx.new(|cx| Forum::new(key, window, cx))),
                Kind::Voice(key) => Center::Voice(cx.new(|cx| VoicePage::new(key, cx))),
                Kind::Nothing => Center::Nothing,
            };
        }
        let voice_chat = crate::look::sizes(cx).voice_chat;
        if !same || self.location != location || self.voice_chat != voice_chat {
            self.location = location;
            self.voice_chat = voice_chat;
            self.header.update(cx, |_, cx| cx.notify());
            cx.notify();
        }
        self.follow_call(cx);
        self.follow_request(cx);
    }

    fn follow_request(&mut self, cx: &mut Context<Self>) {
        let now = self.location.channel().is_some_and(|channel| requests::is_one(channel, cx));
        if self.request != now {
            self.request = now;
            cx.notify();
        }
    }

    /// The call of a private conversation is above its messages for as long as it lasts, whether we
    /// are in it or not.
    fn follow_call(&mut self, cx: &mut Context<Self>) {
        let wanted = self.location.channel().filter(|_| self.is_chat()).filter(|channel| {
            cx.core().read(|s| {
                let ours = s.call.as_ref().is_some_and(|call| call.channel == *channel && call.guild.is_none());
                ours || s.private_call(*channel).is_some_and(|call| !call.people.is_empty())
            })
        });
        if wanted != self.call.as_ref().map(|page| page.read(cx).channel()) {
            self.call = wanted.map(|channel| cx.new(|cx| VoicePage::new(channel, cx)));
            cx.notify();
        }
    }

    pub fn set(&mut self, setting: Setting, cx: &mut Context<Self>) {
        if self.setting == setting {
            return;
        }
        let Setting { narrow, members_docked, width, several, active, trailing, moves_window, .. } = setting;
        self.header.update(cx, |h, cx| h.set_layout(narrow, members_docked, width, cx));
        self.tabs.update(cx, |t, cx| t.arrange(several && !active, trailing, moves_window, cx));
        self.setting = setting;
        cx.notify();
    }

    // ---- Dropping ----

    fn dragged_over<T: 'static>(
        &mut self,
        event: &DragMoveEvent<T>,
        held: Option<Held>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let at = event.event.position;
        let beside: f32 = self.setting.beside.iter().map(|(_, width)| width).sum();
        let bounds = event.bounds;
        let shown = bounds.size.width - px(beside);
        let landing = held.filter(|_| bounds.contains(&at)).and_then(|held| {
            let from = at - bounds.origin;
            // Over the members, it is about their side.
            let wanted = zone((from.x / shown).min(1.0), from.y / bounds.size.height);
            held.landing(self.id, wanted, copies(window, cx), cx)
        });
        if self.landing != landing {
            self.landing = landing;
            cx.notify();
        }
    }

    fn dropped(&mut self, held: Held, window: &Window, cx: &mut Context<Self>) {
        if let Some(zone) = self.landing.take() {
            let (pane, copy) = (self.id, copies(window, cx));
            cx.core().tabs(|t| held.land(t, pane, zone, copy));
            cx.notify();
        }
    }

    /// Over what the pane shows: it says where things go, and takes them.
    fn target(&self, zone: Zone, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let beside: f32 = self.setting.beside.iter().map(|(_, width)| width).sum();
        div()
            .id("landing")
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .child(div().absolute().top_0().bottom_0().left_0().right(px(beside)).child(landing_mark(zone, cx)))
            .on_drop(cx.listener(|this, tab: &DraggedTab, window, cx| {
                this.dropped(Held::Tab(TabId(tab.key())), window, cx);
            }))
            .on_drop(cx.listener(|this, dragged: &DraggedPlace, window, cx| {
                if let Some(place) = dragged.place.clone() {
                    this.dropped(Held::Place(place), window, cx);
                }
            }))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| this.attach(files, window, cx)))
    }

    /// Files of the system join the message being written here.
    fn attach(&mut self, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.landing = None;
        self.activate(cx);
        self.composer.update(cx, |c, cx| {
            c.attach(files.paths(), cx);
            c.focus(window, cx);
        });
        cx.notify();
    }

    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.center {
            Center::Friends(page) => page.clone().cached(StyleRefinement::default().size_full()).into_any_element(),
            Center::Requests(page) => page.clone().cached(StyleRefinement::default().size_full()).into_any_element(),
            Center::Forum(page) => page.clone().cached(StyleRefinement::default().size_full()).into_any_element(),
            Center::Voice(page) if !self.voice_chat => page.clone().into_any_element(),
            Center::Voice(page) => {
                // The people above the messages where both do not fit side by side.
                let wide = self.setting.width >= 720.0 * cx.ui().metrics().text_scale;
                let people = div().min_w_0().min_h_0().child(page.clone());
                let messages = div()
                    .debug_selector(|| "voice-chat".into())
                    .flex_none()
                    .bg(color(ColorRole::SURFACE))
                    .border_color(color(ColorRole::OUTLINE_VARIANT))
                    .child(self.conversation(None, cx));
                let place = div().flex().size_full();
                match wide {
                    true => place
                        .child(people.flex_1().h_full())
                        .child(messages.w(relative(0.4)).min_w(px(320.0)).max_w(px(520.0)).h_full().border_l_1()),
                    false => place
                        .flex_col()
                        .child(people.w_full().h(relative(0.38)).flex_none())
                        .child(messages.w_full().flex_1().min_h_0().border_t_1()),
                }
                .into_any_element()
            }
            Center::Nothing => crate::pages::nothing(cx).into_any_element(),
            Center::Chat => {
                // The messages keep the larger part, the people enough to be recognised.
                let call = self.call.as_ref().map(|page| {
                    div()
                        .debug_selector(|| "call-area".into())
                        .flex_none()
                        .w_full()
                        // A shared screen is there to be read.
                        .map(|d| match page.read(cx).is_watching() {
                            true => d.h(relative(0.62)),
                            false => d.h(relative(0.42)).max_h(px(460.0)),
                        })
                        .min_h(px(cx.ui().metrics().touch_target * 4.0))
                        .overflow_hidden()
                        .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
                        .child(page.clone())
                });
                self.conversation(call, cx)
            }
        }
    }

    /// The messages, and the field to write one. `call` is above them.
    fn conversation(&self, call: Option<Div>, cx: &mut Context<Self>) -> AnyElement {
        // Views are only cached with a known size: the field tells its own.
        let height = self.composer.read(cx).height();
        div()
            .id("chat")
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                // A menu or a dialog is in front of the field.
                let here = event.bounds.contains(&event.event.position) && !crate::overlay::is_open(cx);
                let landing = here.then_some(Zone::Whole);
                if this.landing != landing {
                    this.landing = landing;
                    cx.notify();
                }
            }))
            // Dropped before the mark could be drawn.
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| this.attach(files, window, cx)))
            .flex()
            .flex_col()
            .size_full()
            .children(call)
            .child(self.messages.clone().cached(StyleRefinement::default().flex_1().min_h_0().w_full()))
            .children(self.location.channel().filter(|_| self.request).map(|c| requests::bar(c, cx)))
            .child(self.composer.clone().cached(StyleRefinement::default().flex_none().w_full().h(height)))
            .children(self.location.channel().and_then(|c| plugins::shown::under_composer(c, cx)))
            .into_any_element()
    }
}

/// Whether a tab is copied rather than moved, as in editors.
pub fn copies(window: &Window, cx: &App) -> bool {
    window.modifiers().secondary(cx)
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            // Dropped elsewhere, or given up.
            self.landing = None;
        }
        let m = *cx.ui().metrics();
        let row = |height: f32| StyleRefinement::default().flex_none().w_full().h(px(height));
        let mark = (self.setting.several && self.setting.active).then(|| {
            let line = div().absolute().top_0().left(px(m.gap)).right(px(m.gap)).h(px(2.0));
            line.rounded_full().bg(color(ColorRole::PRIMARY))
        });
        let beside = self.setting.beside.iter().map(|(view, width)| {
            div().flex_none().w(px(*width)).h_full().child(view.clone().cached(StyleRefinement::default().size_full()))
        });
        let beside: Vec<_> = beside.collect();
        let content = self.content(cx);
        let target = self.landing.map(|zone| self.target(zone, cx));
        div()
            .id("pane")
            .track_focus(&self.focus)
            // Before the click itself: whatever it does is about this pane.
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.activate(cx)))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(color(ColorRole::SURFACE))
            .child(self.tabs.clone().cached(row(turbocord_ui::tabs::tab_height(cx))))
            .children(mark)
            .child(
                div()
                    .id("place")
                    .on_drag_move(cx.listener(|this, event: &DragMoveEvent<DraggedTab>, window, cx| {
                        let held = Held::Tab(TabId(event.drag(cx).key()));
                        this.dragged_over(event, Some(held), window, cx);
                    }))
                    .on_drag_move(cx.listener(|this, event: &DragMoveEvent<DraggedPlace>, window, cx| {
                        let held = event.drag(cx).place.clone().map(Held::Place);
                        this.dragged_over(event, held, window, cx);
                    }))
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.header.clone().cached(row(m.header_height)))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .child(div().flex_1().min_w_0().h_full().child(content))
                            .children(beside),
                    )
                    .children(target),
            )
    }
}
