//! The questions of a guild, one after the other for who arrives, or all at once.

use crate::{
    i18n::{Translate, arrival as t, common},
    manage::{
        choose::{self, Choice, Look},
        guild::draw_emoji,
        screen,
        widgets::{Loaded, hint, select},
    },
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::collections::BTreeSet;
use turbocord_core::{Key, Snowflake, client::OnboardingAnswers, clock, state::Waiting};
use turbocord_model::{Onboarding, OnboardingOption, OnboardingPrompt};
use turbocord_ui::{
    Label, UiExt,
    base::{IconBtn, Tone, tag},
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub struct Questions {
    guild: Key,
    known: Loaded<Onboarding>,
    chosen: BTreeSet<Snowflake>,
    /// The question on screen, for who arrives.
    step: Option<usize>,
    /// Our answers are on their way, and whether they changed since.
    sending: Option<bool>,
    scroll: ScrollHandle,
}

/// Takes an option or leaves it. Where a single one is possible it replaces the others, and a
/// required question keeps its last answer.
fn toggle(chosen: &mut BTreeSet<Snowflake>, prompt: &OnboardingPrompt, option: Snowflake, keeps_last: bool) {
    if chosen.contains(&option) {
        let others = prompt.options.iter().any(|o| o.id != option && chosen.contains(&o.id));
        if others || !(keeps_last && prompt.required) {
            chosen.remove(&option);
        }
        return;
    }
    if prompt.single_select {
        prompt.options.iter().for_each(|o| _ = chosen.remove(&o.id));
    }
    chosen.insert(option);
}

fn is_answered(chosen: &BTreeSet<Snowflake>, prompt: &OnboardingPrompt) -> bool {
    prompt.options.iter().any(|o| chosen.contains(&o.id))
}

/// Everything shown until now counts as seen.
fn answers(known: &Onboarding, chosen: &BTreeSet<Snowflake>, now: u64) -> OnboardingAnswers {
    let mut seen = (known.onboarding_prompts_seen.clone(), known.onboarding_responses_seen.clone());
    for prompt in &known.prompts {
        seen.0.insert(prompt.id, now);
        seen.1.extend(prompt.options.iter().map(|o| (o.id, now)));
    }
    OnboardingAnswers { options: chosen.iter().copied().collect(), prompts_seen: seen.0, options_seen: seen.1 }
}

impl Questions {
    pub fn arriving(guild: Key, known: Onboarding, _: &mut Context<Self>) -> Self {
        let chosen = known.responses.iter().copied().collect();
        let known = Loaded::Ready(known);
        Self { guild, known, chosen, step: Some(0), sending: None, scroll: ScrollHandle::new() }
    }

    pub fn later(guild: Key, cx: &mut Context<Self>) -> Self {
        let this = Self {
            guild,
            known: Loaded::Waiting,
            chosen: BTreeSet::new(),
            step: None,
            sending: None,
            scroll: ScrollHandle::new(),
        };
        this.load(cx);
        this
    }

    fn load(&self, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn(async move |this, cx| {
            let result = core.onboarding(guild).await;
            let _ = this.update(cx, |this, cx| {
                this.known = Loaded::from(result, cx);
                this.chosen = this.known.ready().map(|k| k.responses.iter().copied().collect()).unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    /// Those that can be answered: on arrival, only those meant for it.
    fn shown(&self) -> Vec<OnboardingPrompt> {
        let all = self.known.ready().into_iter().flat_map(|k| &k.prompts);
        all.filter(|p| !p.options.is_empty() && (self.step.is_none() || p.in_onboarding)).cloned().collect()
    }

    fn choose(&mut self, prompt: &OnboardingPrompt, option: Snowflake, cx: &mut Context<Self>) {
        toggle(&mut self.chosen, prompt, option, self.step.is_none());
        if self.step.is_none() {
            self.keep(cx);
        }
        cx.notify();
    }

    /// Sends what is chosen at once, then what was chosen meanwhile, even once the page is closed.
    fn keep(&mut self, cx: &mut Context<Self>) {
        if self.sending.is_some() {
            self.sending = Some(true);
            return;
        }
        self.sending = Some(false);
        let (this, core, guild) = (cx.entity(), cx.core().clone(), self.guild);
        cx.spawn(async move |_, cx| {
            loop {
                let Some((sent, body)) = this.read_with(cx, |this, _| {
                    let known = this.known.ready()?;
                    Some((this.chosen.clone(), answers(known, &this.chosen, clock::now_ms())))
                }) else {
                    return;
                };
                let result = core.answer_onboarding(guild, body).await;
                let more = this.update(cx, |this, cx| {
                    let more = this.sending == Some(true);
                    this.sending = more.then_some(false);
                    match result {
                        Ok(()) => {
                            if let Some(known) = this.known.ready_mut() {
                                known.responses = sent.into_iter().collect();
                            }
                        }
                        Err(e) => {
                            // As the server has them.
                            this.sending = None;
                            this.chosen =
                                this.known.ready().map(|k| k.responses.iter().copied().collect()).unwrap_or_default();
                            overlay::toast(crate::errors::describe(&e, cx.lang()), cx);
                        }
                    }
                    cx.notify();
                    this.sending.is_some()
                });
                if !more {
                    return;
                }
            }
        })
        .detach();
    }

    /// The last question was answered.
    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(body) = self.known.ready().map(|k| answers(k, &self.chosen, clock::now_ms())) else { return };
        if self.sending.is_some() {
            return;
        }
        self.sending = Some(false);
        cx.notify();
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn_in(window, async move |this, cx| {
            let result = core.answer_onboarding(guild, body).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                cx.notify();
                match result {
                    Ok(()) => {
                        screen::close(window, cx);
                        // The rules come last, as what remains to do.
                        if cx.core().read(|s| s.waiting(guild)) == Some(Waiting::Rules) {
                            window.defer(cx, move |window, cx| super::read_rules(guild, window, cx));
                        } else {
                            overlay::toast(cx.t(t::ANSWERED), cx);
                        }
                    }
                    Err(e) => overlay::toast(crate::errors::describe(&e, cx.lang()), cx),
                }
            });
        })
        .detach();
    }

    fn go(&mut self, step: usize, cx: &mut Context<Self>) {
        self.step = Some(step);
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    // ---- Drawing ----

    fn option(&self, prompt: &OnboardingPrompt, option: &OnboardingOption, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let chosen = self.chosen.contains(&option.id);
        let name: SharedString = option.title.clone().into();
        let (asked, id) = (prompt.clone(), option.id);
        let (container, content) = if chosen {
            (ColorRole::SECONDARY_CONTAINER, ColorRole::ON_SECONDARY_CONTAINER)
        } else {
            (ColorRole::SURFACE_CONTAINER_HIGHEST, ColorRole::ON_SURFACE)
        };
        let mark = match (chosen, prompt.single_select) {
            (true, _) => Some(icon(Glyph::CheckCircle, px(m.icon_small + 2.0)).text_color(color(ColorRole::PRIMARY))),
            (false, _) => None,
        };
        let role = if prompt.single_select { Role::RadioButton } else { Role::CheckBox };
        let description = option.description.clone().filter(|d| !d.trim().is_empty());
        div()
            .id(("option", id.0))
            .role(role)
            .aria_label(name.clone())
            .aria_selected(chosen)
            .tab_index(0)
            .flex()
            .items_center()
            .flex_1()
            .min_w(px(260.0))
            .min_h(px(56.0))
            .gap(px(m.gap * 1.25))
            .px(px(m.padding))
            .py(px(m.gap))
            .rounded(cx.ui().radius(14.0))
            .border_2()
            .border_color(if chosen { color(ColorRole::PRIMARY).into() } else { Hsla::transparent_black() })
            .bg(color(container))
            .text_color(color(content))
            .cursor_pointer()
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.16)))
            .children(draw_emoji(self.guild, option.emoji.as_ref(), 26.0, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_scale(Type::Label).child(name))
                    .children(description.map(|d| div().type_scale(Type::Small).opacity(0.8).child(d))),
            )
            .child(div().flex_none().w(px(m.icon_small + 2.0)).children(mark))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(&asked, id, cx)))
            .into_any_element()
    }

    /// For questions with many answers: what is chosen, and a list with a search field.
    fn list(&self, prompt: &OnboardingPrompt, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let chosen: Vec<_> = prompt.options.iter().filter(|o| self.chosen.contains(&o.id)).collect();
        let shown = match chosen[..] {
            [one] if prompt.single_select => Choice::new(one.id.0, one.title.clone(), Look::Plain),
            _ => Choice::new(0, cx.t(t::CHOOSE), Look::Plain),
        };
        let asked = prompt.clone();
        let select =
            select(("list", prompt.id.0), &shown, cx).on_click(cx.listener(move |_, e: &ClickEvent, window, cx| {
                let (this, asked) = (cx.weak_entity(), asked.clone());
                let options = asked.options.clone();
                let list = move |_: &App| {
                    options
                        .iter()
                        .map(|o| {
                            let emoji = o.emoji.as_ref().filter(|e| e.id.is_none_or(|id| id.0 == 0));
                            let emoji = emoji.and_then(|e| e.name.clone()).filter(|n| !n.is_empty());
                            let label = emoji.map_or_else(|| o.title.clone(), |e| format!("{e} {}", o.title));
                            let detail = o.description.clone().filter(|d| !d.is_empty()).map(Into::into);
                            Choice { detail, ..Choice::new(o.id.0, label, Look::Plain) }
                        })
                        .collect()
                };
                choose::open(e.position(), list, window, cx, move |id, _, cx| {
                    let _ = this.update(cx, |this, cx| this.choose(&asked, Snowflake(id), cx));
                });
            }));
        let several = (!prompt.single_select).then(|| {
            let cards: Vec<_> = chosen.into_iter().map(|o| self.option(prompt, o, cx)).collect();
            div().flex().flex_wrap().gap(px(m.gap)).children(cards)
        });
        div().flex().flex_col().w_full().gap(px(m.gap)).child(select).children(several)
    }

    fn question(&self, prompt: &OnboardingPrompt, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let seen = self.known.ready().map(|k| &k.onboarding_prompts_seen);
        // Where the server says nothing of it, everything would be new.
        let new = self.step.is_none() && seen.is_some_and(|s| !s.is_empty() && !s.contains_key(&prompt.id));
        let content = if prompt.kind == 1 {
            self.list(prompt, cx)
        } else {
            let options: Vec<_> = prompt.options.iter().map(|o| self.option(prompt, o, cx)).collect();
            div().flex().flex_wrap().w_full().gap(px(m.gap)).children(options)
        };
        let big = self.step.is_some();
        div()
            .id(("question", prompt.id.0))
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.gap))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
                    .child(
                        div()
                            .min_w_0()
                            .type_scale(if big { Type::Headline } else { Type::Title })
                            .child(prompt.title.clone()),
                    )
                    .when(prompt.required, |d| {
                        let (container, content) = (ColorRole::TERTIARY_CONTAINER, ColorRole::ON_TERTIARY_CONTAINER);
                        d.child(tag(cx.t(t::REQUIRED), container, content))
                    })
                    .when(new, |d| d.child(tag(cx.t(t::NEW), ColorRole::PRIMARY, ColorRole::ON_PRIMARY))),
            )
            .child(hint(cx.t(if prompt.single_select { t::ONE } else { t::SEVERAL })).type_scale(Type::Small))
            .child(content)
            .into_any_element()
    }

    /// How far one is, and the buttons to go on.
    fn steps(&self, step: usize, prompts: &[OnboardingPrompt], cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let count = prompts.len();
        let answered = prompts.get(step).is_some_and(|p| is_answered(&self.chosen, p));
        let blocked = prompts.get(step).is_some_and(|p| p.required) && !answered;
        let last = step + 1 >= count;
        let label = if last {
            t::FINISH
        } else if answered {
            t::NEXT
        } else {
            t::SKIP
        };
        let emphasis = if answered || last { Emphasis::Filled } else { Emphasis::Tonal };
        let label = if blocked && !last { t::NEXT } else { label };
        let back = (step > 0).then(|| {
            button("back", cx.t(common::BACK), Emphasis::Text, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.go(step - 1, cx)))
        });
        let on = button("next", cx.t(label), emphasis, cx).disabled(blocked || self.sending.is_some()).on_click(
            cx.listener(move |this, _, window, cx| if last { this.finish(window, cx) } else { this.go(step + 1, cx) }),
        );
        let dots: Vec<_> = (0..count)
            .map(|i| {
                let role = if i <= step { ColorRole::PRIMARY } else { ColorRole::OUTLINE_VARIANT };
                div().h(px(4.0)).flex_1().max_w(px(64.0)).rounded_full().bg(color(role))
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.padding))
            .child(div().flex().w_full().gap(px(6.0)).children(dots))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap))
                    .child(hint(t::step(cx.lang(), step + 1, count)).type_scale(Type::Small))
                    .child(div().flex_1())
                    .children(back)
                    .child(on),
            )
    }
}

impl Render for Questions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let name = cx.core().read(|s| s.guild(self.guild).map(|g| g.info.name.clone())).unwrap_or_default();
        let prompts = self.shown();
        let waiting = self.known.placeholder(cx.listener(|this, _, _, cx| this.load(cx)), cx);
        let title = match self.step {
            Some(_) => t::welcome(cx.lang(), name).into(),
            None => cx.t(t::CHANNELS_AND_ROLES),
        };
        let (questions, below): (Vec<_>, _) = match self.step {
            Some(step) => {
                let one = prompts.get(step).map(|p| self.question(p, cx));
                (one.into_iter().collect(), Some(self.steps(step, &prompts, cx)))
            }
            None => (prompts.iter().map(|p| self.question(p, cx)).collect(), None),
        };
        let none = (waiting.is_none() && questions.is_empty())
            .then(|| EmptyState::new(Glyph::HandWave, cx.t(t::NO_QUESTIONS)));
        let intro = self.step.is_none().then(|| hint(cx.t(t::CHANNELS_AND_ROLES_D)));
        let close = match self.step {
            Some(_) => button("close", cx.t(t::NOT_NOW), Emphasis::Text, cx)
                .on_click(|_, window, cx| screen::close(window, cx))
                .into_any_element(),
            None => IconBtn::new("close", Glyph::Close, cx.tr(Label::Close))
                .tone(Tone::Tonal)
                .on_click(|_, window, cx| screen::close(window, cx))
                .into_any_element(),
        };
        div()
            .id("arrival")
            .flex()
            .size_full()
            .justify_center()
            .items_start()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(color(ColorRole::SURFACE))
            .text_color(color(ColorRole::ON_SURFACE))
            .on_key_down(|event, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    screen::close(window, cx);
                }
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(px(760.0))
                    .p(px(m.padding * 1.5))
                    .gap(px(m.padding * 1.5))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(m.gap))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    // On arrival the question is what matters.
                                    .map(|d| match self.step {
                                        Some(_) => d.type_scale(Type::Title).text_color(color(ColorRole::PRIMARY)),
                                        None => d.type_scale(Type::Headline),
                                    })
                                    .child(title),
                            )
                            .child(close),
                    )
                    .children(intro)
                    .children(waiting)
                    .children(questions)
                    .children(none)
                    .children(below),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::*;
    use core::prelude::v1::test;

    fn prompt(single_select: bool, required: bool) -> OnboardingPrompt {
        let options = (1..=3).map(|id| OnboardingOption { id: Snowflake(id), ..Default::default() }).collect();
        OnboardingPrompt { id: Snowflake(9), options, single_select, required, ..Default::default() }
    }

    fn after(prompt: &OnboardingPrompt, clicks: &[u64]) -> Vec<u64> {
        let mut chosen = BTreeSet::new();
        clicks.iter().for_each(|id| toggle(&mut chosen, prompt, Snowflake(*id), true));
        chosen.into_iter().map(|id| id.0).collect()
    }

    #[test]
    fn answers_replace_or_add() {
        assert_eq!(after(&prompt(false, false), &[1, 3, 1]), [3]);
        assert_eq!(after(&prompt(true, false), &[1, 3]), [3]);
        assert!(after(&prompt(true, false), &[1, 1]).is_empty());
        assert_eq!(after(&prompt(false, true), &[1, 2, 1, 2]), [2], "the last one stays");
    }

    #[test]
    fn what_was_shown_counts_as_seen() {
        let old = [(Snowflake(5), 1)].into();
        let known =
            Onboarding { prompts: vec![prompt(false, false)], onboarding_prompts_seen: old, ..Default::default() };
        let sent = answers(&known, &[Snowflake(2)].into(), 7);
        assert_eq!(sent.options, [Snowflake(2)]);
        assert_eq!(sent.prompts_seen, [(Snowflake(5), 1), (Snowflake(9), 7)].into());
        assert_eq!(sent.options_seen.len(), 3);
    }
}
