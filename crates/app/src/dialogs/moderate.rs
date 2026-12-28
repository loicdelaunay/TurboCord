//! Kicking, banning and timing out, one person or several, with a reason for
//! the audit log.

use super::form::Form;
use crate::{
    errors,
    i18n::{Text, Translate, common, moderation as t},
    manage::{choose::Choice, choose::Look, widgets},
    overlay,
    shared::AppExt,
    signals,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Core, Key, Snowflake, client::MemberEdit, clock};
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, chip, text_field},
    overlay::{MenuEntry, dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Kick,
    Ban,
    Timeout,
}

/// Someone, with the name they are known by.
pub type Person = (Snowflake, SharedString);

const HOUR: u32 = 3600;
const DAY: u32 = 24 * HOUR;

/// In seconds.
const HISTORIES: [(Text, u32); 7] = [
    (t::HISTORY_NONE, 0),
    (t::HISTORY_1H, HOUR),
    (t::HISTORY_6H, 6 * HOUR),
    (t::HISTORY_12H, 12 * HOUR),
    (t::HISTORY_24H, DAY),
    (t::HISTORY_3D, 3 * DAY),
    (t::HISTORY_7D, 7 * DAY),
];

const TIMEOUTS: [(Text, u32); 6] =
    [(t::FOR_60S, 60), (t::FOR_5M, 300), (t::FOR_10M, 600), (t::FOR_1H, HOUR), (t::FOR_1D, DAY), (t::FOR_1W, 7 * DAY)];

/// What was done to members from a dialog or a menu, for the lists on screen.
#[derive(Clone)]
pub struct Moderated {
    pub guild: Key,
    pub users: Vec<Snowflake>,
    /// They are no longer members.
    pub gone: bool,
}

pub fn open(action: Action, guild: Key, people: Vec<Person>, window: &mut Window, cx: &mut App) {
    if people.is_empty() {
        return;
    }
    let view = cx.new(|cx| {
        let reason = cx.new(|cx| InputState::new(window, cx));
        let entered = cx.subscribe_in(&reason, window, |this: &mut Moderate, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.run(window, cx);
            }
        });
        Moderate { action, guild, people, choice: 0, reason, _entered: entered }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).reason, window);
}

struct Moderate {
    action: Action,
    guild: Key,
    people: Vec<Person>,
    /// Among the histories or the durations.
    choice: usize,
    reason: Entity<InputState>,
    _entered: Subscription,
}

async fn apply(
    core: &Core,
    action: Action,
    guild: Key,
    user: Snowflake,
    seconds: u32,
    reason: String,
) -> turbocord_core::Result<()> {
    match action {
        Action::Kick => core.kick(guild, user, reason).await,
        Action::Ban => core.ban(guild, user, seconds, reason).await,
        Action::Timeout => {
            let until = clock::to_iso(clock::now_ms() + u64::from(seconds) * 1000);
            let edit = MemberEdit { communication_disabled_until: Some(Some(until)), ..Default::default() };
            core.edit_member(guild, user, edit, reason).await.map(drop)
        }
    }
}

impl Moderate {
    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (action, guild, people) = (self.action, self.guild, self.people.clone());
        let seconds = match action {
            Action::Kick => 0,
            Action::Ban => HISTORIES[self.choice].1,
            Action::Timeout => TIMEOUTS[self.choice].1,
        };
        let reason = self.reason.read(cx).value().trim().to_owned();
        window.defer(cx, |window, cx| _ = overlay::close(window, cx));
        let core = cx.core().clone();
        cx.spawn(async move |_, cx| {
            let all = people.len();
            let mut done = Vec::with_capacity(all);
            let mut failure = None;
            // One after the other: servers limit how fast this goes.
            for (user, _) in people {
                match apply(&core, action, guild, user, seconds, reason.clone()).await {
                    Ok(()) => done.push(user),
                    Err(e) => failure = Some(e),
                }
            }
            cx.update(|cx| {
                let lang = cx.lang();
                let text = match (failure, done.len()) {
                    (Some(e), 0) => errors::describe(&e, lang),
                    (Some(e), some) => {
                        format!("{} — {}", t::some_failed(lang, some, all), errors::describe(&e, lang)).into()
                    }
                    (None, _) => cx.t(match action {
                        Action::Kick => t::KICKED,
                        Action::Ban => t::BANNED,
                        Action::Timeout => t::TIMEOUT_DONE,
                    }),
                };
                overlay::toast(text, cx);
                signals::tell(Moderated { guild, users: done, gone: action != Action::Timeout }, cx);
            });
        })
        .detach();
    }
}

/// Lets someone write again.
pub fn end_timeout(guild: Key, user: Snowflake, cx: &mut App) {
    let core = cx.core().clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let edit = MemberEdit { communication_disabled_until: Some(None), ..Default::default() };
        let result = core.edit_member(guild, user, edit, String::new()).await;
        cx.update(|cx| {
            let text = match result {
                Ok(_) => cx.t(t::TIMEOUT_REMOVED),
                Err(e) => errors::describe(&e, cx.lang()),
            };
            overlay::toast(text, cx);
            signals::tell(Moderated { guild, users: vec![user], gone: false }, cx);
        });
    })
    .detach();
}

pub fn nickname(guild: Key, user: Snowflake, window: &mut Window, cx: &mut App) {
    let known = cx.core().read(|s| {
        let me = s.instance(guild.instance).is_some_and(|i| i.me.id == user);
        let member = s.guild(guild).and_then(|g| g.members.get(&user));
        (me, member.and_then(|m| m.nick.clone()).unwrap_or_default())
    });
    let (me, nick) = known;
    Form::new(cx.t(t::CHANGE_NICKNAME), cx.t(common::SAVE))
        .text(cx.t(t::NICKNAME_HINT))
        .optional(cx.t(t::NICKNAME), nick)
        .open(window, cx, move |values, core| async move {
            let nick = values.into_iter().next().filter(|n| !n.is_empty());
            if me {
                return core.set_own_nick(guild, nick).await;
            }
            let edit = MemberEdit { nick: Some(nick), ..Default::default() };
            core.edit_member(guild, user, edit, String::new()).await.map(drop)
        });
}

impl Render for Moderate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let title = match (&self.people[..], self.action) {
            ([(_, name)], Action::Kick) => t::kick(lang, name),
            ([(_, name)], Action::Ban) => t::ban(lang, name),
            ([(_, name)], Action::Timeout) => t::timeout(lang, name),
            (many, Action::Kick) => t::kick_many(lang, many.len()),
            (many, Action::Ban) => t::ban_many(lang, many.len()),
            (many, Action::Timeout) => t::timeout_many(lang, many.len()),
        };
        let (text, action, emphasis) = match self.action {
            Action::Kick => (t::KICK_TEXT, t::KICK, Emphasis::Danger),
            Action::Ban => (t::BAN_TEXT, t::BAN, Emphasis::Danger),
            Action::Timeout => (t::TIMEOUT_TEXT, t::TIMEOUT, Emphasis::Filled),
        };
        let label = |text| div().type_scale(Type::Label).child(cx.t(text));
        let mut body = dialog_body()
            .gap(px(cx.ui().metrics().padding))
            .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(text)));
        match self.action {
            Action::Kick => {}
            Action::Ban => {
                let value = Choice::new(0, cx.t(HISTORIES[self.choice].0), Look::Plain);
                body = body.child(div().flex().flex_col().gap(px(6.0)).child(label(t::DELETE_HISTORY)).child(
                    widgets::select("history", &value, cx).on_click(cx.listener(|_, e: &ClickEvent, window, cx| {
                        let this = cx.weak_entity();
                        overlay::menu(e.position(), window, cx, move |_, cx| {
                            let entry = |(i, (label, _)): (usize, &(Text, u32))| {
                                let this = this.clone();
                                MenuEntry::new(cx.t(*label), move |_, cx| {
                                    let _ = this.update(cx, |this, cx| {
                                        this.choice = i;
                                        cx.notify();
                                    });
                                })
                            };
                            HISTORIES.iter().enumerate().map(entry).collect()
                        });
                    })),
                ));
            }
            Action::Timeout => {
                let chips = TIMEOUTS.iter().enumerate().map(|(i, (label, _))| {
                    chip(
                        ("duration", i),
                        cx.t(*label),
                        i == self.choice,
                        cx.listener(move |this, _, _, cx| {
                            this.choice = i;
                            cx.notify();
                        }),
                    )
                });
                let chips: Vec<_> = chips.collect();
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(label(t::DURATION))
                        .child(div().flex().flex_wrap().gap(px(8.0)).children(chips)),
                );
            }
        }
        let body = body.child(text_field("reason", &self.reason, cx.t(t::REASON), cx).max_length(512));
        dialog("moderate", title, |window, cx| _ = overlay::close(window, cx))
            .content(body)
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("run", cx.t(action), emphasis, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
            )
    }
}
