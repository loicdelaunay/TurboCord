//! One rule of AutoMod: what it looks for, what it does, and whom it spares.

use super::{automod::words, permissions};
use crate::{
    i18n::{Lang, Text, Translate, admin as t, moderation as mt},
    manage::{
        choose::{self, Choice, Look},
        draft::{self, Draft, Drafted},
        picks::{Changed, What, lines, picks, title, wrong},
        widgets::{field_gap, select},
    },
    overlay::{self, Confirm},
    shared::{AppExt, act_then},
};
use gpui_kit::{
    base::input::{InputEvent, InputState, TextareaState},
    prelude::*,
    *,
};
use std::rc::Rc;
use turbocord_core::{Key, Snowflake, client::AutoModRuleEdit};
use turbocord_model::{
    ActionMetadata, AutoModRule, ChannelKind, Permissions, RuleAction, RuleActionKind as Kind, RuleMetadata,
    RuleTrigger, rule_limits as limits,
};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, chip, switch, text_area, text_field},
    icons::Glyph,
    page::{SettingRow, setting_group},
    theme::{Type, TypeExt},
};

/// How the editor is left.
pub enum Done {
    Saved(Box<AutoModRule>),
    Deleted(Snowflake),
    GivenUp,
}

type OnDone = Rc<dyn Fn(Done, &mut App)>;

const PRESETS: [(u8, Text); 3] = [(1, t::SWEARING), (2, t::SEXUAL), (3, t::SLURS)];

/// As in the menu of a member, up to what rules accept.
const DURATIONS: [(u32, Text); 7] = [
    (60, mt::FOR_60S),
    (300, mt::FOR_5M),
    (600, mt::FOR_10M),
    (3600, mt::FOR_1H),
    (86_400, mt::FOR_1D),
    (604_800, mt::FOR_1W),
    (limits::TIMEOUT, t::FOR_4W),
];

pub struct Editor {
    guild: Key,
    /// As the server has it. Without a number, it is to be created.
    known: AutoModRule,
    name: Entity<InputState>,
    words: Entity<TextareaState>,
    patterns: Entity<TextareaState>,
    allowed: Entity<TextareaState>,
    limit: Entity<InputState>,
    message: Entity<InputState>,
    /// What is not in a field: lists, switches.
    rule: AutoModRule,
    draft: Draft,
    done: OnDone,
    _subscriptions: Vec<Subscription>,
}

fn action(kind: Kind, metadata: ActionMetadata) -> RuleAction {
    RuleAction { kind, metadata }
}

impl Editor {
    /// A rule to create, with what most people want.
    pub fn blank(guild: Key, trigger: RuleTrigger, name: String) -> AutoModRule {
        let kind = if trigger.allows(Kind::Block) { Kind::Block } else { Kind::Quarantine };
        AutoModRule {
            guild_id: guild.id,
            name,
            event_type: trigger.event(),
            trigger_type: trigger,
            trigger_metadata: RuleMetadata {
                presets: (trigger == RuleTrigger::Preset).then(|| vec![1, 2, 3]),
                mention_total_limit: (trigger == RuleTrigger::Mentions).then_some(20),
                mention_raid_protection_enabled: (trigger == RuleTrigger::Mentions).then_some(false),
                ..Default::default()
            },
            actions: vec![action(kind, ActionMetadata::default())],
            enabled: true,
            ..Default::default()
        }
    }

    pub fn new(
        guild: Key,
        rule: AutoModRule,
        done: impl Fn(Done, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let line = |cx: &mut Context<Self>, window: &mut Window| cx.new(|cx| InputState::new(window, cx));
        let area =
            |cx: &mut Context<Self>, window: &mut Window| cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 10));
        let (name, limit, message) = (line(cx, window), line(cx, window), line(cx, window));
        let (words, patterns, allowed) = (area(cx, window), area(cx, window), area(cx, window));
        let mut subscriptions: Vec<_> =
            [&name, &limit, &message].map(|f| cx.subscribe(f, |_, _, _: &InputEvent, cx| cx.notify())).into();
        subscriptions
            .extend([&words, &patterns, &allowed].map(|f| cx.subscribe(f, |_, _, _: &InputEvent, cx| cx.notify())));
        let mut this = Self {
            guild,
            known: rule.clone(),
            name,
            words,
            patterns,
            allowed,
            limit,
            message,
            rule,
            draft: Draft::default(),
            done: Rc::new(done),
            _subscriptions: subscriptions,
        };
        this.fill(window, cx);
        this
    }

    /// Shows what the server has.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.known.clone();
        let metadata = &known.trigger_metadata;
        let text = |list: &Option<Vec<String>>| list.as_ref().map(|l| l.join("\n")).unwrap_or_default();
        for (field, text) in [
            (&self.words, text(&metadata.keyword_filter)),
            (&self.patterns, text(&metadata.regex_patterns)),
            (&self.allowed, text(&metadata.allow_list)),
        ] {
            field.update(cx, |f, cx| f.set_value(text, window, cx));
        }
        let message = self.metadata(Kind::Block).and_then(|m| m.custom_message).unwrap_or_default();
        let limit = metadata.mention_total_limit.map(|n| n.to_string()).unwrap_or_default();
        for (field, text) in [(&self.name, known.name.clone()), (&self.limit, limit), (&self.message, message)] {
            field.update(cx, |f, cx| f.set_value(text, window, cx));
        }
        self.rule = known;
    }

    fn metadata(&self, kind: Kind) -> Option<ActionMetadata> {
        self.rule.actions.iter().find(|a| a.kind == kind).map(|a| a.metadata.clone())
    }

    fn is_new(&self) -> bool {
        self.known.id.0 == 0
    }

    /// The rule as the page describes it.
    fn described(&self, cx: &App) -> AutoModRule {
        let mut rule = self.rule.clone();
        rule.name = self.name.read(cx).value().trim().to_owned();
        let metadata = &mut rule.trigger_metadata;
        let read = |field: &Entity<TextareaState>| lines(&field.read(cx).value());
        // A list that was absent and still is changes nothing.
        let list = |known: &Option<Vec<String>>, field| Some(read(field)).filter(|l| known.is_some() || !l.is_empty());
        if rule.trigger_type.has_words() {
            metadata.keyword_filter = list(&metadata.keyword_filter, &self.words);
            metadata.regex_patterns = list(&metadata.regex_patterns, &self.patterns);
        }
        if rule.trigger_type.max_allowed().is_some() {
            metadata.allow_list = list(&metadata.allow_list, &self.allowed);
        }
        if rule.trigger_type == RuleTrigger::Mentions {
            metadata.mention_total_limit = self.limit.read(cx).value().trim().parse().ok();
        }
        let message = self.message.read(cx).value().trim().to_owned();
        for action in rule.actions.iter_mut().filter(|a| a.kind == Kind::Block) {
            action.metadata.custom_message = Some(message.clone()).filter(|m| !m.is_empty());
        }
        rule
    }

    /// What keeps it from being saved.
    fn problem(rule: &AutoModRule, lang: Lang) -> Option<SharedString> {
        let say = |text: Text| Some(SharedString::from(text.get(lang)));
        let metadata = &rule.trigger_metadata;
        let check =
            |list: &Option<Vec<String>>, max, length| wrong(list.as_deref().unwrap_or_default(), max, length, lang);
        let empty = |list: &Option<Vec<String>>| list.as_ref().is_none_or(Vec::is_empty);
        if rule.name.is_empty() {
            return say(t::NEEDS_NAME);
        }
        if let Some(wrong) = check(&metadata.keyword_filter, limits::WORDS, limits::WORD)
            .or_else(|| check(&metadata.regex_patterns, limits::PATTERNS, limits::PATTERN))
            .or_else(|| check(&metadata.allow_list, rule.trigger_type.max_allowed().unwrap_or(0), limits::WORD))
        {
            return Some(wrong);
        }
        let limit = metadata.mention_total_limit.unwrap_or(0);
        match rule.trigger_type {
            kind if kind.has_words() && empty(&metadata.keyword_filter) && empty(&metadata.regex_patterns) => {
                return say(t::NEEDS_WORDS);
            }
            RuleTrigger::Preset if metadata.presets.as_ref().is_none_or(Vec::is_empty) => return say(t::NEEDS_LIST),
            RuleTrigger::Mentions if !(1..=limits::MENTIONS).contains(&limit) => {
                return Some(t::needs_limit(lang, limits::MENTIONS).into());
            }
            _ => {}
        }
        if rule.actions.is_empty() {
            return say(t::NEEDS_ACTION);
        }
        let alert = rule.actions.iter().find(|a| a.kind == Kind::Alert);
        alert.filter(|a| a.metadata.channel_id.is_none()).and_then(|_| say(t::NEEDS_CHANNEL))
    }

    /// What differs from the server.
    fn edit(&self, cx: &App) -> Option<AutoModRuleEdit> {
        let (new, known) = (self.described(cx), &self.known);
        if self.is_new() {
            return Some(AutoModRuleEdit {
                name: Some(new.name),
                event_type: Some(new.trigger_type.event()),
                trigger_type: Some(new.trigger_type),
                trigger_metadata: Some(new.trigger_metadata),
                actions: Some(new.actions),
                enabled: Some(new.enabled),
                exempt_roles: Some(new.exempt_roles),
                exempt_channels: Some(new.exempt_channels),
            });
        }
        if new == *known {
            return None;
        }
        Some(AutoModRuleEdit {
            name: (new.name != known.name).then_some(new.name),
            trigger_metadata: (new.trigger_metadata != known.trigger_metadata).then_some(new.trigger_metadata),
            actions: (new.actions != known.actions).then_some(new.actions),
            enabled: (new.enabled != known.enabled).then_some(new.enabled),
            exempt_roles: (new.exempt_roles != known.exempt_roles).then_some(new.exempt_roles),
            exempt_channels: (new.exempt_channels != known.exempt_channels).then_some(new.exempt_channels),
            ..Default::default()
        })
    }

    // ---- What it looks for ----

    fn trigger(&self, rule: &AutoModRule, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let metadata = &rule.trigger_metadata;
        let area = |id, field, label: Text, detail: Text, list: &Option<Vec<String>>, max, length, cx: &App| {
            let wrong = wrong(list.as_deref().unwrap_or_default(), max, length, lang);
            text_area(id, field, cx.t(label), cx)
                .error(wrong.is_some())
                .supporting_text(wrong.unwrap_or_else(|| cx.t(detail)))
                .into_any_element()
        };
        let mut parts = Vec::new();
        if rule.trigger_type.has_words() {
            let (words, patterns) = (&metadata.keyword_filter, &metadata.regex_patterns);
            parts.push(area("words", &self.words, t::WORDS, t::WORDS_D, words, limits::WORDS, limits::WORD, cx));
            let (max, length) = (limits::PATTERNS, limits::PATTERN);
            parts.push(area("patterns", &self.patterns, t::PATTERNS, t::PATTERNS_D, patterns, max, length, cx));
        }
        if rule.trigger_type == RuleTrigger::Preset {
            let chosen = metadata.presets.clone().unwrap_or_default();
            let chips: Vec<_> = PRESETS
                .iter()
                .map(|(code, label)| {
                    let code = *code;
                    chip(
                        ("preset", usize::from(code)),
                        cx.t(*label),
                        chosen.contains(&code),
                        cx.listener(move |this, on: &bool, _, cx| {
                            let presets = this.rule.trigger_metadata.presets.get_or_insert_default();
                            presets.retain(|p| *p != code);
                            if *on {
                                presets.push(code);
                                presets.sort_unstable();
                            }
                            cx.notify();
                        }),
                    )
                })
                .collect();
            parts.push(div().flex().flex_wrap().gap(px(m.gap)).children(chips).into_any_element());
        }
        if let Some(max) = rule.trigger_type.max_allowed() {
            let allowed = &metadata.allow_list;
            parts.push(area("allowed", &self.allowed, t::ALLOWED, t::ALLOWED_D, allowed, max, limits::WORD, cx));
        }
        if rule.trigger_type == RuleTrigger::Mentions {
            let sound = metadata.mention_total_limit.is_some_and(|n| (1..=limits::MENTIONS).contains(&n));
            let limit = div().w(px(96.0)).child(text_field("limit", &self.limit, "", cx).error(!sound));
            let raid = metadata.mention_raid_protection_enabled.unwrap_or(false);
            let raid = switch(
                "raid",
                cx.t(t::MENTION_RAID),
                raid,
                cx.listener(|this, on: &bool, _, cx| {
                    this.rule.trigger_metadata.mention_raid_protection_enabled = Some(*on);
                    cx.notify();
                }),
            );
            let rows = [
                SettingRow::new(cx.t(t::MENTION_LIMIT))
                    .detail(t::mention_limit_d(lang, limits::MENTIONS))
                    .control(limit)
                    .into_any_element(),
                SettingRow::new(cx.t(t::MENTION_RAID)).detail(cx.t(t::MENTION_RAID_D)).control(raid).into_any_element(),
            ];
            parts.push(setting_group(None, rows, cx).into_any_element());
        }
        if !parts.is_empty() {
            parts.insert(0, title(t::WHAT_TO_LOOK_FOR, cx).into_any_element());
        }
        parts
    }

    // ---- What it does ----

    fn set_action(&mut self, kind: Kind, metadata: Option<ActionMetadata>, cx: &mut Context<Self>) {
        let actions = &mut self.rule.actions;
        match (actions.iter().position(|a| a.kind == kind), metadata) {
            (Some(i), Some(metadata)) => actions[i].metadata = metadata,
            (Some(i), None) => _ = actions.remove(i),
            (None, Some(metadata)) => {
                actions.push(action(kind, metadata));
                actions.sort_by_key(|a| a.kind.code());
            }
            (None, None) => {}
        }
        cx.notify();
    }

    fn choose_alert(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (guild, this) = (self.guild, cx.weak_entity());
        let text = |kind| matches!(kind, ChannelKind::Text | ChannelKind::Announcement);
        let list = move |cx: &App| choose::channels(guild, text, cx);
        choose::open(at, list, window, cx, move |id, _, cx| {
            let _ = this.update(cx, |this, cx| {
                let known = this.metadata(Kind::Alert).unwrap_or_default();
                let metadata = ActionMetadata { channel_id: Some(Snowflake(id)), ..known };
                this.set_action(Kind::Alert, Some(metadata), cx);
            });
        });
    }

    fn choose_duration(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        overlay::menu(at, window, cx, move |_, cx| {
            let entries = DURATIONS.iter().map(|(seconds, label)| {
                let (this, seconds) = (this.clone(), *seconds);
                turbocord_ui::overlay::MenuEntry::new(cx.t(*label), move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        let known = this.metadata(Kind::Timeout).unwrap_or_default();
                        let metadata = ActionMetadata { duration_seconds: Some(seconds), ..known };
                        this.set_action(Kind::Timeout, Some(metadata), cx);
                    });
                })
            });
            entries.collect()
        });
    }

    fn actions(&self, rule: &AutoModRule, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let trigger = rule.trigger_type;
        let moderates = permissions(self.guild, cx).contains(Permissions::MODERATE_MEMBERS);
        let on = |kind| rule.actions.iter().find(|a| a.kind == kind);
        let mut rows = Vec::new();
        let toggle = |id, label: Text, kind: Kind, first: ActionMetadata, locked: bool, cx: &mut Context<Self>| {
            switch(
                id,
                cx.t(label),
                on(kind).is_some(),
                cx.listener(move |this, on: &bool, _, cx| {
                    this.set_action(kind, on.then(|| first.clone()), cx);
                }),
            )
            .disabled(locked)
        };
        // Its choice comes below its switch, once it is on.
        let row = |label: Text, detail: Text, control: AnyElement, more: Option<AnyElement>, cx: &App| {
            let row = SettingRow::new(cx.t(label)).detail(cx.t(detail)).control(control);
            let more = more.map(|more| div().w_full().pb(px(m.gap)).child(more));
            div().flex().flex_col().w_full().child(row).children(more).into_any_element()
        };
        if trigger.allows(Kind::Block) {
            let control = toggle("block", t::BLOCK, Kind::Block, ActionMetadata::default(), false, cx);
            let message = on(Kind::Block).is_some().then(|| {
                let field = text_field("message", &self.message, cx.t(t::BLOCK_TEXT), cx).max_length(limits::MESSAGE);
                div().pt(px(6.0)).child(field).into_any_element()
            });
            rows.push(row(t::BLOCK, t::BLOCK_D, control.into_any_element(), message, cx));
        }
        if trigger.allows(Kind::Alert) {
            let control = toggle("alert", t::ALERT, Kind::Alert, ActionMetadata::default(), false, cx);
            let channel = on(Kind::Alert).map(|a| {
                let chosen = match a.metadata.channel_id {
                    Some(id) => {
                        let name = cx.core().read(|s| s.channel_name(self.guild.with(id)));
                        Choice::new(id.0, name, Look::Glyph(Glyph::Text))
                    }
                    None => Choice::new(0, cx.t(t::CHOOSE_CHANNEL), Look::Glyph(Glyph::Warning)),
                };
                let select = select("alert-channel", &chosen, cx).on_click(
                    cx.listener(|this, e: &ClickEvent, window, cx| this.choose_alert(e.position(), window, cx)),
                );
                div().max_w(px(320.0)).child(select).into_any_element()
            });
            rows.push(row(t::ALERT, t::ALERT_D, control.into_any_element(), channel, cx));
        }
        if trigger.allows(Kind::Timeout) {
            let usual = ActionMetadata { duration_seconds: Some(60), ..Default::default() };
            let locked = !moderates && on(Kind::Timeout).is_none();
            let control = toggle("timeout", t::TIMEOUT, Kind::Timeout, usual, locked, cx);
            let duration = on(Kind::Timeout).map(|a| {
                let seconds = a.metadata.duration_seconds.unwrap_or(0);
                let known = DURATIONS.iter().find(|(s, _)| *s == seconds).map(|(_, label)| cx.t(*label));
                let label = known.unwrap_or_else(|| crate::format::duration(seconds.into()).into());
                let select = select("duration", &Choice::new(0, label, Look::Glyph(Glyph::Timer)), cx).on_click(
                    cx.listener(|this, e: &ClickEvent, window, cx| this.choose_duration(e.position(), window, cx)),
                );
                div().max_w(px(320.0)).child(select).into_any_element()
            });
            let detail = if moderates { t::TIMEOUT_D } else { t::NEEDS_MODERATE };
            rows.push(row(t::TIMEOUT, detail, control.into_any_element(), duration, cx));
        }
        if trigger.allows(Kind::Quarantine) {
            let locked = !moderates && on(Kind::Quarantine).is_none();
            let control = toggle("quarantine", t::QUARANTINE, Kind::Quarantine, ActionMetadata::default(), locked, cx);
            let detail = if moderates { t::QUARANTINE_D } else { t::NEEDS_MODERATE };
            rows.push(row(t::QUARANTINE, detail, control.into_any_element(), None, cx));
        }
        setting_group(Some(cx.t(t::THEN)), rows, cx).into_any_element()
    }

    // ---- Whom it spares ----

    fn exceptions(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = |what: What, cx: &mut Context<Self>| {
            let (id, chosen, max) = match what {
                What::Channels => ("channels", &self.rule.exempt_channels, limits::CHANNELS),
                _ => ("roles", &self.rule.exempt_roles, limits::ROLES),
            };
            let this = cx.weak_entity();
            let changed: Changed = Rc::new(move |new, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    match what {
                        What::Channels => this.rule.exempt_channels = new,
                        _ => this.rule.exempt_roles = new,
                    }
                    cx.notify();
                });
            });
            picks(id, self.guild, what, chosen, max, Some(changed), cx)
        };
        let mut rows =
            vec![SettingRow::new(cx.t(t::EXEMPT_ROLES)).control(list(What::Roles, cx)).below().into_any_element()];
        if self.rule.trigger_type.has_channels() {
            let channels = list(What::Channels, cx);
            rows.push(SettingRow::new(cx.t(t::EXEMPT_CHANNELS)).control(channels).below().into_any_element());
        }
        setting_group(Some(cx.t(t::EXCEPT)), rows, cx).into_any_element()
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = Confirm {
            title: t::delete_rule_title(cx.lang(), &self.known.name).into(),
            text: cx.t(t::DELETE_RULE_TEXT),
            action: cx.t(t::DELETE_RULE),
            danger: true,
        };
        let (guild, id, done) = (self.guild, self.known.id, self.done.clone());
        overlay::confirm(question, window, cx, move |_, cx| {
            let done = done.clone();
            act_then(
                cx,
                |core| async move { core.delete_automod_rule(guild, id).await },
                move |(), cx| done(Done::Deleted(id), cx),
            );
        });
    }
}

impl Drafted for Editor {
    fn draft(&mut self) -> &mut Draft {
        &mut self.draft
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.edit(cx) else { return };
        if let Some(problem) = Self::problem(&self.described(cx), cx.lang()) {
            self.draft.error = Some(problem);
            return cx.notify();
        }
        let (guild, id, new) = (self.guild, self.known.id, self.is_new());
        draft::run(
            self,
            window,
            cx,
            move |core| async move {
                if new {
                    core.create_automod_rule(guild, edit).await
                } else {
                    core.edit_automod_rule(guild, id, edit).await
                }
            },
            |this, rule, _, cx| {
                let done = this.done.clone();
                // Later: this page is being updated, and goes away.
                cx.defer(move |cx| done(Done::Saved(Box::new(rule)), cx));
            },
        );
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_new() {
            let done = self.done.clone();
            return cx.defer(move |cx| done(Done::GivenUp, cx));
        }
        self.fill(window, cx);
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dirty = self.edit(cx).is_some();
        let bar = draft::bar(self, dirty, window, cx);
        let rule = self.described(cx);
        let (name, detail, _) = words(rule.trigger_type);
        let enabled = switch(
            "enabled",
            cx.t(t::RULE_ON),
            self.rule.enabled,
            cx.listener(|this, on: &bool, _, cx| {
                this.rule.enabled = *on;
                cx.notify();
            }),
        );
        let on = SettingRow::new(cx.t(t::RULE_ON)).control(enabled).into_any_element();
        let delete = (!self.is_new()).then(|| {
            div().flex().child(
                button("delete", cx.t(t::DELETE_RULE), Emphasis::Text, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
            )
        });
        let trigger = self.trigger(&rule, cx);
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            // Room for the bar of unsaved changes.
            .pb(px(72.0))
            .child(
                div()
                    .child(div().type_scale(Type::Title).child(cx.t(name)))
                    .children(detail.map(|d| crate::manage::widgets::hint(cx.t(d)))),
            )
            .child(text_field("name", &self.name, cx.t(t::RULE_NAME), cx).error(rule.name.is_empty()).max_length(100))
            .child(setting_group(None, [on], cx))
            .children(trigger)
            .child(self.actions(&rule, cx))
            .child(self.exceptions(cx))
            .children(delete)
            .children(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use turbocord_core::InstanceId;

    fn blank(trigger: RuleTrigger) -> AutoModRule {
        Editor::blank(Key::new(InstanceId(1), Snowflake(2)), trigger, "A rule".into())
    }

    fn sound(rule: &AutoModRule) -> bool {
        Editor::problem(rule, Lang::English).is_none()
    }

    #[test]
    fn rules_are_checked_before_they_leave() {
        // Nothing to find yet.
        assert!(!sound(&blank(RuleTrigger::Keyword)) && !sound(&blank(RuleTrigger::Profile)));
        assert!([RuleTrigger::Spam, RuleTrigger::Preset, RuleTrigger::Mentions].iter().all(|t| sound(&blank(*t))));

        let mut rule = blank(RuleTrigger::Keyword);
        rule.trigger_metadata.regex_patterns = Some(vec!["(b|c)at".into()]);
        assert!(sound(&rule), "patterns are enough");
        rule.trigger_metadata.keyword_filter = Some(vec!["x".repeat(61)]);
        assert!(!sound(&rule));
        rule.trigger_metadata.keyword_filter = None;
        rule.trigger_metadata.allow_list = Some((0..101).map(|i| i.to_string()).collect());
        assert!(!sound(&rule), "a hundred exceptions at most");
        rule.trigger_metadata.allow_list = None;

        rule.actions = vec![action(Kind::Alert, ActionMetadata::default())];
        assert_eq!(Editor::problem(&rule, Lang::English).unwrap(), t::NEEDS_CHANNEL.en);
        rule.actions[0].metadata.channel_id = Some(Snowflake(3));
        assert!(sound(&rule));
        rule.actions.clear();
        assert_eq!(Editor::problem(&rule, Lang::English).unwrap(), t::NEEDS_ACTION.en);

        let mut mentions = blank(RuleTrigger::Mentions);
        mentions.trigger_metadata.mention_total_limit = Some(51);
        assert!(!sound(&mentions));
    }

    #[test]
    fn durations_are_accepted() {
        assert!(DURATIONS.iter().all(|(seconds, _)| *seconds <= limits::TIMEOUT));
    }
}
