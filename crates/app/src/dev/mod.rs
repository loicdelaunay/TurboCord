//! What the developer mode adds. Nothing of it exists while the mode is off, and
//! nothing measures or listens unless it is on screen.

mod console;
mod inspector;
mod overlay;
mod process;
pub mod raw;

use crate::{
    bridge::follow,
    i18n::{Text, Translate, dev as t},
    interface,
    shared::AppExt,
    themes,
};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use turbocord_core::Change;
use turbocord_theme::Watcher;
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    icons::Glyph,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// Which tools are open, kept between two runs.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Open {
    pub panel: bool,
    pub overlay: bool,
    tab: Tab,
    height: f32,
}

impl Default for Open {
    fn default() -> Self {
        Self { panel: false, overlay: false, tab: Tab::Network, height: 280.0 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Tab {
    #[default]
    Network,
    Console,
}

const TABS: [(Tab, Text, Glyph); 2] =
    [(Tab::Network, t::NETWORK, Glyph::Network), (Tab::Console, t::CONSOLE, Glyph::Extension)];

pub fn is_on(cx: &App) -> bool {
    cx.core().read(|s| s.settings.developer_mode)
}

/// Opens or closes some of the tools, from a shortcut or the settings.
pub fn change(cx: &mut App, f: impl FnOnce(&mut Open)) {
    interface::update(cx, |i| f(&mut i.tools));
    let hub = cx.hub();
    hub.update(cx, |_, cx| cx.emit(Changed));
}

/// Other tools are open than before.
pub struct Changed;

impl EventEmitter<Changed> for crate::bridge::Hub {}

/// The panel at the bottom of the window, and the overlay over it.
pub struct Tools {
    open: Open,
    panel: Option<AnyView>,
    overlay: Option<Entity<overlay::Overlay>>,
    /// Themes follow their files in this mode.
    watcher: Option<Watcher>,
    _subscriptions: [Subscription; 2],
}

/// The edge that resizes the panel.
struct Edge;

impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Tools {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let hub = cx.hub();
        let mut this = Self {
            open: Open::default(),
            panel: None,
            overlay: None,
            watcher: None,
            _subscriptions: [
                follow(cx, |this, batch, cx| {
                    if batch.has(Change::Settings) {
                        this.refresh(cx);
                    }
                }),
                cx.subscribe(&hub, |this, _, _: &Changed, cx| this.refresh(cx)),
            ],
        };
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let on = is_on(cx);
        let wanted = interface::read(cx.core()).tools;
        let open = if on { wanted } else { Open::default() };
        if on != self.watcher.is_some() {
            self.watcher = if on { themes::watch(cx) } else { None };
        }
        if open == self.open {
            return;
        }
        if open.panel && (self.panel.is_none() || open.tab != self.open.tab) {
            self.panel = Some(match open.tab {
                Tab::Network => cx.new(inspector::Inspector::new).into(),
                Tab::Console => cx.new(console::Console::new).into(),
            });
        } else if !open.panel {
            self.panel = None;
        }
        if open.overlay != self.overlay.is_some() {
            self.overlay = open.overlay.then(|| cx.new(overlay::Overlay::new));
        }
        self.open = open;
        cx.notify();
    }

    fn header(&self, cx: &App) -> Div {
        let m = *cx.ui().metrics();
        let tabs = TABS.map(|(tab, label, glyph)| {
            let selected = self.open.tab == tab;
            div()
                .id(ElementId::Name(label.en.into()))
                .role(Role::Tab)
                .aria_label(cx.t(label))
                .aria_selected(selected)
                .tab_index(0)
                .flex()
                .items_center()
                .gap(px(6.0))
                .h_full()
                .px(px(10.0))
                .border_b_2()
                .border_color(if selected { color(ColorRole::PRIMARY) } else { transparent_black().into() })
                .cursor_pointer()
                .type_scale(Type::Label)
                .when(!selected, |d| d.text_color(color(ColorRole::ON_SURFACE_VARIANT)))
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
                .child(turbocord_ui::icons::icon(glyph, px(16.0)))
                .child(cx.t(label))
                .on_click(move |_, _, cx| change(cx, |open| open.tab = tab))
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(m.list_row.clamp(26.0, 36.0)))
            .px(px(m.gap))
            .children(tabs)
            .child(div().flex_1())
            .child(
                IconBtn::new("close-tools", Glyph::Close, cx.t(t::CLOSE))
                    .size(26.0)
                    .icon_size(16.0)
                    .on_click(|_, _, cx| change(cx, |open| open.panel = false)),
            )
    }
}

impl Render for Tools {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let overlay = self.overlay.clone().map(|overlay| {
            // Away from the buttons of the header and from the message field.
            let size = window.bounds().size;
            let below = if self.panel.is_some() { self.open.height } else { 0.0 };
            let corner = point(size.width - px(12.0), size.height - px(below + 12.0));
            let place = anchored().position_mode(AnchoredPositionMode::Window).anchor(Anchor::BottomRight);
            deferred(place.position(corner).child(overlay)).with_priority(1)
        });
        let limit = f32::from(window.bounds().size.height) * 0.75;
        let panel = self.panel.clone().map(|panel| {
            let edge = div()
                .id("edge")
                .absolute()
                .top(px(-3.0))
                .left_0()
                .w_full()
                .h(px(6.0))
                .cursor_row_resize()
                .on_drag(Edge, |_, _, _, cx| cx.new(|_| Edge))
                .on_drag_move(cx.listener(|_, e: &DragMoveEvent<Edge>, window, cx| {
                    let height = f32::from(window.bounds().size.height - e.event.position.y);
                    let most = f32::from(window.bounds().size.height) * 0.75;
                    change(cx, |open| open.height = height.clamp(120.0, most.max(120.0)));
                }));
            div()
                .relative()
                .flex()
                .flex_col()
                .w_full()
                .h(px(self.open.height.min(limit.max(120.0))))
                .border_t_1()
                .border_color(color(ColorRole::OUTLINE_VARIANT))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .child(self.header(cx))
                .child(div().flex_1().min_h_0().w_full().child(panel))
                .child(edge)
        });
        div().flex_none().w_full().children(panel).children(overlay)
    }
}
