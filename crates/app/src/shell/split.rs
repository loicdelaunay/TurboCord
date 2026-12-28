//! The panes on the screen, and the dividers between them.

use super::{Shell, shell};
use crate::{
    i18n::{Translate, shell as t},
    keys, look, overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use turbocord_core::{Axis, Layout, MAX_PANES, Side};
use turbocord_ui::{
    UiExt,
    theme::{ColorRole, color},
};

/// Payload of a divider being moved.
#[derive(Clone)]
struct Divider {
    /// The split it is in, by the index of each part from the top.
    path: Vec<usize>,
    /// The part before it.
    index: usize,
}

#[derive(Default)]
pub struct Split {
    /// For the panes, once the members left. Nothing when only one fits.
    pub room: (f32, f32),
    /// The width under which they are too small.
    pub needed: f32,
    /// The height that banners and the tools of developers take from them.
    pub taken: f32,
    /// The divider being moved, and the sizes it gives to the parts of its split.
    moving: Option<(Divider, Vec<f32>)>,
    /// Size of each part along its axis, as it was drawn.
    sizes: Rc<RefCell<HashMap<Vec<usize>, f32>>>,
}

impl Split {
    pub fn holds(&self, size: (f32, f32)) -> bool {
        size.0 <= self.room.0 && size.1 <= self.room.1
    }
}

/// Between two panes.
pub fn gap(cx: &App) -> f32 {
    (cx.ui().metrics().gap * 0.5).max(4.0)
}

fn smallest(cx: &App) -> (f32, f32) {
    let metrics = look::panel_metrics(cx);
    (metrics.pane_min_width, metrics.pane_min_height)
}

/// Whether the window has room for these panes.
pub fn fits(layout: &Layout, cx: &App) -> bool {
    shell(cx).is_some_and(|shell| shell.fits(layout, cx))
}

/// Whether a pane can be added beside the active one, or why not.
pub fn may_split(side: Side, cx: &App) -> Result<(), SharedString> {
    shell(cx).map_or(Ok(()), |shell| shell.may_split(side, cx))
}

fn along(axis: Axis, x: Pixels, y: Pixels) -> f32 {
    if axis == Axis::Row { x.into() } else { y.into() }
}

impl Shell {
    fn fits(&self, layout: &Layout, cx: &App) -> bool {
        self.split.holds(layout.min_size(smallest(cx), gap(cx)))
    }

    fn may_split(&self, side: Side, cx: &App) -> Result<(), SharedString> {
        let after = cx.core().read(|s| {
            let mut tabs = s.tabs().clone();
            let (tab, pane) = (tabs.active().id, tabs.active_pane().id);
            tabs.split_tab(tab, pane, side, true).map(|_| tabs.layout().clone())
        });
        match after {
            None => Err(t::too_many_panes(cx.lang(), MAX_PANES).into()),
            Some(layout) if !self.fits(&layout, cx) => Err(cx.t(t::NO_ROOM)),
            Some(_) => Ok(()),
        }
    }

    /// Shows the current conversation in a second pane too.
    fn split(&self, side: Side, cx: &mut App) {
        match self.may_split(side, cx) {
            Ok(()) => cx.core().tabs(|t| {
                let (tab, pane) = (t.active().id, t.active_pane().id);
                t.split_tab(tab, pane, side, true);
            }),
            Err(why) => overlay::toast(why, cx),
        }
    }

    pub(super) fn panes_shortcuts(&self, content: Div, cx: &mut Context<Self>) -> Div {
        use keys::*;
        let toward = |side: Side, cx: &mut Context<Self>| cx.core().tabs(|t| t.focus_toward(side));
        content
            .on_action(self.here(cx, |this, _: &SplitRight, _, cx| this.split(Side::Right, cx)))
            .on_action(self.here(cx, |this, _: &SplitDown, _, cx| this.split(Side::Bottom, cx)))
            .on_action(self.here(cx, |_, _: &ClosePane, _, cx| cx.core().tabs(|t| t.close_pane(t.active_pane().id))))
            .on_action(self.here(cx, move |_, _: &FocusLeft, _, cx| toward(Side::Left, cx)))
            .on_action(self.here(cx, move |_, _: &FocusRight, _, cx| toward(Side::Right, cx)))
            .on_action(self.here(cx, move |_, _: &FocusUp, _, cx| toward(Side::Top, cx)))
            .on_action(self.here(cx, move |_, _: &FocusDown, _, cx| toward(Side::Bottom, cx)))
    }

    // ---- Drawing ----

    /// Over the place of the panes: tells how much of the window is left to them.
    pub(super) fn measured(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (this, known) = (cx.weak_entity(), self.split.taken);
        let measure = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let taken = f32::from(window.bounds().size.height - bounds.size.height).max(0.0);
            if (taken - known).abs() >= 1.0 {
                // The panes that have room are chosen before they are drawn.
                window.defer(cx, move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.split.taken = taken;
                        cx.notify();
                    });
                });
            }
        };
        canvas(measure, |_, (), _, _| ()).absolute().size_full()
    }

    /// Every pane in its place, or only the active one when there is no room.
    pub(super) fn arranged(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if !cx.has_active_drag()
            && let Some((divider, sizes)) = self.split.moving.take()
        {
            // Kept once it is let go of, wherever that is.
            cx.core().tabs(|t| t.resize(&divider.path, &sizes));
        }
        if cx.core().read(|s| s.view.alone) {
            return self.active(cx).clone().cached(StyleRefinement::default().size_full()).into_any_element();
        }
        let layout = cx.core().read(|s| s.tabs().layout().clone());
        self.place(&layout, &mut Vec::new(), cx)
    }

    fn place(&self, layout: &Layout, path: &mut Vec<usize>, cx: &mut Context<Self>) -> AnyElement {
        let split = match layout {
            Layout::Pane(id) => {
                let pane = self.pane(*id).cloned();
                let pane = pane.map(|pane| pane.cached(StyleRefinement::default().size_full()));
                return div().size_full().children(pane).into_any_element();
            }
            Layout::Split(split) => split,
        };
        let axis = split.axis;
        let moving = self.split.moving.as_ref().filter(|(divider, _)| divider.path == *path);
        let (smallest, gap) = (smallest(cx), gap(cx));
        let mut parts = Vec::new();
        for (index, part) in split.parts.iter().enumerate() {
            if let Some(before) = index.checked_sub(1) {
                let held = moving.is_some_and(|(divider, _)| divider.index == before);
                parts.push(divider(Divider { path: path.clone(), index: before }, axis, gap, held, cx));
            }
            // Shares that add up to less than one would leave some room empty.
            let share = moving.map_or(part.share * 1000.0, |(_, sizes)| sizes[index]);
            path.push(index);
            let content = self.place(&part.place, path, cx);
            let (at, sizes) = (path.clone(), self.split.sizes.clone());
            path.pop();
            let measure = canvas(
                move |bounds, _, _| {
                    sizes.borrow_mut().insert(at, along(axis, bounds.size.width, bounds.size.height));
                },
                |_, (), _, _| (),
            );
            let (width, height) = part.place.min_size(smallest, gap);
            let part = div().relative().flex_grow(share).flex_shrink_1().flex_basis(px(0.0)).overflow_hidden();
            let part = match axis {
                Axis::Row => part.h_full().min_w(px(width)),
                Axis::Column => part.w_full().min_h(px(height)),
            };
            parts.push(part.child(measure.absolute().size_full()).child(content).into_any_element());
        }
        let here = path.clone();
        let name = here.iter().map(usize::to_string).collect::<Vec<_>>().join("-");
        div()
            .id(ElementId::Name(format!("split-{name}").into()))
            .on_drag_move(cx.listener(move |this, event: &DragMoveEvent<Divider>, _, cx| {
                let divider = event.drag(cx).clone();
                if divider.path == here {
                    let from = event.event.position - event.bounds.origin;
                    this.move_divider(divider, axis, along(axis, from.x, from.y), cx);
                }
            }))
            .flex()
            .size_full()
            .when(axis == Axis::Column, |d| d.flex_col())
            .children(parts)
            .into_any_element()
    }

    /// Gives a divider the place of the pointer, `at` being from the start of its split.
    fn move_divider(&mut self, divider: Divider, axis: Axis, at: f32, cx: &mut Context<Self>) {
        let (path, index) = (&divider.path, divider.index);
        let (smallest, gap) = (smallest(cx), gap(cx));
        let found = cx.core().read(|s| {
            let mut layout = s.tabs().layout();
            for step in path {
                let Layout::Split(split) = layout else { return None };
                layout = &split.parts.get(*step)?.place;
            }
            let Layout::Split(split) = layout else { return None };
            let min = |part: &turbocord_core::Part| {
                let (width, height) = part.place.min_size(smallest, gap);
                if axis == Axis::Row { width } else { height }
            };
            Some(split.parts.iter().map(min).collect::<Vec<_>>())
        });
        let Some(smallest) = found.filter(|s| index + 1 < s.len()) else { return };
        let known = self.split.sizes.borrow();
        let size = |i: usize| {
            let place: Vec<_> = path.iter().copied().chain([i]).collect();
            known.get(&place).copied().unwrap_or_default()
        };
        let mut sizes: Vec<_> = (0..smallest.len()).map(size).collect();
        drop(known);
        let start: f32 = sizes[..index].iter().sum::<f32>() + gap * index as f32;
        let both = sizes[index] + sizes[index + 1];
        let least = smallest[index].min(both);
        let first = (at - start - gap / 2.0).clamp(least, (both - smallest[index + 1]).max(least));
        (sizes[index], sizes[index + 1]) = (first, both - first);
        self.split.moving = Some((divider, sizes));
        cx.notify();
    }

    /// Escape was pressed: the panes are as large as before.
    pub(super) fn forget_divider(&mut self) {
        self.split.moving = None;
    }
}

fn divider(divider: Divider, axis: Axis, gap: f32, held: bool, cx: &App) -> AnyElement {
    let Divider { path, index } = divider.clone();
    let name = path.iter().chain([&index]).map(usize::to_string).collect::<Vec<_>>().join("-");
    let group = SharedString::from(format!("divider-{name}"));
    let (thick, wide) = (px(gap), px(-3.0));
    let line = div().absolute().inset_0().when(held, |d| d.bg(color(ColorRole::PRIMARY)));
    // Easier to take than it looks.
    let handle = div()
        .id("handle")
        .absolute()
        .map(|d| match axis {
            Axis::Row => d.top_0().bottom_0().left(wide).right(wide).cursor(CursorStyle::ResizeLeftRight),
            Axis::Column => d.left_0().right_0().top(wide).bottom(wide).cursor(CursorStyle::ResizeUpDown),
        })
        .tooltip(turbocord_ui::base::tip(cx.t(t::DIVIDER)))
        .on_drag(divider, |_, _, _, cx| cx.new(|_| EmptyView))
        .on_click(move |event, _, cx| {
            if event.click_count() == 2 {
                cx.core().tabs(|t| t.equalize(&path, index));
            }
        });
    div()
        .group(group.clone())
        .id(ElementId::Name(group.clone()))
        .relative()
        .flex_none()
        .map(|d| match axis {
            Axis::Row => d.w(thick).h_full(),
            Axis::Column => d.h(thick).w_full(),
        })
        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
        .child(line.group_hover(group, |s| s.bg(color(ColorRole::PRIMARY))))
        .child(handle)
        .into_any_element()
}
