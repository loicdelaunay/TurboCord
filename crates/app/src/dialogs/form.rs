//! A dialog with text fields and one action, which stays open when it fails.

use crate::{errors, i18n::Translate, overlay, shared::AppExt};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::{future::Future, rc::Rc};
use turbocord_core::Core;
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
}

/// What to ask. Open it with [`Form::open`].
pub struct Form {
    title: SharedString,
    text: Option<SharedString>,
    fields: Vec<Field>,
    action: SharedString,
}

impl Form {
    pub fn new(title: impl Into<SharedString>, action: impl Into<SharedString>) -> Self {
        Self { title: title.into(), text: None, fields: Vec::new(), action: action.into() }
    }

    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// The action waits for something to be written there.
    pub fn field(mut self, label: impl Into<SharedString>, value: impl Into<String>) -> Self {
        self.fields.push(Field { label: label.into(), value: value.into(), required: true });
        self
    }

    pub fn optional(mut self, label: impl Into<SharedString>, value: impl Into<String>) -> Self {
        self.fields.push(Field { label: label.into(), value: value.into(), required: false });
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
        if let Some((.., first)) = view.read(cx).inputs.first() {
            overlay::focus_field(first, window);
        }
    }
}

struct FormView {
    form: Form,
    /// Label, whether it must be filled, and content.
    inputs: Vec<(SharedString, bool, Entity<InputState>)>,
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
            let state = cx.new(|cx| InputState::new(window, cx).default_value(field.value));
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
            (field.label, field.required, state)
        });
        let inputs = inputs.collect();
        Self { form, inputs, submit, error: None, busy: false, _subscriptions: subscriptions }
    }

    fn values(&self, cx: &App) -> Vec<String> {
        self.inputs.iter().map(|(.., i)| i.read(cx).value().trim().to_owned()).collect()
    }

    fn is_ready(&self, cx: &App) -> bool {
        !self.busy && self.inputs.iter().all(|(_, required, i)| !required || !i.read(cx).value().trim().is_empty())
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        self.busy = true;
        cx.notify();
        let work = (self.submit)(self.values(cx), cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        // Not from inside this view, which closing gives up.
                        window.defer(cx, |window, cx| _ = overlay::close(window, cx));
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
        let fields: Vec<_> = self
            .inputs
            .iter()
            .enumerate()
            .map(|(i, (label, _, state))| {
                text_field(("field", i), state, label.clone(), cx).error(self.error.is_some())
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
                button("submit", self.form.action.clone(), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
            )
    }
}
