//! The rules of a guild, with a box to tick, and the questions its moderators ask.

use crate::{
    errors,
    i18n::{Translate, arrival as t},
    manage::{guild::option, picks::problem, widgets::Loaded},
    overlay,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};
use gpui_kit_material::prelude::{CheckboxState, MaterialCheckbox};
use turbocord_core::Key;
use turbocord_model::{FormField, FormFieldKind as Kind, JoinStatus, MemberVerification, form_limits as limits};
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, text_area, text_field},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

/// What is being answered, for each field of the form.
enum Answer {
    Agree(bool),
    Line(Entity<InputState>, #[expect(dead_code, reason = "kept as long as the field")] Subscription),
    Text(Entity<TextareaState>, #[expect(dead_code, reason = "kept as long as the field")] Subscription),
    Choice(Option<usize>),
    /// A kind of question that this version does not show.
    Unknown,
}

struct Rules {
    guild: Key,
    form: Loaded<MemberVerification>,
    answers: Vec<Answer>,
    error: Option<SharedString>,
    busy: bool,
}

pub fn open(guild: Key, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let this = Rules { guild, form: Loaded::Waiting, answers: Vec::new(), error: None, busy: false };
        this.load(window, cx);
        this
    });
    overlay::dialog(view, window, cx);
}

/// The field with what was answered, or nothing when something required is missing.
fn filled(field: &FormField, response: Option<serde_json::Value>) -> Option<FormField> {
    let missing = response.is_none() && field.required;
    (!missing).then(|| FormField { response, ..field.clone() })
}

impl Rules {
    fn load(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn_in(window, async move |this, cx| {
            let result = core.member_verification(guild).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let fields = result.as_ref().map(|f| f.form_fields.clone()).unwrap_or_default();
                this.answers = fields.iter().map(|f| Self::blank(f, window, cx)).collect();
                this.form = Loaded::from(result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn blank(field: &FormField, window: &mut Window, cx: &mut Context<Self>) -> Answer {
        let hint = field.placeholder.clone().unwrap_or_default();
        match field.field_type {
            Kind::Terms => Answer::Agree(false),
            Kind::Text => {
                let line = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
                let typed = cx.subscribe(&line, |_, _, _: &InputEvent, cx| cx.notify());
                Answer::Line(line, typed)
            }
            Kind::Paragraph => {
                let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).placeholder(hint));
                let typed = cx.subscribe(&text, |_, _, _: &InputEvent, cx| cx.notify());
                Answer::Text(text, typed)
            }
            Kind::Choice => Answer::Choice(None),
            Kind::Unknown(_) => Answer::Unknown,
        }
    }

    /// The form to send, once everything required is there.
    fn answered(&self, cx: &App) -> Option<MemberVerification> {
        let form = self.form.ready()?;
        let text = |text: SharedString| Some(text.trim().to_owned()).filter(|t| !t.is_empty()).map(Into::into);
        let fields = form.form_fields.iter().zip(&self.answers).map(|(field, answer)| {
            let response = match answer {
                Answer::Agree(on) => on.then(|| true.into()),
                Answer::Line(line, _) => text(line.read(cx).value()),
                Answer::Text(area, _) => text(area.read(cx).value()),
                Answer::Choice(chosen) => chosen.map(Into::into),
                Answer::Unknown => None,
            };
            filled(field, response)
        });
        Some(MemberVerification { form_fields: fields.collect::<Option<_>>()?, ..form.clone() })
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.answered(cx).filter(|_| !self.busy) else { return };
        self.busy = true;
        self.error = None;
        cx.notify();
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn_in(window, async move |this, cx| {
            let result = core.accept_rules(guild, form).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(request) => {
                        window.defer(cx, |window, cx| _ = overlay::close(window, cx));
                        let accepted = request.application_status == JoinStatus::Approved;
                        overlay::toast(cx.t(if accepted { t::ACCEPTED } else { t::SENT }), cx);
                    }
                    Err(e) => this.error = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn field(&self, index: usize, field: &FormField, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let head = |d: Div| {
            d.child(div().type_scale(Type::Label).child(field.label.clone())).children(
                field
                    .description
                    .clone()
                    .filter(|d| !d.is_empty())
                    .map(|d| div().type_scale(Type::Small).text_color(muted).child(d)),
            )
        };
        let column = div().flex().flex_col().w_full().gap(px(m.gap));
        match &self.answers[index] {
            Answer::Agree(on) => {
                let rules: Vec<_> = field
                    .values
                    .iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, rule)| {
                        div()
                            .flex()
                            .gap(px(m.gap * 1.25))
                            .child(
                                div()
                                    .flex_none()
                                    .min_w(px(20.0))
                                    .text_color(color(ColorRole::PRIMARY))
                                    .type_scale(Type::Label)
                                    .child(format!("{}.", i + 1)),
                            )
                            .child(div().flex_1().min_w_0().child(rule.clone()))
                    })
                    .collect();
                let this = cx.weak_entity();
                let agree = MaterialCheckbox::new(("agree", index), cx.t(t::AGREE))
                    .checked(*on)
                    .show_label(true)
                    .on_change(move |state, _, cx| {
                        let on = *state == CheckboxState::Checked;
                        let _ = this.update(cx, |this, cx| {
                            this.answers[index] = Answer::Agree(on);
                            cx.notify();
                        });
                    });
                column
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(m.gap * 1.25))
                            .p(px(m.padding))
                            .rounded(cx.ui().radius(14.0))
                            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                            .children(rules),
                    )
                    .child(agree)
            }
            Answer::Line(line, _) => {
                head(column).child(text_field(("line", index), line, cx.t(t::ANSWER), cx).max_length(limits::TEXT))
            }
            Answer::Text(area, _) => {
                head(column).child(text_area(("text", index), area, cx.t(t::ANSWER), cx).max_length(limits::PARAGRAPH))
            }
            Answer::Choice(chosen) => {
                let choices = field.choices.iter().flatten().enumerate().map(|(i, choice)| {
                    option(
                        ("choice", i),
                        choice.clone().into(),
                        None,
                        *chosen == Some(i),
                        cx,
                        cx.listener(move |this, _, _, cx| {
                            this.answers[index] = Answer::Choice(Some(i));
                            cx.notify();
                        }),
                    )
                });
                let choices: Vec<_> = choices.collect();
                head(column).child(div().id(("choices", index)).flex().flex_col().children(choices))
            }
            Answer::Unknown if field.required => head(column).child(problem(cx.t(t::FORM_UNKNOWN))),
            Answer::Unknown => column,
        }
    }
}

impl Render for Rules {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        let name = cx.core().read(|s| s.guild(self.guild).map(|g| g.info.name.clone())).unwrap_or_default();
        let waiting = self.form.placeholder(cx.listener(|this, _, window, cx| this.load(window, cx)), cx);
        let form = self.form.ready().cloned().unwrap_or_default();
        let fields: Vec<_> = form.form_fields.iter().enumerate().map(|(i, f)| self.field(i, f, cx)).collect();
        let about = form.description.filter(|d| !d.trim().is_empty());
        let ready = !self.busy && self.answered(cx).is_some();
        dialog("rules", cx.t(t::RULES_OF), |window, cx| _ = overlay::close(window, cx))
            .width(620.0)
            .content(
                dialog_body()
                    .child(
                        div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(t::rules_intro(cx.lang(), name)),
                    )
                    .children(about.map(|a| div().child(a)))
                    .children(waiting)
                    .children(fields)
                    .children(self.error.clone().map(problem)),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("submit", cx.t(t::SUBMIT), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn required_fields_are_answered() {
        let field = |required| FormField { required, ..Default::default() };
        assert!(filled(&field(true), None).is_none());
        assert_eq!(filled(&field(false), None).unwrap().response, None);
        assert_eq!(filled(&field(true), Some(0.into())).unwrap().response, Some(0.into()));
    }
}
