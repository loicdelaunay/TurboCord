//! The questions asked to newcomers, and the channels everyone follows from the start.

use super::{onboarding_question as question, served::has_feature};
use crate::{
    bridge::follow,
    i18n::{Text, Translate, admin as t, manage as mt},
    manage::{
        draft::{self, Draft, Drafted},
        picks::{Changed, What, picks, problem, title},
        widgets::{Loaded, card, concerns, field_gap, hint},
    },
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_core::{Key, client::OnboardingEdit};
use turbocord_model::{Onboarding, OnboardingPrompt};
use turbocord_ui::{
    UiExt,
    base::{IconBtn, Tone, tag},
    controls::{Emphasis, button, segmented, switch},
    icons::Glyph,
    page::{EmptyState, SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

/// A guild has at most this many channels: there is no limit of its own.
const CHANNELS: usize = 500;

pub struct Questions {
    guild: Key,
    /// As the server has them.
    known: Loaded<Onboarding>,
    new: Onboarding,
    draft: Draft,
    _follow: Subscription,
}

impl Questions {
    pub fn new(guild: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, move |_, batch, cx| {
            if concerns(batch, guild) {
                cx.notify();
            }
        });
        let this = Self {
            guild,
            known: Loaded::Waiting,
            new: Onboarding::default(),
            draft: Draft::default(),
            _follow: follow,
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
                this.new = this.known.ready().cloned().unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    fn edit(&self) -> Option<OnboardingEdit> {
        let (known, new) = (self.known.ready()?, &self.new);
        let edit = OnboardingEdit {
            prompts: (new.prompts != known.prompts).then(|| new.prompts.clone()),
            default_channel_ids: (new.default_channel_ids != known.default_channel_ids)
                .then(|| new.default_channel_ids.clone()),
            enabled: (new.enabled != known.enabled).then_some(new.enabled),
            mode: (new.mode != known.mode).then_some(new.mode),
        };
        let changed = edit.prompts.is_some()
            || edit.default_channel_ids.is_some()
            || edit.enabled.is_some()
            || edit.mode.is_some();
        changed.then_some(edit)
    }

    fn open(&mut self, index: Option<usize>, arrival: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = match index {
            Some(i) => self.new.prompts.get(i).cloned(),
            None => Some(question::blank(arrival)),
        };
        let (Some(prompt), this) = (prompt, cx.weak_entity()) else { return };
        question::open(self.guild, prompt, index.is_none(), window, cx, move |prompt, _, cx| {
            let _ = this.update(cx, |this, cx| {
                match index.and_then(|i| this.new.prompts.get_mut(i)) {
                    Some(known) => *known = prompt,
                    None => this.new.prompts.push(prompt),
                }
                cx.notify();
            });
        });
    }

    fn row(&self, index: usize, neighbours: [Option<usize>; 2], cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let prompt = &self.new.prompts[index];
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let name: SharedString = prompt.title.clone().into();
        let order = [(Glyph::ChevronUp, t::MOVE_UP), (Glyph::ChevronDown, t::MOVE_DOWN)];
        let moves: Vec<_> = order
            .into_iter()
            .zip(neighbours)
            .enumerate()
            .map(|(i, ((glyph, label), other))| {
                IconBtn::new(("move", i), glyph, cx.t(label)).disabled(other.is_none()).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(other) = other {
                            this.new.prompts.swap(index, other);
                        }
                        cx.notify();
                    },
                ))
            })
            .collect();
        card(cx)
            .id(("question", index))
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
                        div()
                            .truncate()
                            .type_scale(Type::Small)
                            .text_color(muted)
                            .child(t::answers(cx.lang(), prompt.options.len())),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.open(Some(index), true, window, cx))),
            )
            .when(prompt.required, |d| {
                let colors = (ColorRole::SECONDARY_CONTAINER, ColorRole::ON_SECONDARY_CONTAINER);
                d.child(tag(cx.t(crate::i18n::arrival::REQUIRED), colors.0, colors.1))
            })
            .child(div().flex().flex_none().gap(px(m.gap * 0.25)).children(moves))
            .child(IconBtn::new("remove", Glyph::Delete, cx.t(mt::REMOVE)).tone(Tone::Danger).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.new.prompts.remove(index);
                    cx.notify();
                },
            )))
            .into_any_element()
    }

    fn list(&self, label: Text, arrival: bool, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let prompts = &self.new.prompts;
        let here: Vec<_> = (0..prompts.len()).filter(|i| prompts[*i].in_onboarding == arrival).collect();
        let rows: Vec<_> = here
            .iter()
            .enumerate()
            .map(|(place, index)| {
                let before = place.checked_sub(1).and_then(|p| here.get(p)).copied();
                self.row(*index, [before, here.get(place + 1).copied()], cx)
            })
            .collect();
        let empty = rows.is_empty().then(|| hint(cx.t(t::NO_QUESTIONS)));
        let add = button(("add", usize::from(arrival)), cx.t(t::ADD_QUESTION), Emphasis::Tonal, cx)
            .on_click(cx.listener(move |this, _, window, cx| this.open(None, arrival, window, cx)));
        div()
            .id(("questions", usize::from(arrival)))
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.gap))
            .child(title(label, cx))
            .children(rows)
            .children(empty)
            .child(div().flex().child(add))
            .into_any_element()
    }

    fn settings(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.weak_entity();
        let changed: Changed = Rc::new(move |new, _, cx| {
            let _ = this.update(cx, |this, cx| {
                this.new.default_channel_ids = new;
                cx.notify();
            });
        });
        let channels =
            picks("channels", self.guild, What::Channels, &self.new.default_channel_ids, CHANNELS, Some(changed), cx);
        let enabled = switch(
            "enabled",
            cx.t(t::ONBOARDING_ON),
            self.new.enabled,
            cx.listener(|this, on: &bool, _, cx| {
                this.new.enabled = *on;
                cx.notify();
            }),
        );
        let this = cx.weak_entity();
        let mode = segmented(
            "mode",
            cx.t(t::COUNTED),
            [("0".into(), cx.t(t::COUNTED_DEFAULT)), ("1".into(), cx.t(t::COUNTED_ALL))],
            self.new.mode.to_string(),
            move |mode: &SharedString, _: &mut Window, cx: &mut App| {
                let mode = mode.parse().unwrap_or(0);
                let _ = this.update(cx, |this, cx| {
                    this.new.mode = mode;
                    cx.notify();
                });
            },
            cx,
        );
        let rows = [
            SettingRow::new(cx.t(t::ONBOARDING_ON))
                .detail(cx.t(t::ONBOARDING_ON_D))
                .control(enabled)
                .into_any_element(),
            SettingRow::new(cx.t(t::DEFAULT_CHANNELS))
                .detail(cx.t(t::DEFAULT_CHANNELS_D))
                .control(channels)
                .below()
                .into_any_element(),
            SettingRow::new(cx.t(t::COUNTED)).detail(cx.t(t::COUNTED_D)).control(mode).below().into_any_element(),
        ];
        setting_group(None, rows, cx)
    }
}

/// Another identifier than those of the others: the server gives the definitive ones.
pub fn new_id(used: impl Iterator<Item = u64>) -> turbocord_core::Snowflake {
    let now = turbocord_core::Snowflake::from_timestamp_ms(turbocord_core::clock::now_ms()).0;
    turbocord_core::Snowflake(used.max().map_or(now, |last| now.max(last + 1)))
}

impl Drafted for Questions {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(edit), guild) = (self.edit(), self.guild) else { return };
        draft::run(
            self,
            window,
            cx,
            |core| async move { core.edit_onboarding(guild, edit).await },
            |this, new, _, _| {
                this.new = new.clone();
                this.known = Loaded::Ready(new);
            },
        );
    }

    fn reset(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.new = self.known.ready().cloned().unwrap_or_default();
        cx.notify();
    }
}

impl Render for Questions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = draft::bar(self, self.edit().is_some(), window, cx);
        let page = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            // Room for the bar of unsaved changes.
            .pb(px(72.0))
            .child(hint(cx.t(t::ONBOARDING_INTRO)));
        if let Some(waiting) = self.known.placeholder(cx.listener(|this, _, _, cx| this.load(cx)), cx) {
            return page.child(waiting);
        }
        let below = self.known.ready().is_some_and(|k| k.below_requirements && !k.enabled)
            && !has_feature(self.guild, "GUILD_ONBOARDING", cx);
        let none = self.new.prompts.is_empty().then(|| EmptyState::new(Glyph::HandWave, cx.t(t::NO_QUESTIONS)));
        page.child(self.settings(cx))
            .when(below, |d| d.child(problem(cx.t(t::BELOW))))
            .children(none)
            .child(self.list(t::ON_ARRIVAL, true, cx))
            .child(self.list(t::LATER, false, cx))
            .children(bar)
    }
}

/// Whether a question can be saved: a title, and answers that give something.
pub fn is_sound(prompt: &OnboardingPrompt) -> bool {
    let gives = |o: &turbocord_model::OnboardingOption| {
        !o.title.trim().is_empty() && !(o.role_ids.is_empty() && o.channel_ids.is_empty())
    };
    !prompt.title.trim().is_empty() && !prompt.options.is_empty() && prompt.options.iter().all(gives)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use turbocord_core::Snowflake;
    use turbocord_model::OnboardingOption;

    #[test]
    fn new_questions_have_numbers_of_their_own() {
        let first = new_id(std::iter::empty());
        assert!(first.timestamp_ms() > 1_600_000_000_000);
        let later = first.0 + 1_000_000_000_000;
        assert_eq!(new_id([5, later].into_iter()), Snowflake(later + 1));
    }

    #[test]
    fn answers_give_something() {
        let option = OnboardingOption { title: "Play".into(), role_ids: vec![Snowflake(1)], ..Default::default() };
        let prompt = |options| OnboardingPrompt { title: "What?".into(), options, ..Default::default() };
        assert!(is_sound(&prompt(vec![option.clone()])));
        assert!(!is_sound(&prompt(vec![])));
        assert!(!is_sound(&prompt(vec![option.clone(), OnboardingOption { role_ids: vec![], ..option.clone() }])));
        assert!(!is_sound(&OnboardingPrompt { title: " ".into(), ..prompt(vec![option]) }));
    }
}
