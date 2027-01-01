use super::{Accounts, Step, Wanted};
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
    /// Whether Discord may be contacted: the user has to know first what it means for the account.
    /// Other servers have nothing against us.
    pub(super) fn allowed(endpoints: &Endpoints, cx: &App) -> bool {
        !endpoints.quirks.official || cx.core().read(|s| s.settings.official_warning_accepted)
    }

    /// Says what using another client than Discord's means, then goes on with what was asked.
    pub(super) fn warn(&mut self, wanted: Wanted, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Login { endpoints, method } = &self.step else { return };
        let next = Step::Warning { endpoints: endpoints.clone(), method: *method, wanted };
        self.go(next, window, cx);
    }

    pub fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Warning { endpoints, method, wanted } = &self.step else { return };
        let (login, wanted) = (Step::Login { endpoints: endpoints.clone(), method: *method }, *wanted);
        cx.core().update_settings(|s| s.official_warning_accepted = true);
        self.go(login, window, cx);
        match wanted {
            Wanted::LogIn => self.submit(window, cx),
            // It shows itself beside the form.
            Wanted::Qr => {}
            Wanted::Page => {
                if !self.open_page_of_discord(window, cx) {
                    self.error = Some(cx.t(t::PAGE_MISSING));
                }
            }
        }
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
        let accept = cx.listener(|this, _: &ClickEvent, window, cx| this.accept(window, cx));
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
