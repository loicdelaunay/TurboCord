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
pub fn frame(title: SharedString, glyph: Glyph, actions: Vec<AnyElement>, content: AnyElement, cx: &App) -> Div {
    let m = *cx.ui().metrics();
    div()
        .flex()
        .flex_col()
        .w(px(440.0))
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
