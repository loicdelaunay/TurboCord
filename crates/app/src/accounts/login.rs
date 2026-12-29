use super::{Accounts, Method, Step};
use crate::i18n::{Translate, accounts as t};
use gpui_kit::{prelude::*, *};
use turbocord_core::LoginStep;
use turbocord_ui::{
    controls::{Emphasis, button, segmented},
    theme::{ColorRole, color},
};

impl Accounts {
    pub(super) fn log_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Login { endpoints, .. } = &self.step else { return };
        let endpoints = endpoints.clone();
        let login = Self::text(&self.fields.login, cx);
        let password = self.fields.password.read(cx).value().to_string();
        if login.is_empty() || password.is_empty() {
            return;
        }
        self.ask(
            |core| async move {
                let session = core.log_in(endpoints)?;
                Ok((session.password(&login, &password).await?, session))
            },
            window,
            cx,
            |this, (step, session), window, cx| match step {
                LoginStep::Done(instance) => this.finish(instance, window, cx),
                LoginStep::MfaRequired(pending) => {
                    let method = pending.methods.first().copied();
                    this.go(Step::Mfa { session, pending, method, sent_to: None }, window, cx);
                }
            },
        );
    }

    pub(super) fn use_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Login { endpoints, .. } = &self.step else { return };
        let endpoints = endpoints.clone();
        let token = Self::text(&self.fields.token, cx);
        if token.is_empty() {
            return;
        }
        self.ask(|core| async move { core.log_in(endpoints)?.token(&token).await }, window, cx, Self::finish);
    }

    pub(super) fn login(&self, official: bool, method: Method, cx: &Context<Self>) -> impl IntoElement + use<> {
        let mut methods = vec![("password", t::PASSWORD_METHOD, Method::Password)];
        if official {
            methods.push(("qr", t::QR_METHOD, Method::Qr));
        }
        methods.push(("token", t::TOKEN_METHOD, Method::Token));
        let selected = methods.iter().find(|(.., m)| *m == method).map_or("", |(key, ..)| key);
        let options: Vec<_> = methods.iter().map(|(key, label, _)| (SharedString::from(*key), cx.t(*label))).collect();
        let this = cx.weak_entity();
        let choice = segmented(
            "method",
            cx.t(t::LOG_IN),
            options,
            selected,
            move |key, window, cx| {
                let Some((.., method)) = methods.iter().find(|(k, ..)| *k == key.as_ref()) else { return };
                let _ = this.update(cx, |this, cx| {
                    if let Step::Login { endpoints, .. } = &this.step {
                        let endpoints = endpoints.clone();
                        this.go(Step::Login { endpoints, method: *method }, window, cx);
                    }
                });
            },
            cx,
        );
        let idle = self.asking.is_none();
        let submit = |ready: bool| {
            button("log-in", cx.t(t::LOG_IN), Emphasis::Filled, cx)
                .disabled(!ready || !idle)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
        };
        let form = div().flex().flex_col().w_full().gap(px(16.0));
        let form = match method {
            Method::Password => {
                let label = if official { t::LOGIN } else { t::LOGIN_NAME };
                let ready = [&self.fields.login, &self.fields.password].iter().all(|f| !f.read(cx).value().is_empty());
                form.child(self.input("login", &self.fields.login, label, cx))
                    .child(self.input("password", &self.fields.password, t::PASSWORD, cx))
                    .child(submit(ready))
                    // Discord creates its accounts on its own site.
                    .when(!official, |f| {
                        f.child(self.other_way(
                            t::NO_ACCOUNT,
                            t::CREATE_ACCOUNT,
                            |endpoints| Step::Register { endpoints },
                            cx,
                        ))
                    })
            }
            Method::Token => form
                .child(self.input("token", &self.fields.token, t::TOKEN, cx))
                .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::TOKEN_DETAIL)))
                .child(submit(!self.fields.token.read(cx).value().is_empty())),
            Method::Qr => form.child(self.qr_code(cx)),
        };
        div().flex().flex_col().w_full().gap(px(20.0)).child(div().flex().child(choice)).child(form)
    }

    /// "No account yet? Create one", and the reverse.
    pub(super) fn other_way(
        &self,
        question: crate::i18n::Text,
        action: crate::i18n::Text,
        step: fn(turbocord_core::client::Endpoints) -> Step,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let go = cx.listener(move |this, _: &ClickEvent, window, cx| {
            if let Step::Login { endpoints, .. } | Step::Register { endpoints } = &this.step {
                let next = step(endpoints.clone());
                this.go(next, window, cx);
            }
        });
        div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .child(cx.t(question))
            .child(button("other-way", cx.t(action), Emphasis::Text, cx).on_click(go))
    }
}
