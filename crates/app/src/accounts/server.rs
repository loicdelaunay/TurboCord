use super::{Accounts, Method, Step};
use crate::i18n::{Translate, accounts as t};
use gpui_kit::{prelude::*, *};
use turbocord_ui::{
    controls::{Emphasis, button},
    theme::{ColorRole, color},
};

impl Accounts {
    /// Asks the address how to talk to the server behind it.
    pub(super) fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = Self::text(&self.fields.address, cx);
        if address.is_empty() {
            return;
        }
        self.ask(
            |core| async move { core.discover(&address).await },
            window,
            cx,
            |this, endpoints, window, cx| {
                // Someone may type Discord's address here: the warning applies all the same.
                let accepted = crate::shared::AppExt::core(&**cx).read(|s| s.settings.official_warning_accepted);
                let next = if endpoints.quirks.official && !accepted {
                    Step::Warning
                } else {
                    Step::Login { endpoints, method: Method::Password }
                };
                this.go(next, window, cx);
            },
        );
    }

    pub(super) fn address(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let ready = self.asking.is_none() && !Self::text(&self.fields.address, cx).is_empty();
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(16.0))
            .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::ADDRESS_DETAIL)))
            .child(self.input("address", &self.fields.address, t::ADDRESS, cx))
            .child(
                button("find", cx.t(t::FIND), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
    }
}
