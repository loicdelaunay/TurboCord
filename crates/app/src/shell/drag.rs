//! Dragging tabs and conversations: what is held, and where it would land.

use super::with_shell;
use crate::shared::AppExt;
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, Location, PaneId, Side, TabId, Tabs};
use turbocord_ui::{
    UiExt,
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// Payload of a line of the sidebar being dragged.
#[derive(Clone)]
pub struct DraggedPlace {
    /// What to open where it is dropped. A category cannot be opened.
    pub place: Option<Location>,
    /// The channel to move among the others, for who may.
    pub moved: Option<Key>,
    pub name: SharedString,
    pub glyph: Glyph,
}

impl Render for DraggedPlace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        div()
            .flex()
            .items_center()
            .gap(px(m.gap))
            .h(px(m.channel_row))
            .px(px(m.gap * 1.5))
            .rounded(cx.ui().radius(m.channel_row / 2.0))
            .shadow_lg()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .text_color(color(ColorRole::ON_SURFACE))
            .font_family(cx.ui().font_family())
            .type_scale(Type::Body)
            .child(icon(self.glyph, px(m.icon_small)))
            .child(self.name.clone())
    }
}

/// What a pane or a strip of tabs receives.
#[derive(Clone, Debug)]
pub enum Held {
    Tab(TabId),
    Place(Location),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone {
    /// In a tab of the pane.
    Whole,
    /// In a pane of its own, in that half of this one.
    Half(Side),
}

/// `x` and `y` go from 0 to 1 over the pane: the nearest edge, or the middle.
pub fn zone(x: f32, y: f32) -> Zone {
    const EDGE: f32 = 0.25;
    let edges = [(x, Side::Left), (1.0 - x, Side::Right), (y, Side::Top), (1.0 - y, Side::Bottom)];
    let (distance, side) = edges.into_iter().fold((f32::MAX, Side::Left), |a, b| if b.0 < a.0 { b } else { a });
    if distance < EDGE { Zone::Half(side) } else { Zone::Whole }
}

impl Held {
    /// Puts it in a pane, a copy of it for a tab when `copy`. Tells whether it could.
    pub fn land(&self, tabs: &mut Tabs, pane: PaneId, zone: Zone, copy: bool) -> bool {
        match (self, zone) {
            (Self::Tab(id), Zone::Whole) if !copy && tabs.pane_of(*id) == Some(pane) => {
                let shown = tabs.pane(pane).is_some_and(|p| p.active().id == *id);
                tabs.activate(*id);
                !shown
            }
            (Self::Tab(id), Zone::Whole) => tabs.move_tab(*id, pane, usize::MAX, copy).is_some(),
            (Self::Tab(id), Zone::Half(side)) => tabs.split_tab(*id, pane, side, copy).is_some(),
            (Self::Place(place), Zone::Whole) => tabs.open_in(pane, usize::MAX, place.clone()).is_some(),
            (Self::Place(place), Zone::Half(side)) => tabs.open_split(pane, side, place.clone()).is_some(),
        }
    }

    /// Where it would really go: a half that has no room for a pane gives way to the
    /// whole, and what changes nothing is not offered.
    pub fn landing(&self, pane: PaneId, zone: Zone, copy: bool, cx: &App) -> Option<Zone> {
        let tabs = cx.core().read(|s| s.tabs().clone());
        let possible = |zone: &Zone| {
            let mut after = tabs.clone();
            let lands = self.land(&mut after, pane, *zone, copy);
            lands && (after.layout() == tabs.layout() || super::fits(after.layout(), cx))
        };
        [zone, Zone::Whole].into_iter().find(possible)
    }

    /// Puts it before a tab of a strip, or after the last one.
    pub fn insert(&self, pane: PaneId, index: usize, copy: bool, cx: &App) {
        cx.core().tabs(|t| match self {
            Self::Tab(id) => _ = t.move_tab(*id, pane, index, copy),
            Self::Place(place) => _ = t.open_in(pane, index, place.clone()),
        });
    }
}

/// The part of a pane where something would land, over what it shows.
pub fn landing_mark(zone: Zone, cx: &App) -> Div {
    let half = |d: Div| match zone {
        Zone::Whole => d.inset_0(),
        Zone::Half(Side::Left) => d.top_0().bottom_0().left_0().w_1_2(),
        Zone::Half(Side::Right) => d.top_0().bottom_0().right_0().w_1_2(),
        Zone::Half(Side::Top) => d.left_0().right_0().top_0().h_1_2(),
        Zone::Half(Side::Bottom) => d.left_0().right_0().bottom_0().h_1_2(),
    };
    div().absolute().map(half).p(px(4.0)).child(
        div()
            .size_full()
            .rounded(cx.ui().radius(12.0))
            .border_1()
            .border_color(color(ColorRole::PRIMARY))
            .bg(tint(ColorRole::PRIMARY, 0.16)),
    )
}

/// Escape gives up what is being dragged, wherever the keyboard is.
pub fn cancel_with_escape(cx: &mut App) -> Subscription {
    cx.intercept_keystrokes(|event, window, cx| {
        if event.keystroke.key == "escape" && cx.has_active_drag() {
            with_shell(window, cx, |shell, window, cx| {
                shell.forget_divider();
                shell.forget_edge(window, cx);
            });
            cx.stop_active_drag(window);
            cx.stop_propagation();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{Held, Location, Side, Tabs, Zone, zone};

    #[test]
    fn the_nearest_edge_or_the_middle() {
        for (x, y, expected) in [
            (0.5, 0.5, Zone::Whole),
            (0.3, 0.7, Zone::Whole),
            (0.1, 0.5, Zone::Half(Side::Left)),
            (0.9, 0.2, Zone::Half(Side::Right)),
            (0.2, 0.1, Zone::Half(Side::Top)),
            (0.8, 0.95, Zone::Half(Side::Bottom)),
        ] {
            assert_eq!(zone(x, y), expected, "{x} {y}");
        }
    }

    #[test]
    fn landing_changes_something_or_is_refused() {
        let mut tabs = Tabs::default();
        let (pane, alone) = (tabs.active_pane().id, tabs.active().id);
        let tab = Held::Tab(alone);
        assert!(!tab.land(&mut tabs, pane, Zone::Whole, false), "it is there already");
        assert!(!tab.land(&mut tabs, pane, Zone::Half(Side::Left), false), "nothing would remain here");
        assert!(tab.land(&mut tabs, pane, Zone::Half(Side::Left), true));
        assert_eq!(tabs.panes().len(), 2);
        let copied = tabs.active_pane().id;
        assert!(tab.land(&mut tabs, copied, Zone::Whole, false));
        assert_eq!((tabs.panes().len(), tabs.list().len()), (1, 2));
        assert!(Held::Place(Location::Friends).land(&mut tabs, copied, Zone::Half(Side::Top), false));
        assert_eq!(tabs.layout().panes()[0], tabs.active_pane().id);
        tabs.activate(alone);
        let other = tabs.list()[0].id;
        assert_ne!(other, alone);
        let pane = tabs.active_pane().id;
        assert!(Held::Tab(other).land(&mut tabs, pane, Zone::Whole, false), "it comes in front");
    }
}
