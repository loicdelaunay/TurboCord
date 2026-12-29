//! Sensitive actions: when the server wants the second factor first, it is asked
//! for, then the action runs again.

use crate::{
    errors,
    i18n::{Translate, accounts as a, manage as t},
    overlay,
    shared::AppExt,
};
use futures::channel::oneshot;
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::future::Future;
use turbocord_core::{
    Core, Error, InstanceId,
    client::{self, MfaChallenge, MfaMethod},
};
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, chip, text_field},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Runs `action`, which may be called twice, then `done`.
pub fn act<T: 'static, F>(
    instance: InstanceId,
    window: &mut Window,
    cx: &mut App,
    action: impl Fn(Core) -> F + 'static,
    done: impl FnOnce(turbocord_core::Result<T>, &mut Window, &mut App) + 'static,
) where
    F: Future<Output = turbocord_core::Result<T>> + 'static,
{
    let core = cx.core().clone();
    window
        .spawn(cx, async move |cx| {
            let mut result = action(core.clone()).await;
            if let Err(Error::Client(client::Error::MfaRequired(challenge))) = &result {
                let challenge = challenge.clone();
                let waiting = cx.update(|window, cx| prove(instance, challenge, window, cx));
                // Closing the dialog drops the other end: the first answer stands.
                if let Ok(waiting) = waiting
                    && waiting.await.is_ok()
                {
                    result = action(core).await;
                }
            }
            let _ = cx.update(|window, cx| done(result, window, cx));
        })
        .detach();
}

/// Same, telling the user when it fails, and what is given otherwise.
pub fn act_and_say<T: 'static, F>(
    instance: InstanceId,
    said: SharedString,
    window: &mut Window,
    cx: &mut App,
    action: impl Fn(Core) -> F + 'static,
) where
    F: Future<Output = turbocord_core::Result<T>> + 'static,
{
    act(instance, window, cx, action, move |result, _, cx| {
        let text = result.map_or_else(|e| errors::describe(&e, cx.lang()), |_| said);
        overlay::toast(text, cx);
    });
}

/// Asks for the second factor. The answer comes once it was accepted, or never
/// when the user gives up.
pub fn prove(
    instance: InstanceId,
    challenge: MfaChallenge,
    window: &mut Window,
    cx: &mut App,
) -> oneshot::Receiver<()> {
    let (proved, waiting) = oneshot::channel();
    let view = cx.new(|cx| {
        let method = challenge.methods.first().copied();
        let code = cx.new(|cx| InputState::new(window, cx).masked(method == Some(MfaMethod::Password)));
        let typed =
            cx.subscribe_in(&code, window, |this: &mut Factor, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.verify(window, cx),
                InputEvent::Change => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            });
        Factor { instance, challenge, method, code, proved: Some(proved), error: None, busy: false, _typed: typed }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).code, window);
    waiting
}

struct Factor {
    instance: InstanceId,
    challenge: MfaChallenge,
    method: Option<MfaMethod>,
    code: Entity<InputState>,
    proved: Option<oneshot::Sender<()>>,
    error: Option<SharedString>,
    busy: bool,
    _typed: Subscription,
}

impl Factor {
    fn code(&self, cx: &App) -> String {
        let text = self.code.read(cx).value();
        // People copy codes with their spaces, as applications show them.
        if self.method == Some(MfaMethod::Password) { text.to_string() } else { text.replace([' ', '-'], "") }
    }

    fn verify(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(method), code) = (self.method, self.code(cx)) else { return };
        if self.busy || code.is_empty() {
            return;
        }
        self.busy = true;
        cx.notify();
        let (core, instance, challenge) = (cx.core().clone(), self.instance, self.challenge.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = core.verify_mfa(instance, challenge, method, code).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Ok(()) => {
                        if let Some(proved) = this.proved.take() {
                            let _ = proved.send(());
                        }
                        window.defer(cx, |window, cx| _ = overlay::close(window, cx));
                    }
                    Err(e) => this.error = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Factor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = |method: MfaMethod| match method {
            MfaMethod::Totp => a::MFA_TOTP,
            MfaMethod::Sms => a::MFA_SMS,
            MfaMethod::Backup => a::MFA_BACKUP,
            MfaMethod::Password => a::PASSWORD,
        };
        let body = dialog_body();
        let body = match self.method {
            None => body.child(cx.t(a::MFA_KEY_ONLY)),
            Some(method) => {
                let several = self.challenge.methods.len() > 1;
                let chips = self.challenge.methods.iter().enumerate().filter(|_| several).map(|(i, choice)| {
                    let choice = *choice;
                    chip(
                        ("method", i),
                        cx.t(label(choice)),
                        choice == method,
                        cx.listener(move |this, _, window, cx| {
                            this.method = Some(choice);
                            this.error = None;
                            this.code.update(cx, |c, cx| {
                                c.set_value("", window, cx);
                                c.set_masked(choice == MfaMethod::Password, window, cx);
                            });
                            cx.notify();
                        }),
                    )
                });
                let chips: Vec<_> = chips.collect();
                let field = if method == MfaMethod::Password { a::PASSWORD } else { a::MFA_CODE };
                let error = self
                    .error
                    .clone()
                    .map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
                body.child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::FACTOR_TEXT)))
                    .when(several, |d| d.child(div().flex().flex_wrap().gap(px(8.0)).children(chips)))
                    .child(text_field("code", &self.code, cx.t(field), cx).error(self.error.is_some()))
                    .children(error)
            }
        };
        let ready = self.method.is_some() && !self.busy && !self.code(cx).is_empty();
        dialog("factor", cx.t(a::MFA_TITLE), |window, cx| _ = overlay::close(window, cx))
            .content(body)
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("verify", cx.t(a::VERIFY), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.verify(window, cx))),
            )
    }
}
