//! Login with a phone.

use super::Accounts;
use crate::{
    errors,
    i18n::{Translate, accounts as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use qrcodegen::{QrCode, QrCodeEcc};
use std::rc::Rc;
use turbocord_core::{QrStep, client::Endpoints};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button},
    page::skeleton,
    theme::{ColorRole, color},
};

#[derive(Default)]
pub(super) enum State {
    #[default]
    Waiting,
    Code(Rc<QrCode>),
    Scanned(SharedString),
    /// Refused or expired; another code can be asked for.
    Ended(crate::i18n::Text),
}

/// Side of the drawing, with its margin.
const SIDE: f32 = 220.0;
/// Empty modules around the code: scanners need them.
const MARGIN: i32 = 4;

impl Accounts {
    pub(super) fn show_qr(&mut self, endpoints: Endpoints, window: &mut Window, cx: &mut Context<Self>) {
        self.qr = State::Waiting;
        self.error = None;
        let session = match cx.core().log_in(endpoints) {
            Ok(session) => session,
            Err(e) => {
                self.error = Some(errors::login(&e, cx.lang()));
                return;
            }
        };
        // Leaving the page drops the receiver, which gives up on the login.
        let mut steps = session.qr();
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(step) = steps.recv().await {
                let going = this.update_in(cx, |this, window, cx| {
                    cx.notify();
                    match step {
                        Ok(QrStep::Code(url)) => match QrCode::encode_text(&url, QrCodeEcc::Medium) {
                            Ok(code) => this.qr = State::Code(Rc::new(code)),
                            Err(_) => this.qr = State::Ended(t::QR_EXPIRED),
                        },
                        Ok(QrStep::Scanned(user)) => this.qr = State::Scanned(user.username.into()),
                        Ok(QrStep::Done(instance)) => this.finish(instance, window, cx),
                        Ok(QrStep::Cancelled) => this.qr = State::Ended(t::QR_CANCELLED),
                        Ok(QrStep::Expired) => this.qr = State::Ended(t::QR_EXPIRED),
                        Err(e) => {
                            this.qr = State::Ended(t::QR_EXPIRED);
                            this.error = Some(errors::login(&e, cx.lang()));
                        }
                    }
                });
                if going.is_err() {
                    return;
                }
            }
        }));
    }

    pub(super) fn qr_code(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let frame = div().flex().items_center().justify_center().size(px(SIDE));
        let shown = match &self.qr {
            State::Waiting => frame.child(skeleton(px(SIDE), px(SIDE), cx)),
            State::Code(code) => frame.child(drawing(code.clone(), cx)),
            State::Scanned(name) => frame.text_center().child(t::qr_scanned(cx.lang(), name)),
            State::Ended(why) => {
                let again = button("again", cx.t(t::QR_AGAIN), Emphasis::Tonal, cx).on_click(cx.listener(
                    |this, _, window, cx| {
                        if let super::Step::Login { endpoints, .. } = &this.step {
                            let endpoints = endpoints.clone();
                            this.show_qr(endpoints, window, cx);
                            cx.notify();
                        }
                    },
                ));
                frame.flex_col().gap(px(12.0)).child(cx.t(*why)).child(again)
            }
        };
        let detail = if matches!(self.qr, State::Waiting) { t::QR_WAITING } else { t::QR_DETAIL };
        div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .gap(px(16.0))
            .child(shown)
            .child(div().text_center().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(cx.t(detail)))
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
