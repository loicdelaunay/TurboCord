//! A form an application asks to fill.

use crate::{
    chat::names,
    errors,
    i18n::{Translate, bots as t},
    overlay,
    popups::select::{self, Choices, Chosen},
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};
use gpui_kit_material::prelude::{CheckboxState, MaterialCheckbox, MaterialRadio};
use std::collections::HashMap;
use turbocord_core::Form;
use turbocord_model::component::{Component, SelectOption, TextInput};
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, text_area, text_field},
    interact::SelectBox,
    markdown::{Document, parse, render},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

enum Input {
    Line(Entity<InputState>),
    Text(Entity<TextareaState>),
    Menu(Choices, Chosen),
    /// One of several.
    Radio(Vec<SelectOption>, Option<String>),
    /// Any of several.
    Boxes(Vec<SelectOption>, Vec<String>, u32, u32),
    Box(bool),
    /// Files, not supported yet.
    File,
}

enum Part {
    Words(Document),
    Field {
        id: String,
        hint: SharedString,
        label: SharedString,
        detail: Option<SharedString>,
        required: bool,
        limits: (u32, u32),
        input: Input,
    },
}

struct AppForm {
    form: Form,
    parts: Vec<Part>,
    application: SharedString,
    problem: Option<SharedString>,
    busy: bool,
    scroll: ScrollHandle,
    typed: Vec<Subscription>,
}

pub fn open(form: Form, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| AppForm::new(form, window, cx));
    overlay::dialog(view.clone(), window, cx);
    let first = view.read(cx).parts.iter().find_map(|p| match p {
        Part::Field { input: Input::Line(state), .. } => Some(state.clone()),
        _ => None,
    });
    if let Some(first) = first {
        overlay::focus_field(&first, window);
    }
}

/// The field, and what tells when it changes.
fn text(input: &TextInput, window: &mut Window, cx: &mut Context<AppForm>) -> (Input, Subscription) {
    let value = input.value.clone().unwrap_or_default();
    fn changed(this: &mut AppForm, event: &InputEvent, cx: &mut Context<AppForm>) {
        if matches!(event, InputEvent::Change) {
            this.problem = None;
            cx.notify();
        }
    }
    if input.style == 2 {
        let state = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).default_value(value));
        let events = cx.subscribe(&state, |this, _, event: &InputEvent, cx| changed(this, event, cx));
        return (Input::Text(state), events);
    }
    let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
    let events = cx.subscribe(&state, |this, _, event: &InputEvent, cx| changed(this, event, cx));
    (Input::Line(state), events)
}

impl AppForm {
    fn new(form: Form, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let application = cx.core().read(|s| {
            let bot = s.user(form.channel.with(form.application));
            bot.map(|b| b.display_name().to_owned())
        });
        let mut this = Self {
            application: application.unwrap_or_else(|| form.title.clone()).into(),
            form,
            parts: Vec::new(),
            problem: None,
            busy: false,
            scroll: ScrollHandle::new(),
            typed: Vec::new(),
        };
        let fields = this.form.fields.clone();
        fields.iter().for_each(|f| this.read(f, None, window, cx));
        this
    }

    fn read(
        &mut self,
        component: &Component,
        label: Option<(SharedString, Option<SharedString>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (required, limits, input) = match component {
            Component::ActionRow(row) => return row.components.iter().for_each(|c| self.read(c, None, window, cx)),
            Component::Label(l) => {
                let label = (l.label.clone().into(), l.description.clone().map(Into::into));
                return l.component.iter().for_each(|c| self.read(c, Some(label.clone()), window, cx));
            }
            Component::TextDisplay(words) => return self.parts.push(Part::Words(parse(&words.content))),
            Component::TextInput(t) => {
                let limits = (t.min_length.unwrap_or(0), t.max_length.unwrap_or(4000));
                let (input, events) = text(t, window, cx);
                self.typed.push(events);
                (t.required.0, limits, input)
            }
            Component::RadioGroup(r) => {
                let first = r.options.iter().find(|o| o.default).map(|o| o.value.clone());
                (r.required.0, (1, 1), Input::Radio(r.options.clone(), first))
            }
            Component::CheckboxGroup(c) => {
                let ticked = c.options.iter().filter(|o| o.default).map(|o| o.value.clone()).collect();
                let min = c.min_values.unwrap_or(u32::from(c.required.0));
                let max = c.max_values.unwrap_or(c.options.len() as u32);
                (c.required.0, (min, max), Input::Boxes(c.options.clone(), ticked, min, max))
            }
            Component::Checkbox(c) => (false, (0, 1), Input::Box(c.default)),
            Component::FileUpload(f) => (f.required.0, (0, 0), Input::File),
            menu => {
                let Some(choices) = Choices::new(menu) else { return };
                let required = match menu {
                    Component::StringSelect(s) => s.required.0,
                    Component::UserSelect(s) => s.required.0,
                    Component::RoleSelect(s) => s.required.0,
                    Component::MentionableSelect(s) => s.required.0,
                    Component::ChannelSelect(s) => s.required.0,
                    _ => true,
                };
                let limits = (choices.min as u32, choices.max as u32);
                let chosen = choices.defaults(self.form.channel, cx);
                (required, limits, Input::Menu(choices, chosen))
            }
        };
        let Some(id) = component.custom_id().map(str::to_owned) else { return };
        let (own, hint) = match component {
            Component::TextInput(t) => (t.label.clone(), t.placeholder.clone()),
            _ => (None, None),
        };
        let hint = hint.unwrap_or_default().into();
        let (label, detail) = label.unwrap_or_else(|| (own.unwrap_or_default().into(), None));
        self.parts.push(Part::Field { id, hint, label, detail, required, limits, input });
    }

    /// Whether what was typed and chosen can leave.
    fn is_ready(&self, cx: &App) -> bool {
        let fits = |text: &str, required: bool, (min, max): (u32, u32)| {
            let length = text.chars().count() as u32;
            (length == 0 && !required) || (length >= min.max(1) && length <= max)
        };
        !self.busy
            && self.parts.iter().all(|part| match part {
                Part::Words(_) => true,
                Part::Field { required, limits, input, .. } => match input {
                    Input::Line(state) => fits(&state.read(cx).value(), *required, *limits),
                    Input::Text(state) => fits(&state.read(cx).value(), *required, *limits),
                    Input::Menu(choices, chosen) => {
                        (chosen.is_empty() && !required) || chosen.len() >= choices.min.max(1)
                    }
                    Input::Radio(_, chosen) => !required || chosen.is_some(),
                    Input::Boxes(_, ticked, min, max) => {
                        (ticked.is_empty() && !required) || (*min as usize..=*max as usize).contains(&ticked.len())
                    }
                    Input::Box(_) => true,
                    Input::File => !required,
                },
            })
    }

    fn answers(&self, cx: &App) -> HashMap<String, Vec<String>> {
        let answer = |part: &Part| {
            let Part::Field { id, input, .. } = part else { return None };
            let values = match input {
                Input::Line(state) => vec![state.read(cx).value().to_string()],
                Input::Text(state) => vec![state.read(cx).value().to_string()],
                Input::Menu(_, chosen) => chosen.iter().map(|(value, _)| value.clone()).collect(),
                Input::Radio(_, chosen) => chosen.iter().cloned().collect(),
                Input::Boxes(_, ticked, ..) => ticked.clone(),
                Input::Box(true) => vec!["true".into()],
                Input::Box(false) | Input::File => Vec::new(),
            };
            Some((id.clone(), values))
        };
        self.parts.iter().filter_map(answer).collect()
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        self.busy = true;
        cx.notify();
        let (core, form) = (cx.core().clone(), self.form.clone());
        let components = form.answer(&self.answers(cx));
        cx.spawn_in(window, async move |this, cx| {
            let sent = core.submit_form(&form, components).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match sent {
                    Ok(()) => window.defer(cx, |window, cx| _ = overlay::close(window, cx)),
                    // What was typed stays there, to try again.
                    Err(e) => this.problem = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Changes the answer of a field.
    fn change(&mut self, index: usize, f: impl FnOnce(&mut Input), cx: &mut Context<Self>) {
        if let Some(Part::Field { input, .. }) = self.parts.get_mut(index) {
            f(input);
            self.problem = None;
            cx.notify();
        }
    }

    fn part(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let channel = self.form.channel;
        let (hint, label, detail, required, limits, input) = match &self.parts[index] {
            Part::Words(words) => return render(("words", index), words, &names(channel), None).into_any_element(),
            Part::Field { hint, label, detail, required, limits, input, .. } => {
                (hint, label, detail, *required, *limits, input)
            }
        };
        let this = cx.weak_entity();
        let control = match input {
            // Material fields carry their own label.
            Input::Line(state) => {
                let field = text_field(("field", index), state, label.clone(), cx).required(required);
                field.placeholder(hint.clone()).max_length(limits.1 as usize).into_any_element()
            }
            Input::Text(state) => {
                let field = text_area(("field", index), state, label.clone(), cx).required(required);
                field.placeholder(hint.clone()).max_length(limits.1 as usize).into_any_element()
            }
            Input::Menu(choices, chosen) => {
                let names: Vec<_> = chosen.iter().map(|(_, l)| l.to_string()).collect();
                let hint = choices.hint.clone().unwrap_or_else(|| cx.t(t::SELECT));
                let text = if names.is_empty() { hint } else { names.join(", ").into() };
                let (choices, chosen) = (choices.clone(), chosen.clone());
                SelectBox::new(("field", index), text, !names.is_empty())
                    .on_click(move |e, window, cx| {
                        let this = this.clone();
                        let done = move |picked: Chosen, _: &mut Window, cx: &mut App| {
                            let _ = this.update(cx, |this, cx| {
                                this.change(
                                    index,
                                    |input| {
                                        if let Input::Menu(_, chosen) = input {
                                            *chosen = picked;
                                        }
                                    },
                                    cx,
                                );
                            });
                        };
                        select::open(channel, choices.clone(), chosen.clone(), e.position(), window, cx, done);
                    })
                    .into_any_element()
            }
            Input::Radio(options, chosen) => {
                let rows = options.iter().enumerate().map(|(i, option)| {
                    let (this, value) = (this.clone(), option.value.clone());
                    MaterialRadio::new(("radio", i), option.label.clone())
                        .visible_label(true)
                        .selected(chosen.as_ref() == Some(&option.value))
                        .on_change(move |_, _, cx| {
                            let value = value.clone();
                            let _ = this.update(cx, |this, cx| {
                                this.change(
                                    index,
                                    |input| {
                                        if let Input::Radio(_, chosen) = input {
                                            *chosen = Some(value);
                                        }
                                    },
                                    cx,
                                );
                            });
                        })
                });
                div().id(("field", index)).flex().flex_col().children(rows.collect::<Vec<_>>()).into_any_element()
            }
            Input::Boxes(options, ticked, _, max) => {
                let full = ticked.len() >= *max as usize;
                let rows = options.iter().enumerate().map(|(i, option)| {
                    let (this, value) = (this.clone(), option.value.clone());
                    let on = ticked.contains(&option.value);
                    MaterialCheckbox::new(("box", i), option.label.clone())
                        .checked(on)
                        .show_label(true)
                        .disabled(full && !on)
                        .on_change(move |state, _, cx| {
                            let (on, value) = (*state == CheckboxState::Checked, value.clone());
                            let _ = this.update(cx, |this, cx| {
                                this.change(
                                    index,
                                    |input| {
                                        if let Input::Boxes(_, ticked, ..) = input {
                                            ticked.retain(|v| *v != value);
                                            ticked.extend(on.then_some(value));
                                        }
                                    },
                                    cx,
                                );
                            });
                        })
                });
                div().id(("field", index)).flex().flex_col().children(rows.collect::<Vec<_>>()).into_any_element()
            }
            Input::Box(on) => {
                return MaterialCheckbox::new(("field", index), label.clone())
                    .checked(*on)
                    .show_label(true)
                    .on_change(move |state, _, cx| {
                        let on = *state == CheckboxState::Checked;
                        let _ = this.update(cx, |this, cx| this.change(index, |input| *input = Input::Box(on), cx));
                    })
                    .into_any_element();
            }
            Input::File => div().type_scale(Type::Small).text_color(muted).child(cx.t(t::NO_FILES)).into_any_element(),
        };
        let own_label = matches!(input, Input::Line(..) | Input::Text(..));
        let title = (!own_label && !label.is_empty()).then(|| {
            let star = if required { " *" } else { "" };
            div().type_scale(Type::Label).child(format!("{label}{star}"))
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(4.0))
            .children(title)
            .children(detail.clone().map(|d| div().type_scale(Type::Small).text_color(muted).child(d)))
            .child(control)
            .into_any_element()
    }
}

impl Render for AppForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.is_ready(cx);
        let parts: Vec<_> = (0..self.parts.len()).map(|i| self.part(i, cx)).collect();
        let warning = div()
            .type_scale(Type::Small)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .child(t::form_by(cx.lang(), &self.application));
        let problem =
            self.problem.clone().map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
        dialog("app-form", self.form.title.clone(), |window, cx| _ = overlay::close(window, cx))
            .width(520.0)
            // A press next to it must not lose what was typed.
            .dismiss_on_scrim(false)
            .track_body_scroll(&self.scroll)
            .content(dialog_body().gap(px(cx.ui().metrics().padding)).child(warning).children(parts).children(problem))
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
