//! A dialog with text fields and one action, which stays open when it fails.

use crate::{errors, i18n::Translate, manage::factor, overlay, shared::AppExt};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::{future::Future, rc::Rc};
use turbocord_core::{Core, Error, InstanceId, client};
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, text_field},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

type Submit = Rc<dyn Fn(Vec<String>, &mut App) -> Task<turbocord_core::Result<()>>>;

pub struct Field {
    label: SharedString,
    value: String,
    required: bool,
    /// What is typed does not show.
    secret: bool,
}

/// What to ask. Open it with [`Form::open`].
pub struct Form {
    title: SharedString,
    text: Option<SharedString>,
    fields: Vec<Field>,
    action: SharedString,
    danger: bool,
    /// The account whose second factor may be asked for.
    account: Option<InstanceId>,
    check: Option<Check>,
    then: Option<Then>,
}

/// Says what is wrong before anything is sent.
type Check = Box<dyn Fn(&[String]) -> Option<SharedString>>;
type Then = Box<dyn FnOnce(&mut Window, &mut App)>;

impl Form {
    pub fn new(title: impl Into<SharedString>, action: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            text: None,
            fields: Vec::new(),
            action: action.into(),
            danger: false,
            account: None,
            check: None,
            then: None,
        }
    }

    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// The action waits for something to be written there.
    pub fn field(mut self, label: impl Into<SharedString>, value: impl Into<String>) -> Self {
        self.fields.push(Field { label: label.into(), value: value.into(), required: true, secret: false });
        self
    }

    /// A password, which must be filled.
    pub fn secret(mut self, label: impl Into<SharedString>) -> Self {
        self.fields.push(Field { label: label.into(), value: String::new(), required: true, secret: true });
        self
    }

    /// The action cannot be undone.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn check(mut self, check: impl Fn(&[String]) -> Option<SharedString> + 'static) -> Self {
        self.check = Some(Box::new(check));
        self
    }

    /// What follows once it worked and the dialog is closed.
    pub fn then(mut self, then: impl FnOnce(&mut Window, &mut App) + 'static) -> Self {
        self.then = Some(Box::new(then));
        self
    }

    /// When the server wants the second factor first, it is asked for, then the
    /// action runs again.
    pub fn account(mut self, account: InstanceId) -> Self {
        self.account = Some(account);
        self
    }

    pub fn optional(mut self, label: impl Into<SharedString>, value: impl Into<String>) -> Self {
        self.fields.push(Field { label: label.into(), value: value.into(), required: false, secret: false });
        self
    }

    /// `submit` receives what was written, in the order of the fields.
    pub fn open<F>(self, window: &mut Window, cx: &mut App, submit: impl Fn(Vec<String>, Core) -> F + 'static)
    where
        F: Future<Output = turbocord_core::Result<()>> + 'static,
    {
        let submit: Submit = Rc::new(move |values, cx| {
            let work = submit(values, cx.core().clone());
            cx.spawn(async move |_| work.await)
        });
        let view = cx.new(|cx| FormView::new(self, submit, window, cx));
        overlay::dialog(view.clone(), window, cx);
        if let Some(first) = view.read(cx).inputs.first() {
            overlay::focus_field(&first.state, window);
        }
    }
}

struct Input {
    label: SharedString,
    required: bool,
    secret: bool,
    state: Entity<InputState>,
}

struct FormView {
    form: Form,
    inputs: Vec<Input>,
    submit: Submit,
    error: Option<SharedString>,
    /// The action under way; closing the dialog lets it finish.
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl FormView {
    fn new(mut form: Form, submit: Submit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        let inputs = std::mem::take(&mut form.fields).into_iter().map(|field| {
            let state = cx.new(|cx| InputState::new(window, cx).masked(field.secret).default_value(field.value));
            subscriptions.push(cx.subscribe_in(
                &state,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.run(window, cx),
                    InputEvent::Change => {
                        this.error = None;
                        cx.notify();
                    }
                    _ => {}
                },
            ));
            Input { label: field.label, required: field.required, secret: field.secret, state }
        });
        let inputs = inputs.collect();
        Self { form, inputs, submit, error: None, busy: false, _subscriptions: subscriptions }
    }

    fn values(&self, cx: &App) -> Vec<String> {
        let read = |input: &Input| {
            let text = input.state.read(cx).value();
            // The spaces of a password count.
            if input.secret { text.to_string() } else { text.trim().to_owned() }
        };
        self.inputs.iter().map(read).collect()
    }

    fn is_ready(&self, cx: &App) -> bool {
        let filled = |i: &Input| !i.required || !i.state.read(cx).value().trim().is_empty();
        !self.busy && self.inputs.iter().all(filled)
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        if let Some(wrong) = self.form.check.as_ref().and_then(|check| check(&self.values(cx))) {
            self.error = Some(wrong);
            return cx.notify();
        }
        self.busy = true;
        cx.notify();
        let work = (self.submit)(self.values(cx), cx);
        let (submit, values, account) = (self.submit.clone(), self.values(cx), self.form.account);
        cx.spawn_in(window, async move |this, cx| {
            let mut result = work.await;
            if let (Some(account), Err(Error::Client(client::Error::MfaRequired(challenge)))) = (account, &result) {
                let challenge = challenge.clone();
                let waiting = cx.update(|window, cx| factor::prove(account, challenge, window, cx));
                if let Ok(waiting) = waiting
                    && waiting.await.is_ok()
                    && let Ok(again) = cx.update(|_, cx| submit(values, cx))
                {
                    result = again.await;
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        // Not from inside this view, which closing gives up.
                        let then = this.form.then.take();
                        window.defer(cx, |window, cx| {
                            overlay::close(window, cx);
                            if let Some(then) = then {
                                then(window, cx);
                            }
                        });
                    }
                    Err(e) => {
                        this.error = Some(errors::describe(&e, cx.lang()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for FormView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.is_ready(cx);
        let emphasis = if self.form.danger { Emphasis::Danger } else { Emphasis::Filled };
        let fields: Vec<_> = self
            .inputs
            .iter()
            .enumerate()
            .map(|(i, input)| {
                text_field(("field", i), &input.state, input.label.clone(), cx).error(self.error.is_some())
            })
            .collect();
        let error =
            self.error.clone().map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
        let text = self.form.text.clone().map(|t| div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(t));
        dialog("form", self.form.title.clone(), |window, cx| _ = overlay::close(window, cx))
            .content(dialog_body().children(text).children(fields).children(error))
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("submit", self.form.action.clone(), emphasis, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::*;
    use crate::testing;
    use core::prelude::v1::test;
    use std::cell::RefCell;

    #[gpui_kit::test]
    fn typing_replaces_what_the_field_held(cx: &mut TestAppContext) {
        let cx = testing::window(cx);
        let sent = Rc::new(RefCell::new(Vec::new()));
        let kept = sent.clone();
        cx.update(|window, cx| {
            Form::new("Duplicate", "Create").field("Name", "rules").open(window, cx, move |values, _| {
                kept.borrow_mut().push(values);
                std::future::ready(Ok(()))
            });
        });
        testing::frames(cx);
        cx.simulate_input("copy");
        cx.simulate_keystrokes("enter");
        assert_eq!(*sent.borrow(), [["copy"]]);
    }
}
