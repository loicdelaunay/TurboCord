//! Who we are, at the bottom of the sidebar.

use crate::{
    bridge::follow,
    i18n::{Translate, shell as t},
    images, menus,
    people::presence,
    settings,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{InstanceId, State, state::Connection};
use turbocord_model::Status;
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::IconBtn,
    icons::Glyph,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub struct UserPanel {
    _follow: Subscription,
}

/// The account used where we are; the first one outside of any server.
pub fn account(state: &State) -> Option<InstanceId> {
    let here = match &state.tabs().active().location {
        turbocord_core::Location::Channel(key) | turbocord_core::Location::Guild(key) => Some(key.instance),
        _ => None,
    };
    here.filter(|id| state.instance(*id).is_some()).or_else(|| state.instances.first().map(|i| i.id()))
}

pub fn height(cx: &App) -> f32 {
    let m = cx.ui().metrics();
    let row = m.avatar_list.max(m.touch_target) + m.gap * 1.5;
    (row + m.gap * 2.0).round()
}

impl UserPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.instances() || batch.has(turbocord_core::Change::Tabs) {
                cx.notify();
            }
        });
        Self { _follow: follow }
    }
}

impl Render for UserPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let me = cx.core().read(|s| {
            let id = account(s)?;
            let instance = s.instance(id)?;
            let online = instance.connection == Connection::Online;
            let status = if online { instance.account.status.unwrap_or(Status::Online) } else { Status::Offline };
            let custom = instance.account.custom_status.as_ref().and_then(|c| c.text.clone()).filter(|t| !t.is_empty());
            let detail = match (custom, s.instances.len()) {
                (Some(text), _) => text,
                // Which of the accounts this is.
                (None, 2..) => instance.config.name.clone(),
                (None, _) => t::status(status, lang).to_owned(),
            };
            let avatar = images::avatar(instance, &instance.me, m.avatar_list);
            Some((id, instance.me.display_name().to_owned(), avatar, status, detail))
        });
        let panel = div()
            .flex()
            .items_center()
            .size_full()
            .gap(px(m.gap * 0.5))
            .p(px(m.gap * 0.5))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGH));
        let identity = me.map(|(id, name, avatar, status, detail)| {
            let two_lines = m.avatar_list >= 24.0;
            div()
                .id("me")
                .role(Role::Button)
                .aria_label(cx.t(t::STATUS))
                .tab_index(0)
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .gap(px(m.gap))
                .px(px(m.gap * 0.5))
                .rounded(cx.ui().radius(10.0))
                .cursor_pointer()
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
                .tooltip(turbocord_ui::base::tip(cx.t(t::STATUS)))
                .child(
                    Avatar::new("avatar", name.clone(), m.avatar_list)
                        .image(avatar)
                        .presence(presence(Some(status)))
                        .on(ColorRole::SURFACE_CONTAINER_HIGH),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().type_scale(Type::Label).line_height(relative(1.25)).child(name))
                        .when(two_lines, |d| {
                            d.child(
                                div()
                                    .truncate()
                                    .type_scale(Type::Small)
                                    .line_height(relative(1.25))
                                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                    .child(detail),
                            )
                        }),
                )
                .on_click(move |e, window, cx| menus::status::open(id, e.position(), window, cx))
        });
        div().size_full().p(px(m.gap)).bg(color(ColorRole::SURFACE_CONTAINER_LOW)).child(
            panel
                .children(identity)
                .when(cx.core().read(|s| s.instances.is_empty()), |d| d.child(div().flex_1()))
                .child(
                    IconBtn::new("settings", Glyph::Settings, cx.t(t::SETTINGS))
                        .on_click(|_, window, cx| settings::open(settings::Page::default(), window, cx)),
                ),
        )
    }
}
