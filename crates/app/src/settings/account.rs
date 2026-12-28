//! The account itself: names, address, password, second factor, deletion.

use super::whose;
use crate::{
    accounts::qr,
    bridge::follow,
    dialogs::form::Form,
    errors,
    i18n::{Translate, account as t, common},
    images,
    manage::factor,
    overlay::{self, Confirm},
    shared::{AppExt, copy},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use qrcodegen::{QrCode, QrCodeEcc};
use std::rc::Rc;
use turbocord_core::{
    InstanceId,
    client::{AccountEdit, BackupCode, Password, auth},
};
use turbocord_model::User;
use turbocord_ui::{
    Label, UiExt,
    avatar::Avatar,
    controls::{Emphasis, button, text_field},
    media::Picture,
    overlay::{dialog, dialog_body},
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

const DISCORD_ACCOUNT: &str = "https://discord.com/channels/@me";

pub struct Account {
    account: Option<InstanceId>,
    /// The address is hidden until asked for: screens are shared.
    revealed: bool,
    _follow: Subscription,
}

impl Account {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            if batch.instances() {
                // The account shown may just have been deleted.
                if this.account.is_none_or(|a| cx.core().read(|s| s.instance(a).is_none())) {
                    this.account = whose::account(cx);
                }
                cx.notify();
            }
        });
        Self { account: whose::account(cx), revealed: false, _follow: follow }
    }
}

/// `l***@example.org`
fn hidden(email: &str) -> String {
    match email.split_once('@') {
        Some((name, host)) => {
            let first: String = name.chars().take(1).collect();
            format!("{first}{}@{host}", "*".repeat(name.chars().count().saturating_sub(1).max(3)))
        }
        None => "***".to_owned(),
    }
}

fn ask_username(account: InstanceId, current: &str, window: &mut Window, cx: &mut App) {
    Form::new(cx.t(t::CHANGE_USERNAME), cx.t(common::SAVE))
        .field(cx.t(t::USERNAME), current)
        .secret(cx.t(t::CURRENT_PASSWORD))
        .account(account)
        .open(window, cx, move |values, core| async move {
            let mut values = values.into_iter();
            let edit = AccountEdit {
                username: values.next(),
                password: values.next().as_deref().map(Password::new),
                ..Default::default()
            };
            core.edit_account(account, edit).await.map(drop)
        });
}

fn ask_email(account: InstanceId, window: &mut Window, cx: &mut App) {
    Form::new(cx.t(t::CHANGE_EMAIL), cx.t(common::SAVE))
        .field(cx.t(t::EMAIL), "")
        .secret(cx.t(t::CURRENT_PASSWORD))
        .account(account)
        .open(window, cx, move |values, core| async move {
            let mut values = values.into_iter();
            let edit = AccountEdit {
                email: values.next(),
                password: values.next().as_deref().map(Password::new),
                ..Default::default()
            };
            core.edit_account(account, edit).await.map(drop)
        });
}

fn ask_password(account: InstanceId, window: &mut Window, cx: &mut App) {
    let differ = cx.t(t::PASSWORDS_DIFFER);
    Form::new(cx.t(t::CHANGE_PASSWORD), cx.t(common::SAVE))
        .text(cx.t(t::CHANGE_PASSWORD_D))
        .secret(cx.t(t::CURRENT_PASSWORD))
        .secret(cx.t(t::NEW_PASSWORD))
        .secret(cx.t(t::CONFIRM_PASSWORD))
        .account(account)
        .check(move |values| match values {
            [_, new, again] if new != again => Some(differ.clone()),
            _ => None,
        })
        .open(window, cx, move |values, core| async move {
            let mut values = values.into_iter();
            let edit = AccountEdit {
                password: values.next().as_deref().map(Password::new),
                new_password: values.next().as_deref().map(Password::new),
                ..Default::default()
            };
            core.edit_account(account, edit).await.map(drop)
        });
}

fn disable(account: InstanceId, window: &mut Window, cx: &mut App) {
    let question =
        Confirm { title: cx.t(t::DISABLE_TITLE), text: cx.t(t::DISABLE_TEXT), action: cx.t(t::DISABLE), danger: true };
    overlay::confirm(question, window, cx, move |window, cx| {
        let said = cx.t(t::FACTOR_DISABLED);
        factor::act_and_say(account, said, window, cx, move |core| async move { core.disable_totp(account).await });
    });
}

fn renew(account: InstanceId, window: &mut Window, cx: &mut App) {
    // The codes come after the form is gone.
    let made: Rc<std::cell::RefCell<Vec<BackupCode>>> = Rc::default();
    let given = made.clone();
    Form::new(cx.t(t::NEW_CODES), cx.t(t::NEW_CODES))
        .text(cx.t(t::NEW_CODES_TEXT))
        .secret(cx.t(t::CURRENT_PASSWORD))
        .account(account)
        .then(move |window, cx| show_codes(made.take(), window, cx))
        .open(window, cx, move |values, core| {
            let given = given.clone();
            async move {
                let password = Password::new(values.first().map(String::as_str).unwrap_or_default());
                *given.borrow_mut() = core.renew_backup_codes(account, password).await?;
                Ok(())
            }
        });
}

fn delete(account: InstanceId, window: &mut Window, cx: &mut App) {
    Form::new(cx.t(t::DELETE_ACCOUNT), cx.t(t::DELETE_ACCOUNT))
        .text(cx.t(t::DELETE_TEXT))
        .secret(cx.t(t::CURRENT_PASSWORD))
        .danger()
        .account(account)
        .then(|_, cx| overlay::toast(cx.t(t::ACCOUNT_DELETED), cx))
        .open(window, cx, move |values, core| async move {
            let password = Password::new(values.first().map(String::as_str).unwrap_or_default());
            core.delete_account(account, password).await
        });
}

/// The codes, shown once.
struct Codes(Vec<BackupCode>);

fn show_codes(codes: Vec<BackupCode>, window: &mut Window, cx: &mut App) {
    if !codes.is_empty() {
        overlay::dialog(cx.new(|_| Codes(codes)), window, cx);
    }
}

impl Render for Codes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let all = self.0.iter().map(|c| c.code.clone()).collect::<Vec<_>>();
        let text = all.join("\n");
        let codes = all.into_iter().map(|code| {
            div()
                .w(px(130.0))
                .py(px(4.0))
                .text_center()
                .rounded(px(6.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .font_family(cx.ui().mono_family())
                .child(code)
        });
        // A press outside must not lose what is shown only once.
        dialog("codes", cx.t(t::CODES_TITLE), |_, _| {})
            .content(
                dialog_body()
                    .child(div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(t::CODES_TEXT)))
                    .child(div().flex().flex_wrap().gap(px(8.0)).children(codes.collect::<Vec<_>>())),
            )
            .action(
                button("copy", cx.t(t::CODES_COPY), Emphasis::Tonal, cx)
                    .on_click(move |_, _, cx| copy(text.clone(), cx)),
            )
            .action(
                button("kept", cx.t(t::CODES_KEPT), Emphasis::Filled, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
    }
}

/// Turning the second factor on: a code to scan, then proof that it works.
struct Enable {
    account: InstanceId,
    secret: String,
    drawing: Option<Rc<QrCode>>,
    password: Entity<InputState>,
    code: Entity<InputState>,
    error: Option<SharedString>,
    busy: bool,
    _typed: Vec<Subscription>,
}

fn enable(account: InstanceId, window: &mut Window, cx: &mut App) {
    let secret = match auth::totp_secret() {
        Ok(secret) => secret,
        Err(e) => return overlay::toast(errors::describe(&turbocord_core::Error::Client(e), cx.lang()), cx),
    };
    let named = cx.core().read(|s| s.instance(account).map(|i| (i.config.name.clone(), i.me.username.clone())));
    let Some((name, username)) = named else { return };
    let address = auth::totp_address(&name, &username, &secret);
    let view = cx.new(|cx| {
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let code = cx.new(|cx| InputState::new(window, cx));
        let typed = [&password, &code].map(|f| {
            cx.subscribe_in(f, window, |this: &mut Enable, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.run(window, cx),
                InputEvent::Change => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            })
        });
        let drawing = QrCode::encode_text(&address, QrCodeEcc::Medium).ok().map(Rc::new);
        Enable { account, secret, drawing, password, code, error: None, busy: false, _typed: typed.into() }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).password, window);
}

impl Enable {
    fn is_ready(&self, cx: &App) -> bool {
        !self.busy && !self.password.read(cx).value().is_empty() && !self.code.read(cx).value().trim().is_empty()
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        self.busy = true;
        cx.notify();
        let password = Password::new(&self.password.read(cx).value());
        let code = self.code.read(cx).value().replace([' ', '-'], "");
        let (core, account, secret) = (cx.core().clone(), self.account, self.secret.clone());
        cx.spawn_in(window, async move |this, cx| {
            let result = core.enable_totp(account, password, secret, code).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(codes) => window.defer(cx, |window, cx| {
                        overlay::close(window, cx);
                        show_codes(codes, window, cx);
                    }),
                    Err(e) => this.error = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Enable {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        // In groups of four, as applications ask for it.
        let grouped = self.secret.as_bytes().chunks(4).map(String::from_utf8_lossy).collect::<Vec<_>>().join(" ");
        let secret = self.secret.clone();
        let error =
            self.error.clone().map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
        let ready = self.is_ready(cx);
        dialog("enable", cx.t(t::ENABLE_TITLE), |window, cx| _ = overlay::close(window, cx))
            .content(
                dialog_body()
                    .gap(px(m.padding * 0.75))
                    .child(div().text_color(muted).child(cx.t(t::ENABLE_1)))
                    .children(self.drawing.clone().map(|c| div().flex().justify_center().child(qr::drawing(c, cx))))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(m.gap))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().type_scale(Type::Small).text_color(muted).child(cx.t(t::ENABLE_KEY)))
                                    .child(div().font_family(cx.ui().mono_family()).child(grouped)),
                            )
                            .child(
                                button("copy", cx.tr(Label::Copy), Emphasis::Tonal, cx)
                                    .on_click(move |_, _, cx| copy(secret.clone(), cx)),
                            ),
                    )
                    .child(text_field("password", &self.password, cx.t(t::CURRENT_PASSWORD), cx))
                    .child(text_field("code", &self.code, cx.t(t::ENABLE_CODE), cx))
                    .children(error),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("run", cx.t(t::ENABLE), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
            )
    }
}

/// Opens Discord's own client, for what it keeps to itself.
pub fn on_discord(id: &'static str, cx: &App) -> impl IntoElement + use<> {
    button(id, cx.t(t::ON_DISCORD), Emphasis::Outlined, cx)
        .on_click(|_, _, cx| _ = turbocord_ui::open_link(DISCORD_ACCOUNT, cx))
}

impl Account {
    /// Banner, picture and names.
    fn card(&self, account: InstanceId, me: &User, cx: &mut Context<Self>) -> Div {
        const BANNER: f32 = 96.0;
        const SIDE: f32 = 80.0;
        let m = *cx.ui().metrics();
        let surface = ColorRole::SURFACE_CONTAINER_LOW;
        let (avatar, banner) = cx.core().read(|s| {
            let Some(i) = s.instance(account) else { return (None, None) };
            let banner = me.banner.as_ref().map(|hash| i.config.endpoints.cdn().user_banner(me.id, hash, 1024, false));
            (images::avatar(i, me, SIDE), banner)
        });
        let mail = match &me.email {
            Some(mail) if self.revealed => mail.clone(),
            Some(mail) => hidden(mail),
            None => cx.t(t::NO_EMAIL).to_string(),
        };
        let edit = |id: &'static str, label, cx: &App| button(id, cx.t(label), Emphasis::Tonal, cx);
        let username = me.username.clone();
        let mut mail_actions = div().flex().gap(px(m.gap));
        if me.email.is_some() {
            let label = if self.revealed { t::HIDE } else { t::REVEAL };
            mail_actions = mail_actions.child(button("reveal", cx.t(label), Emphasis::Text, cx).on_click(cx.listener(
                |this, _, _, cx| {
                    this.revealed = !this.revealed;
                    cx.notify();
                },
            )));
        }
        let mail_label = if me.email.is_some() { t::EDIT } else { t::ADD };
        let mail_actions = mail_actions
            .child(edit("email", mail_label, cx).on_click(move |_, window, cx| ask_email(account, window, cx)));
        let rows = [
            SettingRow::new(cx.t(t::DISPLAY_NAME))
                .detail(me.display_name().to_owned())
                .control(edit("name", t::EDIT, cx).on_click(|_, window, cx| super::profile::open(None, window, cx))),
            SettingRow::new(cx.t(t::USERNAME)).detail(me.username.clone()).control(
                edit("username", t::EDIT, cx)
                    .on_click(move |_, window, cx| ask_username(account, &username, window, cx)),
            ),
            SettingRow::new(cx.t(t::EMAIL)).detail(mail).control(mail_actions),
        ];
        let background =
            div().w_full().h(px(BANNER)).rounded_t(cx.ui().radius(16.0)).overflow_hidden().map(|d| {
                match (banner, me.accent_color) {
                    (Some(url), _) => d.child(Picture::new("banner", url, size(px(760.0), px(BANNER)))),
                    (None, Some(accent)) => d.bg(rgb(accent)),
                    _ => d.bg(color(ColorRole::PRIMARY_CONTAINER)),
                }
            });
        let picture = div()
            .absolute()
            .left(px(m.padding))
            .top(px(BANNER - SIDE * 0.45))
            .p(px(5.0))
            .rounded_full()
            .bg(color(surface))
            .child(Avatar::new("me", me.display_name().to_owned(), SIDE).image(avatar));
        div()
            .relative()
            .w_full()
            .rounded(cx.ui().radius(16.0))
            .bg(color(surface))
            .child(background)
            .child(picture)
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(SIDE * 0.7))
                    .pl(px(m.padding + SIDE + 22.0))
                    .pr(px(m.padding))
                    .gap(px(m.gap))
                    .child(
                        div().flex_1().min_w_0().truncate().type_scale(Type::Title).child(me.display_name().to_owned()),
                    )
                    .child(
                        button("profile", cx.t(t::EDIT_PROFILE), Emphasis::Filled, cx)
                            .on_click(|_, window, cx| super::profile::open(None, window, cx)),
                    ),
            )
            .child(setting_group(None, rows.map(IntoElement::into_any_element), cx))
    }
}

impl Render for Account {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let picker = whose::picker(self.account, cx, |this: &mut Self, id, _, _| {
            this.account = Some(id);
            this.revealed = false;
        });
        let page = div().flex().flex_col().w_full().gap(px(m.padding * 1.25)).children(picker);
        let known = self
            .account
            .and_then(|id| cx.core().read(|s| s.instance(id).map(|i| (id, i.me.clone(), i.config.name.clone()))));
        let Some((account, me, name)) = known else { return page.child(whose::none(cx)) };
        let official = whose::is_official(account, cx);
        let card = self.card(account, &me, cx);
        let on = me.mfa_enabled == Some(true);
        let mut security = vec![
            SettingRow::new(cx.t(t::CHANGE_PASSWORD))
                .detail(cx.t(t::CHANGE_PASSWORD_D))
                .control(
                    button("password", cx.t(t::CHANGE_PASSWORD), Emphasis::Filled, cx)
                        .on_click(move |_, window, cx| ask_password(account, window, cx)),
                )
                .into_any_element(),
        ];
        let factor = SettingRow::new(cx.t(t::FACTOR)).detail(cx.t(if on { t::FACTOR_ON } else { t::FACTOR_OFF }));
        security.push(
            if official {
                factor.control(on_discord("factor", cx))
            } else if on {
                factor.control(
                    button("disable", cx.t(t::DISABLE), Emphasis::Outlined, cx)
                        .on_click(move |_, window, cx| disable(account, window, cx)),
                )
            } else {
                factor.control(
                    button("enable", cx.t(t::ENABLE), Emphasis::Filled, cx)
                        .on_click(move |_, window, cx| enable(account, window, cx)),
                )
            }
            .into_any_element(),
        );
        if on && !official {
            security.push(
                SettingRow::new(cx.t(t::CODES))
                    .detail(cx.t(t::CODES_D))
                    .control(
                        button("codes", cx.t(t::NEW_CODES), Emphasis::Tonal, cx)
                            .on_click(move |_, window, cx| renew(account, window, cx)),
                    )
                    .into_any_element(),
            );
        }
        let removal = SettingRow::new(cx.t(t::DELETE_ACCOUNT));
        let removal = if official {
            removal.detail(cx.t(t::DELETE_OFFICIAL)).control(on_discord("removal", cx))
        } else {
            removal.detail(t::delete_account_d(lang, name)).control(
                button("delete", cx.t(t::DELETE_ACCOUNT), Emphasis::Danger, cx)
                    .on_click(move |_, window, cx| delete(account, window, cx)),
            )
        };
        page.child(card).child(setting_group(Some(cx.t(t::PASSWORD_SECTION)), security, cx)).child(setting_group(
            Some(cx.t(t::REMOVAL)),
            [removal.into_any_element()],
            cx,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::hidden;

    #[test]
    fn addresses_stay_recognisable_and_hidden() {
        assert_eq!(hidden("loic@example.org"), "l***@example.org");
        assert_eq!(hidden("a@example.org"), "a***@example.org");
        assert_eq!(hidden("é"), "***");
    }
}
