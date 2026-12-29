//! The (+) of the rail: create, join, add another account or address, or host one.

use super::{create_guild, host, join};
use crate::{
    accounts::Accounts,
    i18n::{Translate, dialogs as t, host as h},
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::InstanceId;
use turbocord_ui::{
    UiExt,
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub fn open(window: &mut Window, cx: &mut App) {
    let Some(instance) = cx.core().read(crate::shell::account) else { return Accounts::open(window, cx) };
    let view = cx.new(|_| AddServer { instance });
    overlay::dialog(view, window, cx);
}

struct AddServer {
    /// The account of the place on screen.
    instance: InstanceId,
}

impl Render for AddServer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let choice = |id: &'static str, glyph, title, detail, run: fn(InstanceId, &mut Window, &mut App)| {
            let instance = self.instance;
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(cx.t(title))
                .tab_index(0)
                .flex()
                .items_center()
                .w_full()
                .gap(px(m.padding))
                .p(px(m.padding))
                .rounded(cx.ui().radius(16.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .cursor_pointer()
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.16)))
                .child(icon(glyph, px(m.icon)).text_color(color(ColorRole::PRIMARY)))
                .child(div().flex_1().min_w_0().child(div().type_scale(Type::Label).child(cx.t(title))).child(
                    div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(detail)),
                ))
                .child(icon(Glyph::ChevronRight, px(m.icon_small)))
                .on_click(move |_, window, cx| {
                    overlay::close(window, cx);
                    run(instance, window, cx);
                })
        };
        dialog("add-server", cx.t(t::ADD_TITLE), |window, cx| _ = overlay::close(window, cx)).content(
            dialog_body()
                .gap(px(m.gap))
                .child(choice("create", Glyph::Add, t::ADD_CREATE, t::ADD_CREATE_DETAIL, create_guild::open))
                .child(choice("join", Glyph::Link, t::ADD_JOIN, t::ADD_JOIN_DETAIL, |_, window, cx| {
                    join::open(window, cx);
                }))
                .child(choice("instance", Glyph::Dns, t::ADD_INSTANCE, t::ADD_INSTANCE_DETAIL, |_, window, cx| {
                    Accounts::open(window, cx);
                }))
                .child(choice("host", Glyph::Home, h::ADD_HOST, h::ADD_HOST_D, |_, window, cx| {
                    host::open(window, cx);
                })),
        )
    }
}
