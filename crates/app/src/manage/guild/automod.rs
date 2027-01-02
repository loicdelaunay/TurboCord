//! AutoMod: the rules by what they look for, and the editor of one of them.

use super::automod_rule::{Done, Editor};
use crate::{
    bridge::follow,
    i18n::{Lang, Text, Translate, admin as t},
    manage::{
        draft,
        picks::back,
        widgets::{Loaded, card, hint},
    },
    shared::{AppExt, act_then},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Key, Snowflake, client::AutoModRuleEdit};
use turbocord_model::{AutoModRule, RuleActionKind, RuleTrigger};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, switch},
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub struct AutoMod {
    guild: Key,
    rules: Loaded<Vec<AutoModRule>>,
    editor: Option<Entity<Editor>>,
    _follow: Subscription,
}

/// What a trigger is called, and what it finds.
pub fn words(trigger: RuleTrigger) -> (Text, Option<Text>, Glyph) {
    match trigger {
        RuleTrigger::Keyword => (t::KEYWORD, Some(t::KEYWORD_D), Glyph::Text),
        RuleTrigger::Profile => (t::PROFILE, Some(t::PROFILE_D), Glyph::Person),
        RuleTrigger::Mentions => (t::MENTIONS, Some(t::MENTIONS_D), Glyph::At),
        RuleTrigger::Spam => (t::SPAM, Some(t::SPAM_D), Glyph::Block),
        RuleTrigger::Preset => (t::PRESET, Some(t::PRESET_D), Glyph::Flags),
        RuleTrigger::Policy => (t::POLICY, None, Glyph::Gavel),
        RuleTrigger::Unknown(_) => (t::UNKNOWN_RULE, None, Glyph::Help),
    }
}

/// What a rule does, in a few words.
fn summary(rule: &AutoModRule, lang: Lang) -> SharedString {
    let word = |kind| match kind {
        RuleActionKind::Block => Some(t::SUM_BLOCK),
        RuleActionKind::Alert => Some(t::SUM_ALERT),
        RuleActionKind::Timeout => Some(t::SUM_TIMEOUT),
        RuleActionKind::Quarantine => Some(t::SUM_QUARANTINE),
        RuleActionKind::Unknown(_) => None,
    };
    let words: Vec<_> = rule.actions.iter().filter_map(|a| word(a.kind)).map(|w| w.get(lang)).collect();
    if words.is_empty() { t::DOES_NOTHING.get(lang).into() } else { words.join(" · ").into() }
}

impl AutoMod {
    pub fn new(guild: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, move |this, batch, cx| {
            if batch.has(Change::AutoMod(guild)) {
                this.load(cx);
            }
        });
        let this = Self { guild, rules: Loaded::Waiting, editor: None, _follow: follow };
        this.load(cx);
        this
    }

    fn load(&self, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn(async move |this, cx| {
            let result = core.automod_rules(guild).await;
            let _ = this.update(cx, |this, cx| {
                this.rules = Loaded::from(result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn open(&mut self, rule: AutoModRule, window: &mut Window, cx: &mut Context<Self>) {
        let (guild, this) = (self.guild, cx.weak_entity());
        let done = move |done: Done, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.done(done, cx));
        };
        self.editor = Some(cx.new(|cx| Editor::new(guild, rule, done, window, cx)));
        cx.notify();
    }

    fn done(&mut self, done: Done, cx: &mut Context<Self>) {
        if let Some(rules) = self.rules.ready_mut() {
            match &done {
                Done::Saved(rule) => match rules.iter_mut().find(|r| r.id == rule.id) {
                    Some(known) => *known = (**rule).clone(),
                    None => rules.push((**rule).clone()),
                },
                Done::Deleted(id) => rules.retain(|r| r.id != *id),
                Done::GivenUp => {}
            }
        }
        self.editor = None;
        draft::forget(cx);
        cx.notify();
    }

    fn create(&mut self, trigger: RuleTrigger, window: &mut Window, cx: &mut Context<Self>) {
        let used = self.rules.ready().into_iter().flatten().filter(|r| r.trigger_type == trigger).count();
        let name = cx.t(words(trigger).0);
        let name = if trigger.max() > 1 { t::numbered(cx.lang(), name, used + 1) } else { name.to_string() };
        self.open(Editor::blank(self.guild, trigger, name), window, cx);
    }

    fn turn(&mut self, id: Snowflake, on: bool, cx: &mut Context<Self>) {
        let set = move |this: &mut Self, on: bool| {
            if let Some(rule) = this.rules.ready_mut().and_then(|r| r.iter_mut().find(|r| r.id == id)) {
                rule.enabled = on;
            }
        };
        set(self, on);
        cx.notify();
        let (guild, core) = (self.guild, cx.core().clone());
        let edit = AutoModRuleEdit { enabled: Some(on), ..Default::default() };
        let this = cx.weak_entity();
        act_then(
            cx,
            move |_| async move { Ok(core.edit_automod_rule(guild, id, edit).await) },
            move |result, cx| {
                let Err(e) = result else { return };
                // As it was: the server refused.
                let _ = this.update(cx, |this, cx| {
                    set(this, !on);
                    cx.notify();
                });
                crate::overlay::toast(crate::errors::describe(&e, cx.lang()), cx);
            },
        );
    }

    fn row(&self, rule: &AutoModRule, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let (id, clicked) = (rule.id, rule.clone());
        let name: SharedString = rule.name.clone().into();
        // One that is not understood can still be turned off, or deleted elsewhere.
        let known = RuleTrigger::ALL.contains(&rule.trigger_type);
        let text =
            div()
                .id(("open", id.0))
                .when(known, |d| {
                    d.role(Role::Button)
                        .aria_label(name.clone())
                        .tab_index(0)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| this.open(clicked.clone(), window, cx)))
                })
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(m.gap))
                .child(
                    div().flex_1().min_w_0().child(div().truncate().type_scale(Type::Label).child(name.clone())).child(
                        div().truncate().type_scale(Type::Small).text_color(muted).child(summary(rule, cx.lang())),
                    ),
                )
                .when(known, |d| d.child(icon(Glyph::ChevronRight, px(m.icon_small))));
        let toggle =
            switch(("on", id.0), name, rule.enabled, cx.listener(move |this, on: &bool, _, cx| this.turn(id, *on, cx)));
        card(cx)
            .id(("rule", id.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.14)))
            .child(text)
            .child(toggle)
            .into_any_element()
    }

    /// Everything about one kind of rule.
    fn group(&self, trigger: RuleTrigger, rules: &[AutoModRule], cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let (title, detail, glyph) = words(trigger);
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let mine: Vec<_> = rules.iter().filter(|r| r.trigger_type == trigger).collect();
        let (count, max) = (mine.len(), trigger.max());
        let rows: Vec<_> = mine.into_iter().map(|r| self.row(r, cx)).collect();
        let choosable = RuleTrigger::ALL.contains(&trigger);
        let create = (choosable && count < max).then(|| {
            button(("create", usize::from(trigger.code())), cx.t(t::CREATE_RULE), Emphasis::Tonal, cx)
                .on_click(cx.listener(move |this, _, window, cx| this.create(trigger, window, cx)))
        });
        let several =
            (max > 1).then(|| div().type_scale(Type::Small).text_color(muted).child(t::of(cx.lang(), count, max)));
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.gap))
            .p(px(m.padding))
            .rounded(cx.ui().radius(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap * 1.5))
                    .child(icon(glyph, px(m.icon)).text_color(color(ColorRole::PRIMARY)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().type_scale(Type::Label).child(cx.t(title)))
                            .children(detail.map(|d| div().type_scale(Type::Small).text_color(muted).child(cx.t(d)))),
                    )
                    .children(several)
                    .children(create),
            )
            .children(rows)
            .into_any_element()
    }
}

impl Render for AutoMod {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let page = div().flex().flex_col().w_full().gap(px(m.padding));
        if let Some(editor) = &self.editor {
            let back = back(
                t::BACK_TO_RULES,
                cx,
                cx.listener(|this, _, window, cx| {
                    // A rule that was not created yet has nothing to lose but itself.
                    if !draft::keeps(window, cx) {
                        this.done(Done::GivenUp, cx);
                    }
                }),
            );
            return page.child(back).child(editor.clone());
        }
        let waiting = self.rules.placeholder(cx.listener(|this, _, _, cx| this.load(cx)), cx);
        let groups = self.rules.ready().map(|rules| {
            let mut triggers = RuleTrigger::ALL.to_vec();
            for rule in rules {
                if !triggers.contains(&rule.trigger_type) {
                    triggers.push(rule.trigger_type);
                }
            }
            triggers.into_iter().map(|trigger| self.group(trigger, rules, cx)).collect::<Vec<_>>()
        });
        page.child(hint(cx.t(t::AUTOMOD_INTRO))).children(waiting).children(groups.into_iter().flatten())
    }
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::*;
    use crate::testing;
    use core::prelude::v1::test;
    use turbocord_core::InstanceId;
    use turbocord_model::{ActionMetadata, RuleAction};

    fn rule(id: u64, trigger_type: RuleTrigger) -> AutoModRule {
        let actions = vec![RuleAction { kind: RuleActionKind::Block, metadata: ActionMetadata::default() }];
        AutoModRule { id: Snowflake(id), name: "Words".into(), trigger_type, actions, ..Default::default() }
    }

    #[test]
    fn rules_say_what_they_do() {
        let mut one = rule(1, RuleTrigger::Spam);
        assert_eq!(summary(&one, Lang::English), "blocks");
        one.actions.push(RuleAction { kind: RuleActionKind::Alert, metadata: ActionMetadata::default() });
        assert_eq!(summary(&one, Lang::French), "bloque · alerte");
        one.actions = vec![RuleAction { kind: RuleActionKind::Unknown(9), metadata: ActionMetadata::default() }];
        assert_eq!(summary(&one, Lang::English), t::DOES_NOTHING.en);
    }

    #[gpui_kit::test]
    fn a_rule_being_written_is_not_lost(cx: &mut TestAppContext) {
        let cx = testing::window(cx);
        let guild = Key::new(InstanceId(1), Snowflake(2));
        let page = cx.update(|window, cx| {
            let page = cx.new(|cx| {
                let mut page = AutoMod::new(guild, cx);
                page.rules = Loaded::Ready(vec![rule(1, RuleTrigger::Keyword), rule(2, RuleTrigger::Spam)]);
                page.open(rule(2, RuleTrigger::Spam), window, cx);
                page
            });
            crate::overlay::cover(page.clone(), window, cx);
            page
        });
        cx.run_until_parked();
        assert!(!cx.update(draft::keeps), "looking at a rule changes nothing");

        // One that does not exist yet is a change in itself.
        page.update_in(cx, |p, window, cx| p.create(RuleTrigger::Keyword, window, cx));
        cx.run_until_parked();
        assert!(cx.update(draft::keeps));
        page.update(cx, |p, cx| p.done(Done::GivenUp, cx));
        cx.run_until_parked();
        assert!(!cx.update(draft::keeps));

        page.update(cx, |p, cx| {
            p.rules = Loaded::Ready(vec![rule(1, RuleTrigger::Keyword), rule(2, RuleTrigger::Spam)]);
            p.done(Done::Saved(Box::new(AutoModRule { name: "Renamed".into(), ..rule(2, RuleTrigger::Spam) })), cx);
            p.done(Done::Saved(Box::new(rule(3, RuleTrigger::Keyword))), cx);
            p.done(Done::Deleted(Snowflake(1)), cx);
        });
        let names: Vec<_> = page.read_with(cx, |p, _| {
            p.rules.ready().expect("they are there").iter().map(|r| (r.id.0, r.name.clone())).collect()
        });
        assert_eq!(names, [(2, "Renamed".to_owned()), (3, "Words".to_owned())]);
    }
}
