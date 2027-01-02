//! A question of the form that newcomers fill before moderators decide.

use crate::{
    i18n::{Text, Translate, admin as t, common},
    manage::picks::{lines, wrong},
    overlay,
};
use gpui_kit::{
    base::input::{InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};
use std::rc::Rc;
use turbocord_model::{FormField, FormFieldKind as Kind, form_limits as limits};
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, segmented, switch, text_area, text_field},
    icons::Glyph,
    overlay::{dialog, dialog_body},
    page::SettingRow,
};

const KINDS: [Kind; 3] = [Kind::Text, Kind::Paragraph, Kind::Choice];

pub fn kind(kind: &Kind) -> Text {
    match kind {
        Kind::Terms => t::RULES_LIST,
        Kind::Text => t::KIND_TEXT,
        Kind::Paragraph => t::KIND_PARAGRAPH,
        Kind::Choice => t::KIND_CHOICE,
        Kind::Unknown(_) => t::KIND_OTHER,
    }
}

pub fn glyph(kind: &Kind) -> Glyph {
    match kind {
        Kind::Terms => Glyph::CheckCircle,
        Kind::Text | Kind::Paragraph => Glyph::Note,
        Kind::Choice => Glyph::Poll,
        Kind::Unknown(_) => Glyph::Help,
    }
}

type Finish = Rc<dyn Fn(FormField, &mut Window, &mut App)>;

struct Question {
    field: FormField,
    new: bool,
    label: Entity<InputState>,
    choices: Entity<TextareaState>,
    done: Finish,
    _typed: [Subscription; 2],
}

/// Without a field, a new one.
pub fn open(
    field: Option<FormField>,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(FormField, &mut Window, &mut App) + 'static,
) {
    let new = field.is_none();
    let field = field.unwrap_or_else(|| FormField { field_type: Kind::Text, required: true, ..Default::default() });
    let view = cx.new(|cx| {
        let label = cx.new(|cx| InputState::new(window, cx).default_value(field.label.clone()));
        let choices = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8));
        let text = field.choices.as_ref().map(|c| c.join("\n")).unwrap_or_default();
        choices.update(cx, |c, cx| c.set_value(text, window, cx));
        let typed = [
            cx.subscribe(&label, |_: &mut Question, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&choices, |_, _, _: &InputEvent, cx| cx.notify()),
        ];
        Question { field, new, label, choices, done: Rc::new(done), _typed: typed }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).label, window);
}

impl Question {
    /// `None` while something is missing or too long.
    fn finished(&self, cx: &App) -> Option<FormField> {
        let mut field = self.field.clone();
        field.label = self.label.read(cx).value().trim().to_owned();
        let choices = lines(&self.choices.read(cx).value());
        let choosing = field.field_type == Kind::Choice;
        let sound =
            !choosing || !choices.is_empty() && wrong(&choices, limits::CHOICES, limits::CHOICE, cx.lang()).is_none();
        field.choices = choosing.then_some(choices);
        (sound && !field.label.is_empty()).then_some(field)
    }
}

impl Render for Question {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let finished = self.finished(cx);
        // What kind it is only matters before it is asked.
        let known = KINDS.contains(&self.field.field_type);
        let this = cx.weak_entity();
        let kinds = known.then(|| {
            segmented(
                "kind",
                cx.t(t::LOOK),
                KINDS.map(|k| (SharedString::from(k.name().to_owned()), cx.t(kind(&k)))),
                self.field.field_type.name().to_owned(),
                move |name: &SharedString, _: &mut Window, cx: &mut App| {
                    let chosen = KINDS.into_iter().find(|k| k.name() == name.as_ref());
                    let _ = this.update(cx, |this, cx| {
                        this.field.field_type = chosen.unwrap_or(Kind::Text);
                        cx.notify();
                    });
                },
                cx,
            )
        });
        let choices = (self.field.field_type == Kind::Choice).then(|| {
            let wrong = wrong(&lines(&self.choices.read(cx).value()), limits::CHOICES, limits::CHOICE, cx.lang());
            let area = text_area("choices", &self.choices, cx.t(t::CHOICES), cx).error(wrong.is_some());
            match wrong {
                Some(wrong) => area.supporting_text(wrong),
                None => area,
            }
        });
        let required = switch(
            "required",
            cx.t(t::REQUIRED),
            self.field.required,
            cx.listener(|this, on: &bool, _, cx| {
                this.field.required = *on;
                cx.notify();
            }),
        );
        let head = if self.new { t::ADD_QUESTION } else { t::EDIT_QUESTION };
        dialog("form-question", cx.t(head), |window, cx| _ = overlay::close(window, cx))
            .width(560.0)
            .content(
                dialog_body()
                    .child(text_field("label", &self.label, cx.t(t::QUESTION), cx).max_length(limits::LABEL))
                    .children(kinds.map(|k| div().flex().child(k)))
                    .children(choices)
                    .child(SettingRow::new(cx.t(t::REQUIRED)).control(required)),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(button("ok", cx.t(common::OK), Emphasis::Filled, cx).disabled(finished.is_none()).on_click(
                cx.listener(|this, _, window, cx| {
                    let Some(field) = this.finished(cx) else { return };
                    let done = this.done.clone();
                    window.defer(cx, move |window, cx| {
                        overlay::close(window, cx);
                        done(field, window, cx);
                    });
                }),
            ))
    }
}
