//! The edges of the panels, which can be moved with the mouse.

use super::Shell;
use crate::{
    i18n::{Translate, shell as t},
    interface,
    look::{self, Sizes},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_ui::{
    UiExt,
    icons::{Glyph, icon},
    theme::{ColorRole, color},
};

/// Payload of an edge being moved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Edge {
    Sidebar,
    Members,
}

/// What it was before, in case Escape is pressed.
pub(super) struct Moving {
    sizes: Sizes,
    members: bool,
}

const SIDEBAR: (f32, f32) = (180.0, 480.0);
const MEMBERS: (f32, f32) = (170.0, 480.0);
/// Narrower than this, the members are reduced to their avatars, then hidden.
const FACES: f32 = 120.0;
const HIDDEN: f32 = 28.0;
const HANDLE: f32 = 7.0;

/// The list of members for a width, without the zoom.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Members {
    Hidden,
    Faces,
    Full(f32),
}

fn members_at(width: f32, room: f32) -> Members {
    match width {
        w if w < HIDDEN => Members::Hidden,
        w if w < FACES || room < MEMBERS.0 => Members::Faces,
        w => Members::Full(w.clamp(MEMBERS.0, MEMBERS.1.min(room))),
    }
}

fn sidebar_at(width: f32, room: f32) -> f32 {
    width.clamp(SIDEBAR.0, SIDEBAR.1.min(room).max(SIDEBAR.0))
}

impl Shell {
    /// Follows the pointer, which is `x` away from the left of the window.
    pub(super) fn move_edge(&mut self, edge: Edge, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let (mut sizes, shown) = (look::sizes(cx), cx.core().read(|s| s.settings.show_member_list));
        self.moving.get_or_insert(Moving { sizes, members: shown });
        let zoom = cx.core().read(|s| f32::from(s.settings.zoom.clamp(50, 200)) / 100.0);
        let (x, whole) = (f32::from(x), f32::from(window.bounds().size.width));
        let mut members = shown;
        match edge {
            Edge::Sidebar => {
                let room = self.left.1 + (self.split.room.0 - self.split.needed - self.right).max(0.0);
                sizes.sidebar = Some(sidebar_at((x - self.left.0) / zoom, room / zoom));
            }
            Edge::Members => {
                let room = (self.split.room.0 - self.split.needed).max(0.0);
                let at = members_at((whole - x) / zoom, room / zoom);
                members = at != Members::Hidden;
                match at {
                    Members::Hidden => {}
                    Members::Faces => sizes.faces = true,
                    Members::Full(width) => (sizes.members, sizes.faces) = (Some(width), false),
                }
            }
        }
        self.resize(sizes, members, window, cx);
    }

    fn resize(&mut self, sizes: Sizes, members: bool, window: &mut Window, cx: &mut Context<Self>) {
        if cx.core().read(|s| s.settings.show_member_list != members) {
            cx.core().update_settings(|s| s.show_member_list = members);
        }
        if look::sizes(cx) != sizes {
            look::set_sizes(sizes, window, cx);
            cx.notify();
        }
    }

    /// Kept once the edge is let go of, wherever that is.
    pub(super) fn keep_edges(&mut self, cx: &mut Context<Self>) {
        if !cx.has_active_drag() && self.moving.take().is_some() {
            let sizes = look::sizes(cx);
            interface::update(cx, |i| i.panels = sizes);
        }
    }

    /// Escape was pressed.
    pub(super) fn forget_edge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Moving { sizes, members }) = self.moving.take() {
            self.resize(sizes, members, window, cx);
        }
    }

    /// Between the whole list of members and their avatars.
    pub fn reduce_members(&mut self, faces: bool, window: &mut Window, cx: &mut Context<Self>) {
        let sizes = Sizes { faces, ..look::sizes(cx) };
        self.resize(sizes, true, window, cx);
        interface::update(cx, |i| i.panels = sizes);
    }

    /// Shows the messages of the voice channels beside their people, or stops.
    pub fn toggle_voice_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let former = look::sizes(cx);
        let sizes = Sizes { voice_chat: !former.voice_chat, ..former };
        look::set_sizes(sizes, window, cx);
        interface::update(cx, |i| i.panels = sizes);
        self.relocate(window, cx);
        if sizes.voice_chat {
            self.focus_content(window, cx);
        }
    }

    fn usual(&mut self, edge: Edge, window: &mut Window, cx: &mut Context<Self>) {
        let sizes = match edge {
            Edge::Sidebar => Sizes { sidebar: None, ..look::sizes(cx) },
            Edge::Members => Sizes { members: None, faces: false, ..look::sizes(cx) },
        };
        let members = edge == Edge::Members || cx.core().read(|s| s.settings.show_member_list);
        self.resize(sizes, members, window, cx);
        interface::update(cx, |i| i.panels = sizes);
    }

    /// Over the edge of a panel, `at` being from the side it is on.
    pub(super) fn edge(&self, edge: Edge, at: f32, top: f32, cx: &Context<Self>) -> impl IntoElement + use<> {
        let name = if edge == Edge::Sidebar { "edge-sidebar" } else { "edge-members" };
        let place = px(at - HANDLE / 2.0);
        let line = div().absolute().top_0().bottom_0().left(px(HANDLE / 2.0 - 1.0)).w(px(2.0));
        div()
            .id(name)
            .debug_selector(move || name.into())
            .group(name)
            .absolute()
            .top(px(top))
            .bottom_0()
            .w(px(HANDLE))
            .map(|d| if edge == Edge::Sidebar { d.left(place) } else { d.right(place) })
            .occlude()
            .cursor(CursorStyle::ResizeLeftRight)
            .tooltip(turbocord_ui::base::tip(cx.t(t::EDGE)))
            .on_drag(edge, |_, _, _, cx| cx.new(|_| EmptyView))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    this.usual(edge, window, cx);
                }
            }))
            .child(line.group_hover(name, |s| s.bg(color(ColorRole::PRIMARY))))
    }

    /// What is left of the members once hidden: a button against the edge, to have them back.
    pub(super) fn members_tab(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let radius = cx.ui().radius(8.0);
        div()
            .id("members-tab")
            .debug_selector(|| "members-tab".into())
            .role(Role::Button)
            .aria_label(cx.t(t::SHOW_MEMBERS))
            .absolute()
            .right_0()
            .top(relative(0.5))
            .mt(px(-24.0))
            .flex()
            .items_center()
            .justify_center()
            .w(px(14.0))
            .h(px(48.0))
            .rounded_l(radius)
            .occlude()
            .cursor_pointer()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .opacity(0.7)
            .hover(|s| s.opacity(1.0))
            .tooltip(turbocord_ui::base::tip(cx.t(t::SHOW_MEMBERS)))
            .child(icon(Glyph::ChevronLeft, px(14.0)))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_members(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{Members, members_at, sidebar_at};

    #[test]
    fn a_panel_dragged_small_is_reduced_then_hidden() {
        let room = 600.0;
        assert_eq!(members_at(300.0, room), Members::Full(300.0));
        assert_eq!(members_at(140.0, room), Members::Full(170.0));
        assert_eq!(members_at(90.0, room), Members::Faces);
        assert_eq!(members_at(5.0, room), Members::Hidden);
        assert_eq!(members_at(-40.0, room), Members::Hidden);
        assert_eq!(members_at(5000.0, room), Members::Full(480.0));
        // The conversation keeps what it needs.
        assert_eq!(members_at(400.0, 220.0), Members::Full(220.0));
        assert_eq!(members_at(400.0, 100.0), Members::Faces);
        assert_eq!([10.0, 300.0, 900.0].map(|w| sidebar_at(w, room)), [180.0, 300.0, 480.0]);
        assert_eq!(sidebar_at(400.0, 100.0), 180.0);
    }
}
