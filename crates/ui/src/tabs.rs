//! The strip of open channels, one in each pane.

use crate::base::{IconBtn, OnClick, OnKey, StatesExt, count_badge};
use crate::icons::{Glyph, icon};
use crate::media::{Picture, Source};
use crate::strings::Label;
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, tint};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::tokens::state;
use std::rc::Rc;

/// One open channel.
#[derive(Clone, Debug)]
pub struct Tab {
    pub key: u64,
    pub title: SharedString,
    /// Where the channel is: guild, or instance. Shown in the tooltip.
    pub origin: Option<SharedString>,
    pub icon: Glyph,
    /// Takes the place of the glyph: the guild's icon or someone's avatar.
    pub image: Option<Source>,
    pub pinned: bool,
    pub unread: bool,
    pub mentions: u32,
}

impl Tab {
    pub fn new(key: u64, title: impl Into<SharedString>, icon: Glyph) -> Self {
        Self { key, title: title.into(), origin: None, icon, image: None, pinned: false, unread: false, mentions: 0 }
    }
}

/// Payload of a tab being dragged, for whatever takes it.
#[derive(Clone)]
pub struct DraggedTab(Tab);

impl DraggedTab {
    pub fn key(&self) -> u64 {
        self.0.key
    }
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::base::floating(cx.ui().radius(12.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(28.0))
            .px(px(10.0))
            .type_scale(Type::Small)
            .child(icon(self.0.icon, px(14.0)))
            .child(self.0.title.clone())
    }
}

type OnTabMenu = Rc<dyn Fn(u64, Point<Pixels>, &mut Window, &mut App)>;
/// Makes a zone take one kind of payload, dropped before the tab of an index. The
/// line that shows it is on the right of the zone when the last one is set.
type Taker = Rc<dyn Fn(Div, usize, bool) -> Div>;

/// Scrollable strip of tabs. The application owns the order, the selection and
/// what the overflow menu contains.
#[derive(IntoElement)]
pub struct TabStrip {
    id: ElementId,
    tabs: Vec<Tab>,
    selected: Option<u64>,
    /// In a pane that is not the active one.
    quiet: bool,
    scroll: ScrollHandle,
    on_select: Option<OnKey>,
    on_close: Option<OnKey>,
    on_menu: Option<OnTabMenu>,
    takers: Vec<Taker>,
    on_new: Option<OnClick>,
    on_overflow: Option<OnClick>,
    moves_window: bool,
}

impl TabStrip {
    /// `scroll` must be kept by the caller from one frame to the next.
    pub fn new(id: impl Into<ElementId>, tabs: Vec<Tab>, selected: Option<u64>, scroll: &ScrollHandle) -> Self {
        Self {
            id: id.into(),
            tabs,
            selected,
            quiet: false,
            moves_window: false,
            scroll: scroll.clone(),
            on_select: None,
            on_close: None,
            on_menu: None,
            takers: Vec::new(),
            on_new: None,
            on_overflow: None,
        }
    }

    pub fn on_select(mut self, f: impl Fn(u64, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }

    /// The close button, or a middle click.
    pub fn on_close(mut self, f: impl Fn(u64, &mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }

    /// A right click on a tab, with its position in the window.
    pub fn on_menu(mut self, f: impl Fn(u64, Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.on_menu = Some(Rc::new(f));
        self
    }

    /// The strip of a pane that is not the one in use: its tab stands out less.
    pub fn quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    /// Something was dropped between two tabs, before the one that has this index or
    /// after the last one. Tabs can be dragged once they are taken here, as
    /// [`DraggedTab`]. `wanted` leaves out what has no place here.
    pub fn on_drop<T: 'static>(
        mut self,
        wanted: impl Fn(&T) -> bool + 'static,
        f: impl Fn(&T, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        let (wanted, f) = (Rc::new(wanted), Rc::new(f));
        self.takers.push(Rc::new(move |zone, index, after| {
            let (shown, taken, f) = (wanted.clone(), wanted.clone(), f.clone());
            zone.drag_over::<T>(move |style, dragged, _, _| {
                if !shown(dragged) {
                    return style;
                }
                let style = style.border_color(color(ColorRole::PRIMARY));
                if after { style.border_r_2() } else { style.border_l_2() }
            })
            .on_drop::<T>(move |dragged, window, cx| {
                if taken(dragged) {
                    f(dragged, index, window, cx);
                }
            })
        }));
        self
    }

    fn zone(&self, index: usize, after: bool) -> Div {
        self.takers.iter().fold(div(), |zone, taker| taker(zone, index, after))
    }

    /// The empty part of the strip moves the window, in place of a title bar.
    pub fn moves_window(mut self, moves: bool) -> Self {
        self.moves_window = moves;
        self
    }

    pub fn on_new(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_new = Some(Box::new(f));
        self
    }

    /// Shows a button meant to open the list of all tabs.
    pub fn on_overflow(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_overflow = Some(Box::new(f));
        self
    }

    fn tab(&self, index: usize, cx: &App) -> AnyElement {
        let m = *cx.ui().metrics();
        let tab = &self.tabs[index];
        let key = tab.key;
        let selected = self.selected == Some(key);
        let height = tab_height(cx) - 6.0;
        let radius = cx.ui().radius(height * 0.4);
        let icon_size = m.icon_small.min(height - 6.0);
        let (container, content) = if selected && self.quiet {
            (Some(ColorRole::SURFACE_CONTAINER_HIGH), ColorRole::ON_SURFACE)
        } else if selected {
            (Some(ColorRole::SECONDARY_CONTAINER), ColorRole::ON_SECONDARY_CONTAINER)
        } else {
            (None, if tab.unread { ColorRole::ON_SURFACE } else { ColorRole::ON_SURFACE_VARIANT })
        };
        let group = SharedString::from("tab");
        let leading = match &tab.image {
            Some(image) => Picture::square("image", image.clone(), icon_size)
                .radius(cx.ui().radius(icon_size * 0.3))
                .into_any_element(),
            None => icon(tab.icon, px(icon_size)).into_any_element(),
        };
        // A dot on the icon: it does not move the title when a message arrives.
        let dot = (tab.unread && tab.mentions == 0 && !selected).then(|| {
            div().absolute().top(px(-1.0)).right(px(-2.0)).size(px(6.0)).rounded_full().bg(color(ColorRole::PRIMARY))
        });
        let close = self.on_close.clone().filter(|_| !tab.pinned).map(|on_close| {
            let size = icon_size + 2.0;
            div()
                .id("close")
                .role(Role::Button)
                .aria_label(cx.tr(Label::CloseTab))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(size))
                .rounded_full()
                .when(!selected, |d| d.invisible().group_hover(group.clone(), |s| s.visible()))
                .hover(|s| s.bg(tint(content, state::PRESS)))
                .tip(cx.tr(Label::CloseTab))
                .child(icon(Glyph::Close, px(size - 4.0)))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_close(key, window, cx);
                })
        });
        let title = (!tab.pinned).then(|| div().truncate().child(tab.title.clone()));
        let mut tooltip = tab.title.to_string();
        if tab.pinned {
            tooltip = format!("{tooltip} · {}", cx.tr(Label::PinnedTab));
        }
        let surface = div()
            .id(("tab", key))
            .group(group)
            .role(Role::Tab)
            .aria_label(tab.title.clone())
            .aria_selected(selected)
            .tab_index(0)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .h(px(height))
            .when(!tab.pinned, |d| d.min_w(px(96.0)).max_w(px(200.0)))
            .px(px(if tab.pinned { 8.0 } else { 10.0 }))
            .rounded(radius)
            .when_some(container, |d, c| d.bg(color(c)))
            .text_color(color(content))
            .type_scale(Type::Small)
            .when(selected || tab.unread, |d| d.font_weight(FontWeight::MEDIUM))
            .states(container, content)
            .tooltip(crate::base::tip_with(tooltip, tab.origin.clone()))
            .child(div().relative().flex_none().child(leading).children(dot))
            .children(title.map(|t| div().flex().flex_1().min_w_0().child(t)))
            .when(tab.mentions > 0, |d| d.child(count_badge(tab.mentions, cx)))
            .children(close)
            .when_some(self.on_select.clone(), |d, f| d.on_click(move |_, window, cx| f(key, window, cx)))
            .when_some(self.on_close.clone(), |d, f| {
                d.on_aux_click(move |e, window, cx| {
                    if e.is_middle_click() {
                        f(key, window, cx);
                    }
                })
            })
            .when_some(self.on_menu.clone(), |d, f| {
                d.on_mouse_down(MouseButton::Right, move |e, window, cx| f(key, e.position, window, cx))
            });
        if self.takers.is_empty() {
            return surface.into_any_element();
        }
        let half = |after: bool| {
            let zone = self.zone(index + usize::from(after), after).absolute().top_0().h_full().w_1_2();
            if after { zone.right(px(-2.0)) } else { zone.left(px(-2.0)) }
        };
        surface
            .on_drag(DraggedTab(tab.clone()), |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .child(half(false))
            .child(half(true))
            .into_any_element()
    }
}

/// Height of the strip in the current density.
pub fn tab_height(cx: &App) -> f32 {
    let m = cx.ui().metrics();
    (m.header_height * 0.8).max(m.tabs_min_height)
}

impl RenderOnce for TabStrip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let height = tab_height(cx);
        let button = height - 6.0;
        let tabs: Vec<_> = (0..self.tabs.len()).map(|i| self.tab(i, cx)).collect();
        // All the way to the end of the strip, the button of a new tab included.
        let moves = self.moves_window;
        let rest = self.zone(self.tabs.len(), false).flex().flex_1().items_center().h_full().when(moves, |d| {
            // Always something to take the window by, however many tabs there are.
            d.min_w(px(96.0)).window_control_area(WindowControlArea::Drag)
        });
        let new = self.on_new.map(|f| {
            let new = IconBtn::new("new", Glyph::Add, cx.tr(Label::NewTab)).size(button).on_click(f);
            div().flex_none().when(moves, |d| d.occlude()).child(new)
        });
        let overflow = self
            .on_overflow
            .map(|f| IconBtn::new("all", Glyph::ChevronDown, cx.tr(Label::AllTabs)).size(button).on_click(f));
        div()
            .id(self.id)
            .role(Role::TabList)
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(height))
            .px(px(4.0))
            .gap(px(4.0))
            .child(
                div()
                    .id("scroll")
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.scroll)
                    .children(tabs),
            )
            .child(rest.children(new))
            .children(overflow)
    }
}
