//! The rules to accept before writing, and the other questions of the same form.

use super::{rules_question as question, served::has_feature};
use crate::{
    bridge::follow,
    i18n::{Translate, admin as t, manage as mt},
    manage::{
        draft::{self, Draft, Drafted},
        picks::{problem, title},
        widgets::{Loaded, card, concerns, field_gap, hint},
    },
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, TextareaState},
    prelude::*,
    *,
};
use turbocord_core::{Key, client::VerificationEdit};
use turbocord_model::{FormField, FormFieldKind, MemberVerification, form_limits as limits};
use turbocord_ui::{
    UiExt,
    base::{IconBtn, Tone},
    controls::{Emphasis, button, switch, text_area},
    icons::{Glyph, icon},
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

/// The one that turns the form on. It is changed with the form, not with the others.
const ON: &str = "MEMBER_VERIFICATION_GATE_ENABLED";
/// Moderators decide of each newcomer: questions other than the rules take it.
const APPLICATIONS: &str = "MEMBER_VERIFICATION_MANUAL_APPROVAL";

struct Line {
    text: Entity<TextareaState>,
    _typed: Subscription,
}

pub struct Rules {
    guild: Key,
    known: Loaded<MemberVerification>,
    /// Whether it is on for the server, and here.
    on: bool,
    enabled: bool,
    about: Entity<TextareaState>,
    rules: Vec<Line>,
    /// The fields that are not rules, in their order.
    others: Vec<FormField>,
    draft: Draft,
    _subscriptions: Vec<Subscription>,
}

/// The form with these rules. What else is known of the field that held them stays.
fn form(known: &[FormField], rules: Vec<String>, others: &[FormField], label: &str) -> Vec<FormField> {
    let mut terms = known.iter().find(|f| f.field_type == FormFieldKind::Terms).cloned().unwrap_or_else(|| FormField {
        label: label.to_owned(),
        required: true,
        ..Default::default()
    });
    let first = known.iter().position(|f| f.field_type == FormFieldKind::Terms).unwrap_or(0);
    let mut fields = others.to_vec();
    if !rules.is_empty() {
        terms.values = Some(rules);
        fields.insert(first.min(fields.len()), terms);
    }
    fields
}

fn split(fields: &[FormField]) -> (Vec<String>, Vec<FormField>) {
    let (terms, others): (Vec<_>, Vec<_>) = fields.iter().cloned().partition(|f| f.field_type == FormFieldKind::Terms);
    (terms.into_iter().next().and_then(|t| t.values).unwrap_or_default(), others)
}

impl Rules {
    pub fn new(guild: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let about = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 5));
        let subscriptions = vec![
            cx.subscribe(&about, |_, _, _: &InputEvent, cx| cx.notify()),
            follow(cx, move |this: &mut Self, batch, cx| {
                if concerns(batch, guild) {
                    let on = has_feature(guild, ON, cx);
                    if this.enabled == this.on {
                        this.enabled = on;
                    }
                    this.on = on;
                    cx.notify();
                }
            }),
        ];
        let on = has_feature(guild, ON, cx);
        let this = Self {
            guild,
            known: Loaded::Waiting,
            on,
            enabled: on,
            about,
            rules: Vec::new(),
            others: Vec::new(),
            draft: Draft::default(),
            _subscriptions: subscriptions,
        };
        this.load(window, cx);
        this
    }

    fn load(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn_in(window, async move |this, cx| {
            let result = core.member_verification(guild).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.known = Loaded::from(result, cx);
                this.reset(window, cx);
            });
        })
        .detach();
    }

    fn line(text: String, window: &mut Window, cx: &mut Context<Self>) -> Line {
        let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 5));
        field.update(cx, |f, cx| f.set_value(text, window, cx));
        let typed = cx.subscribe(&field, |_, _, _: &InputEvent, cx| cx.notify());
        Line { text: field, _typed: typed }
    }

    fn written(&self, cx: &App) -> Vec<String> {
        let read = |l: &Line| l.text.read(cx).value().trim().to_owned();
        self.rules.iter().map(read).filter(|r| !r.is_empty()).collect()
    }

    fn edit(&self, cx: &App) -> Option<VerificationEdit> {
        let known = self.known.ready()?;
        let about = Some(self.about.read(cx).value().trim().to_owned()).filter(|a| !a.is_empty());
        let fields = form(&known.form_fields, self.written(cx), &self.others, t::TERMS_LABEL.get(cx.lang()));
        let edit = VerificationEdit {
            enabled: (self.enabled != self.on).then_some(self.enabled),
            form_fields: (fields != known.form_fields).then_some(fields),
            description: (about != known.description.clone().filter(|d| !d.is_empty())).then_some(about),
        };
        (edit.enabled.is_some() || edit.form_fields.is_some() || edit.description.is_some()).then_some(edit)
    }

    fn ask(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let field = index.and_then(|i| self.others.get(i)).cloned();
        let this = cx.weak_entity();
        question::open(field, window, cx, move |field, _, cx| {
            let _ = this.update(cx, |this, cx| {
                match index.and_then(|i| this.others.get_mut(i)) {
                    Some(known) => *known = field,
                    None => this.others.push(field),
                }
                cx.notify();
            });
        });
    }

    fn rule(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let line = &self.rules[index];
        let too_long = line.text.read(cx).value().chars().count() > limits::RULE;
        let order = [
            (Glyph::ChevronUp, t::MOVE_UP, index.checked_sub(1)),
            (Glyph::ChevronDown, t::MOVE_DOWN, Some(index + 1).filter(|i| *i < self.rules.len())),
        ];
        let moves: Vec<_> = order
            .into_iter()
            .enumerate()
            .map(|(i, (glyph, label, other))| {
                IconBtn::new(("move", i), glyph, cx.t(label)).disabled(other.is_none()).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(other) = other {
                            this.rules.swap(index, other);
                        }
                        cx.notify();
                    },
                ))
            })
            .collect();
        div()
            .id(("rule", index))
            .flex()
            .items_center()
            .w_full()
            .gap(px(m.gap * 0.5))
            .child(
                div().flex_1().min_w_0().child(
                    text_area("text", &line.text, t::rule(cx.lang(), index + 1), cx)
                        .error(too_long)
                        .max_length(limits::RULE),
                ),
            )
            .children(moves)
            .child(IconBtn::new("remove", Glyph::Delete, cx.t(mt::REMOVE)).tone(Tone::Danger).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.rules.remove(index);
                    cx.notify();
                },
            )))
            .into_any_element()
    }

    fn other(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let field = &self.others[index];
        let name: SharedString = field.label.clone().into();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        card(cx)
            .id(("other", index))
            .child(icon(question::glyph(&field.field_type), px(m.icon_small)).text_color(muted))
            .child(
                div()
                    .id("open")
                    .role(Role::Button)
                    .aria_label(name.clone())
                    .tab_index(0)
                    .cursor_pointer()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().type_scale(Type::Label).child(name))
                    .child(
                        div().type_scale(Type::Small).text_color(muted).child(cx.t(question::kind(&field.field_type))),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.ask(Some(index), window, cx))),
            )
            .child(IconBtn::new("remove", Glyph::Delete, cx.t(mt::REMOVE)).tone(Tone::Danger).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.others.remove(index);
                    cx.notify();
                },
            )))
            .into_any_element()
    }
}

impl Drafted for Rules {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(edit), guild) = (self.edit(cx), self.guild) else { return };
        if self.enabled && self.written(cx).is_empty() && self.others.is_empty() {
            self.draft.error = Some(cx.t(t::NEEDS_RULE));
            return cx.notify();
        }
        let turned = edit.enabled;
        draft::run(
            self,
            window,
            cx,
            |core| async move { core.edit_member_verification(guild, edit).await },
            move |this, new, window, cx| {
                this.known = Loaded::Ready(new);
                // The event that tells of it comes a moment later.
                this.on = turned.unwrap_or(this.on);
                this.reset(window, cx);
            },
        );
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.known.ready().cloned().unwrap_or_default();
        let (rules, others) = split(&known.form_fields);
        self.enabled = self.on;
        self.about.update(cx, |a, cx| a.set_value(known.description.unwrap_or_default(), window, cx));
        self.rules = rules.into_iter().map(|rule| Self::line(rule, window, cx)).collect();
        self.others = others;
        cx.notify();
    }
}

impl Render for Rules {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let bar = draft::bar(self, self.edit(cx).is_some(), window, cx);
        let page = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            // Room for the bar of unsaved changes.
            .pb(px(72.0))
            .child(hint(cx.t(t::RULES_INTRO)));
        if let Some(waiting) = self.known.placeholder(cx.listener(|this, _, window, cx| this.load(window, cx)), cx) {
            return page.child(waiting);
        }
        let enabled = switch(
            "enabled",
            cx.t(t::RULES_ON),
            self.enabled,
            cx.listener(|this, on: &bool, _, cx| {
                this.enabled = *on;
                cx.notify();
            }),
        );
        let on = SettingRow::new(cx.t(t::RULES_ON)).detail(cx.t(t::RULES_ON_D)).control(enabled).into_any_element();
        let rules: Vec<_> = (0..self.rules.len()).map(|i| self.rule(i, cx)).collect();
        let add = (self.rules.len() < limits::RULES).then(|| {
            button("add-rule", cx.t(t::ADD_RULE), Emphasis::Tonal, cx).on_click(cx.listener(|this, _, window, cx| {
                let line = Self::line(String::new(), window, cx);
                line.text.update(cx, |text, cx| text.focus(window, cx));
                this.rules.push(line);
                cx.notify();
            }))
        });
        let missing = self.enabled && self.written(cx).is_empty() && self.others.is_empty();
        let applies = has_feature(self.guild, APPLICATIONS, cx);
        let others: Vec<_> = (0..self.others.len()).map(|i| self.other(i, cx)).collect();
        let full = self.others.len() + usize::from(!self.rules.is_empty()) >= limits::FIELDS;
        let ask = (applies && !full).then(|| {
            div().flex().child(
                button("ask", cx.t(t::ADD_QUESTION), Emphasis::Tonal, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.ask(None, window, cx))),
            )
        });
        let column = || div().flex().flex_col().w_full().gap(px(m.gap * 1.25));
        page.child(setting_group(None, [on], cx))
            .child(text_area("about", &self.about, cx.t(t::RULES_ABOUT), cx).max_length(limits::DESCRIPTION))
            .child(
                column()
                    .child(title(t::RULES_LIST, cx))
                    .children(rules)
                    .when(missing, |d| d.child(problem(cx.t(t::NEEDS_RULE))))
                    .child(div().flex().children(add)),
            )
            .child(
                column()
                    .child(title(t::OTHER_QUESTIONS, cx))
                    .child(hint(cx.t(t::OTHER_QUESTIONS_D)))
                    .children(others)
                    .children(ask),
            )
            .children(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn rules_go_back_where_they_were() {
        let ask = FormField { field_type: FormFieldKind::Text, label: "Why?".into(), ..Default::default() };
        let mut terms =
            FormField { label: "Our rules".into(), values: Some(vec!["Be kind".into()]), ..Default::default() };
        terms.others.insert("automations".into(), serde_json::Value::Null);
        let known = vec![ask.clone(), terms.clone()];
        let (rules, others) = split(&known);
        assert_eq!((rules.len(), others.len()), (1, 1));
        assert_eq!(form(&known, rules, &others, "x"), known, "nothing was changed");

        let changed = form(&known, vec!["Be kind".into(), "No spam".into()], &others, "x");
        assert_eq!(changed[1].values.as_ref().unwrap().len(), 2);
        assert_eq!((changed[1].label.as_str(), changed[1].others.len()), ("Our rules", 1));
        assert_eq!(form(&known, vec![], &others, "x"), others);
        let first = form(&[], vec!["Be kind".into()], &[], "Read them");
        assert!(first[0].required && first[0].label == "Read them");
    }
}
