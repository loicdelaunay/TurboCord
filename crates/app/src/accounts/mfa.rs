use super::{Accounts, Step};
use crate::i18n::{Translate, accounts as t};
use gpui_kit::{prelude::*, *};
use turbocord_core::client::MfaMethod;
use turbocord_ui::{
    controls::{Emphasis, button, chip},
    theme::{ColorRole, color},
};

impl Accounts {
    pub(super) fn verify(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Mfa { session, pending, method: Some(method), .. } = &self.step else { return };
        let (session, pending, method) = (session.clone(), pending.clone(), *method);
        // People copy codes with their spaces, as applications show them.
        let code = Self::text(&self.fields.code, cx).replace([' ', '-'], "");
        if code.is_empty() {
            return;
        }
        self.ask(|_| async move { session.verify(pending, method, &code).await }, window, cx, Self::finish);
    }

    fn send_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Mfa { session, pending, .. } = &self.step else { return };
        let (session, pending) = (session.clone(), pending.clone());
        self.ask(
            |_| async move { session.send_sms(pending).await },
            window,
            cx,
            |this, number, _, _| {
                if let Step::Mfa { sent_to, .. } = &mut this.step {
                    *sent_to = Some(number);
                }
            },
        );
    }

    pub(super) fn second_factor(
        &self,
        methods: &[MfaMethod],
        method: Option<MfaMethod>,
        sent_to: Option<&str>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let form = div().flex().flex_col().w_full().gap(px(16.0));
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let Some(method) = method else {
            return form.child(div().text_color(muted).child(cx.t(t::MFA_KEY_ONLY)));
        };
        let label = |method| match method {
            MfaMethod::Totp => t::MFA_TOTP,
            MfaMethod::Sms => t::MFA_SMS,
            MfaMethod::Backup => t::MFA_BACKUP,
            MfaMethod::Password => t::PASSWORD,
        };
        let chips = methods.iter().enumerate().map(|(i, m)| {
            let choice = *m;
            chip(
                ("method", i),
                cx.t(label(choice)),
                choice == method,
                cx.listener(move |this, _, _, cx| {
                    if let Step::Mfa { method, .. } = &mut this.step {
                        *method = Some(choice);
                    }
                    this.error = None;
                    cx.notify();
                }),
            )
        });
        let chips: Vec<_> = chips.collect();
        let sms = (method == MfaMethod::Sms).then(|| {
            let sent = sent_to.map(|n| div().text_color(muted).child(t::mfa_sent(cx.lang(), n)));
            div().flex().items_center().gap(px(12.0)).children(sent).child(
                button("send", cx.t(t::MFA_SEND), Emphasis::Tonal, cx)
                    .disabled(self.asking.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.send_code(window, cx))),
            )
        });
        let ready = self.asking.is_none() && !Self::text(&self.fields.code, cx).is_empty();
        form.child(div().flex().flex_wrap().gap(px(8.0)).children(chips))
            .children(sms)
            .child(self.input("code", &self.fields.code, t::MFA_CODE, cx))
            .child(
                button("verify", cx.t(t::VERIFY), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
    }
}
