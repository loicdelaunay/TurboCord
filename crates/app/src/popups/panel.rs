//! The frame shared by the lists opened from the header.

use crate::overlay;
use gpui_kit::{prelude::*, *};
use turbocord_core::Key;
use turbocord_ui::{
    UiExt,
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Under the button that opened it, or in the corner when a key did.
pub fn open(view: impl Into<AnyView>, at: Option<Point<Pixels>>, window: &mut Window, cx: &mut App) {
    let at = at.map_or_else(
        || point(window.bounds().size.width - px(16.0), px(cx.ui().metrics().header_height * 2.0)),
        |at| at + point(px(0.0), px(cx.ui().metrics().touch_target * 0.6)),
    );
    overlay::popup(view, at, Anchor::TopRight, window, cx);
}

/// `actions` are on the right of the title.
pub fn frame(
    title: SharedString,
    glyph: Glyph,
    actions: Vec<AnyElement>,
    content: AnyElement,
    window: &Window,
    cx: &App,
) -> Div {
    let m = *cx.ui().metrics();
    div()
        .flex()
        .flex_col()
        .w(width(window.bounds().size.width))
        .max_h(px(560.0))
        .rounded(cx.ui().radius(16.0))
        .shadow_lg()
        .overflow_hidden()
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
        .text_color(color(ColorRole::ON_SURFACE))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(m.header_height))
                .px(px(m.padding))
                .gap(px(m.gap))
                .type_scale(Type::Title)
                .child(icon(glyph, px(m.icon)))
                .child(div().flex_1().min_w_0().truncate().child(title))
                .children(actions),
        )
        .child(content)
}

/// Small windows are narrower than the panel, which keeps the margin of pop-ups around it.
fn width(window: Pixels) -> Pixels {
    (window - px(16.0)).min(px(440.0))
}

/// The scrolling list inside a frame.
pub fn list(id: &'static str) -> Stateful<Div> {
    div().id(id).flex().flex_col().flex_1().min_h_0().overflow_y_scroll().p(px(8.0)).gap(px(6.0))
}

/// "#channel — Guild", as titles of what is found elsewhere.
pub fn place(channel: Key, cx: &App) -> SharedString {
    use crate::shared::AppExt;
    cx.core().read(|s| {
        let name = s.channel_name(channel);
        let place = match s.guild_of(channel).and_then(|g| s.guild(g)) {
            Some(guild) => format!("#{name} — {}", guild.info.name),
            None => name,
        };
        // The same people and guilds may exist on another server, named first
        // because the end of a long line is cut.
        let server = s.instance(channel.instance).filter(|_| s.instances.len() > 1);
        match server {
            Some(server) => format!("{} · {place}", server.config.name).into(),
            None => place.into(),
        }
    })
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::*;
    use crate::testing;
    use core::prelude::v1::test;

    struct Panel;

    impl Render for Panel {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let last = div().debug_selector(|| "action".into()).size(px(24.0)).into_any_element();
            let content = div().h(px(100.0)).into_any_element();
            frame("Inbox".into(), Glyph::Inbox, vec![last], content, window, cx)
        }
    }

    #[gpui_kit::test]
    fn the_last_action_stays_in_a_small_window(cx: &mut TestAppContext) {
        let cx = testing::window(cx);
        for side in [1280.0, 420.0, 320.0] {
            cx.simulate_resize(size(px(side), px(800.0)));
            let panel = cx.new(|_| Panel);
            cx.update(|window, cx| open(panel, None, window, cx));
            cx.run_until_parked();
            let action = cx.debug_bounds("action").expect("the action is drawn");
            assert!(action.right() <= px(side - 8.0), "{action:?} in {side}");
            cx.update(overlay::close);
        }
    }
}
