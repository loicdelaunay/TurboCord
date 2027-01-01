//! The panels around the conversations: their widths, and what is left of them once reduced.

use super::{App, TestAppContext};
use crate::{interface, look};
use gpui_kit::{Bounds, Modifiers, Pixels, point, px};
use turbocord_core::Location;

impl App<'_> {
    fn where_is(&mut self, what: &'static str) -> Option<Bounds<Pixels>> {
        self.settle();
        self.cx.debug_bounds(what)
    }

    fn hit(&mut self, what: &'static str) {
        let at = self.where_is(what).unwrap_or_else(|| panic!("{what} is not there")).center();
        self.cx.simulate_click(at, Modifiers::none());
        self.settle();
    }

    fn sizes(&mut self) -> look::Sizes {
        self.cx.update(|_, cx| look::sizes(cx))
    }

    fn drag_edge(&mut self, edge: &'static str, by: f32) {
        let from = self.where_is(edge).unwrap().center();
        let to = from + point(px(by), px(0.0));
        self.drag(from, to);
        self.drop(to);
    }
}

#[gpui_kit::test]
fn edges_are_dragged_and_remembered(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    app.until(|s| s.messages(s.tabs().active().location.channel().unwrap()).is_some_and(|w| w.ready));
    let usual = app.where_is("edge-sidebar").unwrap().center().x;
    app.drag_edge("edge-sidebar", 60.0);
    let wide = app.where_is("edge-sidebar").unwrap().center().x;
    assert!((f32::from(wide - usual) - 60.0).abs() < 2.0, "{usual:?} {wide:?}");

    app.drag_edge("edge-members", -50.0);
    let sizes = app.sizes();
    assert!(sizes.sidebar.is_some() && sizes.members.is_some_and(|w| w > 250.0) && !sizes.faces, "{sizes:?}");
    assert_eq!(app.cx.update(|_, cx| interface::read(&crate::shared::AppExt::core(cx).clone()).panels), sizes);

    // Smaller and smaller: the avatars, then nothing but a button to have it back as it was.
    app.drag_edge("edge-members", 220.0);
    assert!(app.sizes().faces && app.core.read(|s| s.settings.show_member_list));
    app.drag_edge("edge-members", 60.0);
    assert!(!app.core.read(|s| s.settings.show_member_list) && app.where_is("edge-members").is_none());
    app.hit("members-tab");
    assert!(app.core.read(|s| s.settings.show_member_list) && app.sizes().faces);
    app.hit("members-whole");
    assert!(!app.sizes().faces && app.sizes().members == sizes.members);
    app.hit("members-faces");
    assert!(app.sizes().faces);

    // Escape gives back what there was.
    let before = app.sizes();
    let from = app.where_is("edge-sidebar").unwrap().center();
    app.drag(from, from + point(px(-70.0), px(0.0)));
    assert_ne!(app.sizes(), before);
    app.press("escape");
    app.settle();
    assert_eq!(app.sizes(), before);
}
