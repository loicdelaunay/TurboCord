//! Login with a phone.

use super::{Accounts, Step, Wanted};
use crate::{
    errors,
    i18n::{Translate, accounts as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use qrcodegen::{QrCode, QrCodeEcc};
use std::rc::Rc;
use turbocord_core::{
    Error, QrStep,
    client::{self, Endpoints},
};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    page::skeleton,
    theme::{ColorRole, Type, TypeExt, color},
};

#[derive(Default)]
pub(super) enum State {
    #[default]
    Waiting,
    Code(Rc<QrCode>),
    Scanned(SharedString),
    /// Refused or expired; another code can be asked for.
    Ended(SharedString),
}

/// Side of the drawing, with its margin.
const SIDE: f32 = 220.0;
/// Empty modules around the code: scanners need them.
const MARGIN: i32 = 4;

/// Codes shown in a row to someone who scans none of them, a few minutes each.
const RENEWALS: u8 = 5;

impl Accounts {
    pub(super) fn show_qr(&mut self, endpoints: Endpoints, window: &mut Window, cx: &mut Context<Self>) {
        self.qr = State::Waiting;
        let session = match cx.core().log_in(endpoints.clone()) {
            Ok(session) => session,
            Err(e) => {
                self.qr = State::Ended(self.explain_qr(&e, cx));
                return;
            }
        };
        // Leaving the page drops the receiver, which gives up on the login.
        let mut steps = session.qr();
        self.scanning = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(step) = steps.recv().await {
                let endpoints = endpoints.clone();
                let going = this.update_in(cx, |this, window, cx| {
                    cx.notify();
                    let ended = match step {
                        Ok(QrStep::Code(url)) => match QrCode::encode_text(&url, QrCodeEcc::Medium) {
                            Ok(code) => {
                                this.qr = State::Code(Rc::new(code));
                                return;
                            }
                            Err(_) => cx.t(t::QR_FAILED),
                        },
                        Ok(QrStep::Scanned(user)) => {
                            this.qr = State::Scanned(user.username.into());
                            return;
                        }
                        Ok(QrStep::Done(instance)) => return this.finish(instance, window, cx),
                        Ok(QrStep::Cancelled) => cx.t(t::QR_CANCELLED),
                        // Another one, as long as somebody may be looking for it.
                        Ok(QrStep::Expired) if this.expired < RENEWALS && window.is_window_active() => {
                            this.expired += 1;
                            return this.show_qr(endpoints, window, cx);
                        }
                        Ok(QrStep::Expired) => cx.t(t::QR_EXPIRED),
                        Err(Error::Client(client::Error::Captcha)) if this.open_page_of_discord(window, cx) => return,
                        Err(e) => this.explain_qr(&e, cx),
                    };
                    this.qr = State::Ended(ended);
                });
                if going.is_err() {
                    return;
                }
            }
        }));
    }

    /// The form beside it may work all the same: its error stays here.
    fn explain_qr(&self, error: &Error, cx: &App) -> SharedString {
        match error {
            Error::Client(client::Error::Protocol(_)) => cx.t(t::QR_FAILED),
            _ => errors::login(error, cx.lang()),
        }
    }

    pub(super) fn qr_code(&self, allowed: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let frame = || {
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .size(px(SIDE))
                .p(px(12.0))
                .rounded(cx.ui().radius(12.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                .text_center()
        };
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let shown = match &self.qr {
            _ if !allowed => {
                let show = cx.listener(|this, _: &ClickEvent, window, cx| this.warn(Wanted::Qr, window, cx));
                frame()
                    .child(icon(Glyph::Devices, px(48.0)).text_color(muted))
                    .child(button("show", cx.t(t::QR_SHOW), Emphasis::Tonal, cx).on_click(show))
                    .into_any_element()
            }
            State::Waiting => skeleton(px(SIDE), px(SIDE), cx).into_any_element(),
            State::Code(code) => drawing(code.clone(), cx).into_any_element(),
            State::Scanned(name) => frame().child(t::qr_scanned(cx.lang(), name)).into_any_element(),
            State::Ended(why) => {
                let again = button("again", cx.t(t::QR_AGAIN), Emphasis::Tonal, cx).on_click(cx.listener(
                    |this, _, window, cx| {
                        if let Step::Login { endpoints, .. } = &this.step {
                            let endpoints = endpoints.clone();
                            this.expired = 0;
                            this.show_qr(endpoints, window, cx);
                            cx.notify();
                        }
                    },
                ));
                frame().child(why.clone()).child(again).into_any_element()
            }
        };
        let detail = if allowed && matches!(self.qr, State::Waiting) { t::QR_WAITING } else { t::QR_DETAIL };
        div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .gap(px(12.0))
            .child(shown)
            .child(div().pt(px(4.0)).text_center().type_scale(Type::Title).child(cx.t(t::QR_TITLE)))
            .child(div().text_center().text_color(muted).child(cx.t(detail)))
    }
}

/// Dark on white whatever the theme: many scanners fail otherwise.
pub fn drawing(code: Rc<QrCode>, cx: &App) -> impl IntoElement + use<> {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let modules = code.size() + 2 * MARGIN;
            let side = bounds.size.width / modules as f32;
            for (y, x, length) in runs(&code) {
                let at = |n: i32| side * (n + MARGIN) as f32;
                let origin = bounds.origin + point(at(x), at(y));
                window.paint_quad(fill(Bounds::new(origin, size(side * length as f32, side)), black()));
            }
        },
    )
    .size(px(SIDE))
    .bg(white())
    .rounded(cx.ui().radius(12.0))
}

/// Dark modules, those side by side being joined: fewer to draw, and no gaps.
fn runs(code: &QrCode) -> Vec<(i32, i32, i32)> {
    let mut found = Vec::new();
    for y in 0..code.size() {
        let mut start = None;
        for x in 0..=code.size() {
            match (code.get_module(x, y), start) {
                (true, None) => start = Some(x),
                (false, Some(from)) => {
                    found.push((y, from, x - from));
                    start = None;
                }
                _ => {}
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{QrCode, QrCodeEcc, runs};

    #[test]
    fn runs_cover_the_dark_modules_and_only_them() {
        let code = QrCode::encode_text("https://discord.com/ra/abcdefghijklmnop", QrCodeEcc::Medium).unwrap();
        let mut drawn = vec![vec![false; code.size() as usize]; code.size() as usize];
        for (y, x, length) in runs(&code) {
            for i in x..x + length {
                assert!(!std::mem::replace(&mut drawn[y as usize][i as usize], true), "drawn twice");
            }
        }
        for y in 0..code.size() {
            for x in 0..code.size() {
                assert_eq!(drawn[y as usize][x as usize], code.get_module(x, y));
            }
        }
    }
}
