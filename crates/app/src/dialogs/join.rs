//! Joining with an invitation: whichever server it comes from, that one is asked,
//! and what it opens is shown before joining.

use super::invitation::{self, Invitation, Place};
use crate::{
    accounts::Accounts,
    errors,
    i18n::{Translate, common, errors as te, invites as t},
    manage::widgets::{Loaded, field_gap},
    overlay,
    shared::{AppExt, sleep, with_window},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::time::Duration;
use turbocord_core::{Core, InstanceId, Key, client::Endpoints};
use turbocord_model::{Guild, Invite};
use turbocord_ui::{
    Label, UiExt,
    avatar::Avatar,
    controls::{Emphasis, button, chip, text_field},
    media::Source,
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

/// Goes to a guild whose channels may still be on their way: the event that
/// brings them follows the answer.
pub async fn arrive(core: &Core, guild: Key) {
    for _ in 0..30 {
        if core.read(|s| s.guild(guild).is_some_and(|g| !g.channels.is_empty())) {
            break;
        }
        sleep(core, Duration::from_millis(100)).await;
    }
    core.go_to_guild(guild);
}

/// Where the invitation was found.
enum Found {
    /// On a server where we have an account.
    Here(InstanceId, Box<Invite>),
    /// On one where we have none.
    Elsewhere(Box<Endpoints>, Box<Invite>),
    /// Official Discord, without an account there.
    NoDiscord,
}

enum Step {
    Ask,
    /// A code without an address, and several servers it could come from.
    Which(Invitation, Vec<InstanceId>),
    Show(Invitation, Loaded<Found>),
}

pub struct Join {
    link: Entity<InputState>,
    step: Step,
    error: Option<SharedString>,
    busy: bool,
    asking: Option<Task<()>>,
    /// Of the button that goes on once the invitation is shown, for Enter.
    focus: FocusHandle,
    _typed: Subscription,
}

/// Asks for a link.
pub fn open(window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Join::new(window, cx));
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).link, window);
}

/// Shows an invitation already known, from a message.
pub fn show(invitation: Invitation, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let mut join = Join::new(window, cx);
        join.look(invitation, None, cx);
        join
    });
    overlay::dialog(view, window, cx);
}

impl Join {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let link = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe(&link, |this, _, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. } => this.next(cx),
            InputEvent::Change => {
                this.error = None;
                cx.notify();
            }
            _ => {}
        });
        Self { link, step: Step::Ask, error: None, busy: false, asking: None, focus: cx.focus_handle(), _typed: typed }
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        let Some(invitation) = invitation::parse(&self.link.read(cx).value()) else {
            self.error = Some(cx.t(te::WRONG_INVITE));
            return cx.notify();
        };
        let accounts = cx.core().read(|s| invitation::accounts(s, &invitation.place, crate::shell::account(s)));
        if invitation.place == Place::Unsaid && accounts.len() > 1 {
            self.step = Step::Which(invitation, accounts);
            return cx.notify();
        }
        self.look(invitation, None, cx);
    }

    /// Asks the server of the invitation what it opens. `account` is where a code
    /// without an address comes from.
    fn look(&mut self, invitation: Invitation, account: Option<InstanceId>, cx: &mut Context<Self>) {
        let known = cx.core().read(|s| invitation::accounts(s, &invitation.place, crate::shell::account(s)));
        let account = account.or(known.first().copied());
        let (core, code, place) = (cx.core().clone(), invitation.code.clone(), invitation.place.clone());
        self.error = None;
        self.step = Step::Show(invitation, Loaded::Waiting);
        self.asking = Some(cx.spawn(async move |this, cx| {
            let find = async {
                match (account, place) {
                    (Some(account), _) => Ok(Found::Here(account, Box::new(core.invite(account, code).await?))),
                    (None, Place::Host(host)) => {
                        let endpoints = core.discover(&host).await?;
                        let invite = core.invite_at(endpoints.clone(), code).await?;
                        Ok(Found::Elsewhere(Box::new(endpoints), Box::new(invite)))
                    }
                    (None, _) => Ok(Found::NoDiscord),
                }
            };
            let result = find.await;
            let _ = this.update(cx, |this, cx| this.found(result, cx));
        }));
        cx.notify();
    }

    fn found(&mut self, result: turbocord_core::Result<Found>, cx: &mut Context<Self>) {
        self.asking = None;
        if let Step::Show(_, found) = &mut self.step {
            *found = Loaded::from(result, cx);
            // The field that had the keyboard is gone.
            let focus = self.focus.clone();
            with_window(cx, move |window, _| overlay::focus_button(&focus, window));
        }
        cx.notify();
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Show(invitation, Loaded::Ready(Found::Here(instance, _))) = &self.step else { return };
        if self.busy {
            return;
        }
        let (instance, code, core) = (*instance, invitation.code.clone(), cx.core().clone());
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = core.accept_invite(instance, code).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(invite) => {
                        window.defer(cx, |window, cx| _ = overlay::close(window, cx));
                        if let Some(guild) = invite.guild {
                            let guild = Key::new(instance, guild.id);
                            cx.spawn(async move |_, _| arrive(&core, guild).await).detach();
                        }
                    }
                    Err(e) => this.error = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn leave(window: &mut Window, cx: &mut App, then: impl FnOnce(&mut Window, &mut App) + 'static) {
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            then(window, cx);
        });
    }
}

/// Icon, name, server and people of what an invitation opens.
fn summary(invite: &Invite, icon: Option<Source>, server: &str, cx: &App) -> Div {
    let lang = cx.lang();
    let guild = invite.guild.clone().unwrap_or_default();
    let muted = color(ColorRole::ON_SURFACE_VARIANT);
    let members = invite.approximate_member_count.map(|n| crate::i18n::shell::members(lang, n));
    let online = invite.approximate_presence_count.map(|n| t::online(lang, crate::i18n::grouped(lang, n)));
    let people = [online, members].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    const SIDE: f32 = 72.0;
    let inviter = invite.inviter.as_ref().map(|u| t::invited_by(lang, u.display_name()));
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.0))
        .child(Avatar::new("icon", guild.name.clone(), SIDE).image(icon).letters(3).radius(cx.ui().radius(SIDE * 0.3)))
        .children(inviter.map(|i| div().type_scale(Type::Small).text_color(muted).child(i)))
        .child(div().max_w_full().text_center().type_scale(Type::Headline).child(guild.name))
        .child(div().type_scale(Type::Small).text_color(muted).child(t::on_server(lang, server)))
        .children(guild.description.filter(|d| !d.is_empty()).map(|d| div().text_center().text_color(muted).child(d)))
        .child(div().type_scale(Type::Label).child(people))
}

impl Render for Join {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let error =
            self.error.clone().map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
        let cancel = button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
            .on_click(|_, window, cx| _ = overlay::close(window, cx));
        let frame = |title: SharedString| dialog("join", title, |window, cx| _ = overlay::close(window, cx));
        let body = dialog_body().gap(field_gap(cx));
        let again =
            button("back", cx.t(common::BACK), Emphasis::Text, cx).on_click(cx.listener(|this, _, window, cx| {
                this.step = Step::Ask;
                this.error = None;
                overlay::focus_field(&this.link, window);
                cx.notify();
            }));
        match &self.step {
            Step::Ask => {
                let ready = !self.link.read(cx).value().trim().is_empty();
                frame(cx.t(t::JOIN_TITLE))
                    .content(
                        body.child(div().text_color(muted).child(cx.t(t::JOIN_TEXT)))
                            .child(text_field("link", &self.link, cx.t(t::LINK), cx).error(self.error.is_some()))
                            .child(div().type_scale(Type::Small).text_color(muted).child(cx.t(t::LINK_HINT)))
                            .children(error),
                    )
                    .action(cancel)
                    .action(
                        button("next", cx.t(t::LOOK), Emphasis::Filled, cx)
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, _, cx| this.next(cx))),
                    )
            }
            Step::Which(invitation, accounts) => {
                let names: Vec<_> = cx.core().read(|s| {
                    let name = |id: &InstanceId| Some((*id, s.instance(*id)?.config.name.clone()));
                    accounts.iter().filter_map(name).collect()
                });
                let chips = names.into_iter().map(|(id, name)| {
                    let invitation = invitation.clone();
                    chip(
                        ("account", id.0 as usize),
                        name,
                        false,
                        cx.listener(move |this, _, _, cx| this.look(invitation.clone(), Some(id), cx)),
                    )
                });
                let chips: Vec<_> = chips.collect();
                frame(cx.t(t::JOIN_TITLE))
                    .content(
                        body.child(div().text_color(muted).child(cx.t(t::WHICH_ACCOUNT)))
                            .child(div().flex().flex_wrap().gap(px(m.gap)).children(chips)),
                    )
                    .action(again)
            }
            Step::Show(_, Loaded::Waiting) => frame(cx.t(t::JOIN_TITLE))
                .content(body.child(div().text_color(muted).child(cx.tr(Label::Loading))))
                .action(cancel),
            Step::Show(_, Loaded::Failed(e)) => frame(cx.t(t::JOIN_TITLE))
                .content(body.child(div().text_color(color(ColorRole::ERROR)).child(e.clone())))
                .action(again.track_focus(&self.focus)),
            Step::Show(_, Loaded::Ready(Found::NoDiscord)) => frame(cx.t(t::JOIN_TITLE))
                .content(body.child(div().text_color(muted).child(cx.t(t::OFFICIAL_FIRST))))
                .action(cancel)
                .action(
                    button("add", cx.t(crate::i18n::settings::ADD_ACCOUNT), Emphasis::Filled, cx)
                        .track_focus(&self.focus)
                        .on_click(|_, window, cx| Self::leave(window, cx, Accounts::open)),
                ),
            Step::Show(_, Loaded::Ready(Found::Here(instance, invite))) => {
                let instance = *instance;
                let guild = invite.guild.clone().unwrap_or_default();
                let (icon, server, member) = cx.core().read(|s| {
                    let i = s.instance(instance);
                    let icon = i.and_then(|i| crate::images::guild_icon(i, &guild, 72.0));
                    let name = i.map(|i| i.config.name.clone()).unwrap_or_default();
                    (icon, name, i.is_some_and(|i| i.guilds.contains_key(&guild.id)))
                });
                let key = Key::new(instance, guild.id);
                let action = if member {
                    button("go", cx.t(t::GO), Emphasis::Filled, cx).track_focus(&self.focus).on_click(
                        move |_, window, cx| {
                            cx.core().go_to_guild(key);
                            overlay::close(window, cx);
                        },
                    )
                } else {
                    button("accept", cx.t(t::JOIN), Emphasis::Filled, cx)
                        .track_focus(&self.focus)
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.accept(window, cx)))
                };
                frame(cx.t(t::JOIN_TITLE))
                    .content(body.child(summary(invite, icon, &server, cx)).children(error))
                    .action(cancel)
                    .action(action)
            }
            Step::Show(invitation, Loaded::Ready(Found::Elsewhere(endpoints, invite))) => {
                let guild = invite.guild.clone().unwrap_or_default();
                let icon = endpoints.cdn().guild_icon(&guild, 144, false).map(Source::from);
                // The server chooses its name, not its address.
                let address = endpoints.address();
                let server = match &endpoints.name {
                    name if *name == address => address,
                    name => format!("{name} ({address})"),
                };
                let enter = |id: &'static str, label, emphasis, register: bool| {
                    let (endpoints, code) = ((**endpoints).clone(), invitation.code.clone());
                    button(id, cx.t(label), emphasis, cx).on_click(move |_, window, cx| {
                        let (endpoints, code) = (endpoints.clone(), code.clone());
                        Self::leave(window, cx, move |window, cx| {
                            Accounts::open_with(endpoints, code, register, window, cx);
                        });
                    })
                };
                frame(cx.t(t::JOIN_TITLE))
                    .content(
                        body.child(summary(invite, icon, &server, cx))
                            .child(div().text_center().text_color(muted).child(cx.t(t::NO_ACCOUNT_YET))),
                    )
                    .action(enter("login", t::LOG_IN, Emphasis::Text, false))
                    .action(enter("register", t::CREATE_ACCOUNT, Emphasis::Filled, true).track_focus(&self.focus))
            }
        }
    }
}

/// For the cards of messages: the guild of an invitation, with its icon.
pub fn icon_of(state: &turbocord_core::State, instance: InstanceId, guild: &Guild, side: f32) -> Option<Source> {
    crate::images::guild_icon(state.instance(instance)?, guild, side)
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::*;
    use crate::testing;
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn enter_joins_once_the_invitation_is_shown(cx: &mut TestAppContext) {
        let cx = testing::window(cx);
        let join = cx.update(|window, cx| cx.new(|cx| Join::new(window, cx)));
        cx.update(|window, cx| {
            overlay::dialog(join.clone(), window, cx);
            overlay::focus_field(&join.read(cx).link, window);
        });
        testing::frames(cx);
        join.update(cx, |join, cx| {
            let invitation = invitation::parse("https://chat.example/invite/abcdef").expect("an invitation");
            join.step = Step::Show(invitation, Loaded::Waiting);
            join.found(Ok(Found::Here(InstanceId(1), Box::default())), cx);
        });
        testing::frames(cx);
        cx.simulate_keystrokes("enter");
        // Buttons answer when the key comes up.
        cx.simulate_event(KeyUpEvent { keystroke: Keystroke::parse("enter").expect("a key") });
        cx.run_until_parked();
        // Nobody answers for this account: having asked is enough.
        assert!(join.read_with(cx, |j, _| j.busy || j.error.is_some()));
    }
}
