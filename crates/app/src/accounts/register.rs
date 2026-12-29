use super::{Accounts, Method, Step};
use crate::i18n::{Translate, accounts as t};
use gpui_kit::{prelude::*, *};
use turbocord_core::client::{Password, auth::Registration};
use turbocord_ui::{
    controls::{Emphasis, button},
    theme::{ColorRole, Type, TypeExt, color},
};

impl Accounts {
    pub(super) fn register(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Register { endpoints } = &self.step else { return };
        let endpoints = endpoints.clone();
        let username = Self::text(&self.fields.login, cx);
        let password = Password::new(&self.fields.password.read(cx).value());
        let invite = Some(Self::text(&self.fields.invite, cx)).filter(|i| !i.is_empty());
        if username.is_empty() || self.fields.password.read(cx).value().is_empty() {
            return;
        }
        self.ask(
            |core| async move {
                let registration =
                    Registration { username, password, email: None, invite, date_of_birth: None, consent: true };
                core.log_in(endpoints)?.register(registration).await
            },
            window,
            cx,
            Self::finish,
        );
    }

    pub(super) fn registration(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let filled = [&self.fields.login, &self.fields.password].iter().all(|f| !f.read(cx).value().is_empty());
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(16.0))
            .child(self.input("invite", &self.fields.invite, t::INVITE, cx))
            .child(
                div()
                    .mt(px(-10.0))
                    .px(px(16.0))
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(cx.t(t::INVITE_DETAIL)),
            )
            .child(self.input("username", &self.fields.login, t::USERNAME, cx))
            .child(self.input("password", &self.fields.password, t::NEW_PASSWORD, cx))
            .child(
                button("register", cx.t(t::REGISTER), Emphasis::Filled, cx)
                    .disabled(!filled || self.asking.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
            .child(self.other_way(
                t::HAVE_ACCOUNT,
                t::LOG_IN,
                |endpoints| Step::Login { endpoints, method: Method::Password },
                cx,
            ))
    }
}
