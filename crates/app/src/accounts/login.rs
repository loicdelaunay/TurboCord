use super::{Accounts, Method, Step, Wanted, web};
use crate::i18n::{Translate, accounts as t};
use gpui_kit::{prelude::*, *};
use turbocord_core::{LoginStep, client::Endpoints};
use turbocord_ui::{
    controls::{Emphasis, button},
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

    /// The form. The code to scan is beside it, see `render`.
    pub(super) fn login(&self, official: bool, method: Method, cx: &Context<Self>) -> impl IntoElement + use<> {
        let idle = self.asking.is_none();
        let submit = |ready: bool| {
            button("log-in", cx.t(t::LOG_IN), Emphasis::Filled, cx)
                .w_full()
                .disabled(!ready || !idle)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
        };
        let form = div().flex().flex_col().w_full().gap(px(16.0));
        let (form, other, label) = match method {
            Method::Password => {
                let label = if official { t::LOGIN } else { t::LOGIN_NAME };
                let ready = Self::filled(&self.fields.login, cx) && Self::filled(&self.fields.password, cx);
                // Discord does both on its own site.
                let forgotten = official.then(|| {
                    div().flex().mt(px(-8.0)).child(
                        button("forgotten", cx.t(t::FORGOTTEN), Emphasis::Text, cx)
                            .on_click(|_, _, cx| _ = turbocord_ui::open_link("https://discord.com/login", cx)),
                    )
                });
                let form = form
                    .mt(px(8.0))
                    .child(self.input("login", &self.fields.login, label, cx))
                    .child(self.input("password", &self.fields.password, t::PASSWORD, cx))
                    .children(forgotten)
                    .child(submit(ready))
                    .child(self.other_way(t::NO_ACCOUNT, t::CREATE_ACCOUNT, cx, |this, endpoints, window, cx| {
                        if endpoints.quirks.official {
                            turbocord_ui::open_link("https://discord.com/register", cx);
                        } else {
                            this.go(Step::Register { endpoints }, window, cx);
                        }
                    }));
                (form, Method::Token, t::USE_TOKEN)
            }
            Method::Token => {
                let form = form
                    .child(self.input("token", &self.fields.token, t::TOKEN, cx))
                    .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::TOKEN_DETAIL)))
                    .child(submit(Self::filled(&self.fields.token, cx)));
                (form, Method::Password, t::USE_PASSWORD)
            }
        };
        // What few people need stays out of the way of the others.
        let other = button("method", cx.t(label), Emphasis::Text, cx).on_click(cx.listener(
            move |this, _: &ClickEvent, window, cx| {
                if let Step::Login { endpoints, .. } = &this.step {
                    let endpoints = endpoints.clone();
                    this.go(Step::Login { endpoints, method: other }, window, cx);
                }
            },
        ));
        let server = official.then(|| {
            button("other", cx.t(t::SERVER), Emphasis::Text, cx)
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.go(Step::Address, window, cx)))
        });
        let page = (official && web::AVAILABLE).then(|| {
            button("page", cx.t(t::USE_PAGE), Emphasis::Text, cx).on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    if let Step::Login { endpoints, .. } = &this.step
                        && !Self::allowed(endpoints, cx)
                    {
                        this.warn(Wanted::Page, window, cx);
                    } else if !this.open_page_of_discord(window, cx) {
                        this.error = Some(cx.t(t::PAGE_MISSING));
                        cx.notify();
                    }
                },
            ))
        });
        form.child(div().h(px(1.0)).w_full().bg(color(ColorRole::OUTLINE_VARIANT)))
            .child(div().flex().flex_col().items_center().gap(px(4.0)).children(page).children(server).child(other))
    }

    /// "No account yet? Create one", and the reverse.
    pub(super) fn other_way(
        &self,
        question: crate::i18n::Text,
        action: crate::i18n::Text,
        cx: &Context<Self>,
        go: fn(&mut Self, Endpoints, &mut Window, &mut Context<Self>),
    ) -> impl IntoElement + use<> {
        let go = cx.listener(move |this, _: &ClickEvent, window, cx| {
            if let Step::Login { endpoints, .. } | Step::Register { endpoints } = &this.step {
                let endpoints = endpoints.clone();
                go(this, endpoints, window, cx);
            }
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .child(cx.t(question))
            .child(button("other-way", cx.t(action), Emphasis::Text, cx).on_click(go))
    }
}
