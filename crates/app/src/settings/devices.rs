//! Everywhere the account is logged in, and how to log it out from there.

use super::whose;
use crate::{
    dialogs::form::Form,
    format,
    i18n::{Translate, account as t},
    manage::widgets::{Loaded, card, hint},
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    InstanceId,
    client::{AccountSession, Password, USER_AGENT},
    clock,
};
use turbocord_ui::{
    UiExt,
    base::tag,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct Devices {
    account: Option<InstanceId>,
    sessions: Loaded<Vec<AccountSession>>,
}

/// What a device calls itself, the first of these that is known.
fn name(session: &AccountSession) -> Option<String> {
    let info = &session.client_info;
    let filled = |text: &Option<String>| text.clone().filter(|t| !t.trim().is_empty());
    let parts: Vec<_> = [filled(&info.os), filled(&info.platform)].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

impl Devices {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let this = Self { account: whose::account(cx), sessions: Loaded::Waiting };
        this.load(cx);
        this
    }

    fn load(&self, cx: &mut Context<Self>) {
        let (Some(account), core) = (self.account, cx.core().clone()) else { return };
        cx.spawn(async move |this, cx| {
            let result = core.login_sessions(account).await;
            let _ = this.update(cx, |this, cx| {
                if this.account == Some(account) {
                    this.sessions = Loaded::from(result, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn end(&mut self, sessions: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(account), this) = (self.account, cx.weak_entity()) else { return };
        Form::new(cx.t(t::LOG_OUT_DEVICE), cx.t(t::LOG_OUT_DEVICE))
            .text(cx.t(t::LOG_OUT_TEXT))
            .secret(cx.t(t::CURRENT_PASSWORD))
            .account(account)
            .then(move |_, cx| {
                overlay::toast(cx.t(t::DEVICES_OUT), cx);
                let _ = this.update(cx, |this, cx| this.load(cx));
            })
            .open(window, cx, move |values, core| {
                let sessions = sessions.clone();
                async move {
                    let password = Password::new(values.first().map(String::as_str).unwrap_or_default());
                    core.end_login_sessions(account, sessions, password).await
                }
            });
    }
}

impl Render for Devices {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let picker = whose::picker(self.account, cx, |this: &mut Self, id, _, cx| {
            (this.account, this.sessions) = (Some(id), Loaded::Waiting);
            this.load(cx);
        });
        let page = div().flex().flex_col().w_full().gap(px(m.padding)).children(picker);
        if self.account.is_none() {
            return page.child(whose::none(cx));
        }
        let waiting = self.sessions.placeholder(cx.listener(|this, _, _, cx| this.load(cx)), cx);
        let sessions = self.sessions.ready().map(Vec::as_slice).unwrap_or_default();
        // Discord does not say which one this is: it is among those it lists.
        let told = sessions.iter().any(|s| s.current);
        let rows = sessions.iter().enumerate().map(|(i, session)| {
            let used = clock::parse_iso(&session.last_used);
            let used = used.map(|at| format::relative(lang, (at as i64 - clock::now_ms() as i64) / 1000));
            let place = session.client_info.location.clone().filter(|l| !l.is_empty());
            let used = used.map(|when| t::last_used(lang, when));
            let detail = [place, used].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let id = session.id.clone();
            let out = button(("end", i), cx.t(t::LOG_OUT_DEVICE), Emphasis::Outlined, cx)
                .on_click(cx.listener(move |this, _, window, cx| this.end(vec![id.clone()], window, cx)));
            card(cx)
                .gap(px(m.padding * 0.75))
                .child(icon(Glyph::Devices, px(m.icon)).text_color(color(ColorRole::ON_SURFACE_VARIANT)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .type_scale(Type::Label)
                                .child(name(session).map_or_else(|| cx.t(t::UNKNOWN_DEVICE), Into::into)),
                        )
                        .child(hint(detail).type_scale(Type::Small)),
                )
                .map(|d| {
                    if session.current {
                        d.child(tag(cx.t(t::THIS_DEVICE), ColorRole::PRIMARY, ColorRole::ON_PRIMARY))
                    } else {
                        d.child(out)
                    }
                })
        });
        let rows: Vec<_> = rows.collect();
        // Another TurboCord may be this one: never offer to end all of them blindly.
        let others: Vec<_> = sessions
            .iter()
            .filter(|s| !s.current && (told || name(s).as_deref() != Some(USER_AGENT)))
            .map(|s| s.id.clone())
            .collect();
        let all = (others.len() > 1).then(|| {
            div().flex().child(
                button("all", cx.t(t::LOG_OUT_OTHERS), Emphasis::Danger, cx)
                    .on_click(cx.listener(move |this, _, window, cx| this.end(others.clone(), window, cx))),
            )
        });
        page.child(hint(cx.t(t::DEVICES_INTRO)))
            .children(waiting)
            .child(div().flex().flex_col().gap(px(m.gap)).children(rows))
            .children(all)
    }
}
