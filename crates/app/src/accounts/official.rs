use super::{Accounts, Method, Step, card};
use crate::{
    i18n::{Translate, accounts as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::client::Endpoints;
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    theme::{ColorRole, color},
};

impl Accounts {
    pub(super) fn choose(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let official = cx.listener(|this, _: &ClickEvent, window, cx| {
            // Read once, and never hidden from whoever comes next to this computer.
            let accepted = cx.core().read(|s| s.settings.official_warning_accepted);
            let next = if accepted { discord() } else { Step::Warning };
            this.go(next, window, cx);
        });
        let other = cx.listener(|this, _: &ClickEvent, window, cx| this.go(Step::Address, window, cx));
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(12.0))
            .child(
                div()
                    .text_center()
                    .pb(px(8.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(cx.t(t::WELCOME_DETAIL)),
            )
            .child(card("official", Glyph::Direct, cx.t(t::DISCORD), cx.t(t::DISCORD_DETAIL), cx).on_click(official))
            .child(card("other", Glyph::Dns, cx.t(t::SERVER), cx.t(t::SERVER_DETAIL), cx).on_click(other))
    }

    pub(super) fn warning(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let points = [
            (Glyph::Info, t::WARNING_1),
            (Glyph::Warning, t::WARNING_2),
            (Glyph::Visibility, t::WARNING_3),
            (Glyph::Lock, t::WARNING_4),
        ];
        let points = points.map(|(glyph, text)| {
            let ink = if glyph == Glyph::Warning { ColorRole::ERROR } else { ColorRole::PRIMARY };
            div()
                .flex()
                .gap(px(14.0))
                .child(icon(glyph, px(22.0)).text_color(color(ink)))
                .child(div().flex_1().min_w_0().child(cx.t(text)))
        });
        let accept = cx.listener(|this, _: &ClickEvent, window, cx| {
            cx.core().update_settings(|s| s.official_warning_accepted = true);
            this.go(discord(), window, cx);
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(20.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .p(px(20.0))
                    .rounded(cx.ui().radius(16.0))
                    .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                    .children(points),
            )
            .child(button("accept", cx.t(t::WARNING_ACCEPT), Emphasis::Filled, cx).on_click(accept))
    }
}

fn discord() -> Step {
    Step::Login { endpoints: Endpoints::discord(), method: Method::Password }
}
