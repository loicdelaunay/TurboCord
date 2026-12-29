//! Whether a call is encrypted from end to end, and the code that proves it.

use crate::{
    bridge::follow,
    i18n::{Translate, calls as t},
    overlay, popups,
    shared::{AppExt, copy},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::Change;
use turbocord_ui::{
    UiExt,
    base::{IconBtn, Tone, focus_ring},
    controls::{Emphasis, button as text_button},
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// The lock of a call, which opens its code.
pub fn button(encrypted: bool, side: f32, glyph: f32, cx: &App) -> IconBtn {
    let (shape, label) = if encrypted { (Glyph::Lock, t::ENCRYPTED) } else { (Glyph::LockOpen, t::NOT_ENCRYPTED) };
    let lock = IconBtn::new("encryption", shape, cx.t(label)).size(side).icon_size(glyph);
    let lock = if encrypted { lock } else { lock.tone(Tone::Danger) };
    lock.on_click(|e, window, cx| open(e.position(), window, cx))
}

/// The same in words, where there is room.
pub fn chip(encrypted: bool, height: f32, cx: &App) -> Stateful<Div> {
    let m = cx.ui().metrics();
    let (glyph, label, role) = if encrypted {
        (Glyph::Lock, t::ENCRYPTED, ColorRole::ON_SURFACE_VARIANT)
    } else {
        (Glyph::LockOpen, t::NOT_ENCRYPTED, ColorRole::ERROR)
    };
    div()
        .id("encryption")
        .role(Role::Button)
        .aria_label(cx.t(label))
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .h(px(height))
        .px(px(m.gap * 1.25))
        .gap(px(m.gap * 0.75))
        .rounded_full()
        .cursor_pointer()
        .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
        .focus_visible(|s| s.shadow(focus_ring()))
        .type_scale(Type::Small)
        .text_color(color(role))
        .child(icon(glyph, px(m.icon_small)))
        .child(cx.t(label))
        .on_click(|e, window, cx| open(e.position(), window, cx))
}

pub fn open(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let follow = follow(cx, |this: &mut Code, batch, cx| {
            let now = batch.has(Change::Call).then(|| Code::now(cx));
            if let Some(now) = now.filter(|now| *now != this.shown) {
                this.shown = now;
                cx.notify();
            }
        });
        Code { shown: Code::now(cx), _follow: follow }
    });
    let above = at.y > window.bounds().size.height / 2.0;
    overlay::popup(view, at, if above { Anchor::BottomLeft } else { Anchor::TopLeft }, window, cx);
}

struct Code {
    /// Whether it is encrypted, and the digits. `None` once the call is over.
    shown: Option<(bool, Option<String>)>,
    _follow: Subscription,
}

/// By groups of five, on lines of three, as people read them to one another.
fn groups(code: &str) -> Vec<String> {
    let digits: Vec<_> = code.chars().filter(char::is_ascii_digit).collect();
    let groups: Vec<String> = digits.chunks(5).map(|group| group.iter().collect()).collect();
    groups.chunks(3).map(|line| line.join("  ")).collect()
}

impl Code {
    fn now(cx: &App) -> Option<(bool, Option<String>)> {
        // Before it is known, nothing leaves: it is not a call without encryption.
        cx.core().read(|s| s.call.as_ref().map(|call| (call.encrypted != Some(false), call.code.clone())))
    }
}

impl Render for Code {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let (encrypted, code) = self.shown.clone().unwrap_or((true, None));
        let (glyph, title, text) = match (encrypted, &code) {
            (false, _) => (Glyph::LockOpen, t::NOT_ENCRYPTED, t::NOT_ENCRYPTED_DETAIL),
            (true, Some(_)) => (Glyph::Lock, t::ENCRYPTED, t::CODE_DETAIL),
            (true, None) => (Glyph::Lock, t::ENCRYPTED, t::CODE_LATER),
        };
        let said = |text: SharedString| div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text);
        let digits = code.map(|code| {
            let lines = groups(&code).into_iter().map(|line| div().child(line));
            let copied = code.clone();
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(m.gap))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .w_full()
                        .p(px(m.gap * 1.5))
                        .rounded(cx.ui().radius(12.0))
                        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                        .font_family(cx.ui().mono_family())
                        .type_scale(Type::Title)
                        .children(lines),
                )
                .child(
                    text_button("copy", cx.t(t::COPY_CODE), Emphasis::Tonal, cx)
                        .on_click(move |_, _, cx| copy(copied.clone(), cx)),
                )
        });
        let content = div()
            .flex()
            .flex_col()
            .px(px(m.padding))
            .pb(px(m.padding))
            .gap(px(m.gap * 1.5))
            .type_scale(Type::Body)
            .child(said(cx.t(text)))
            .children(digits);
        popups::panel::frame(cx.t(title), glyph, Vec::new(), content.into_any_element(), window, cx).max_w(px(340.0))
    }
}

#[cfg(test)]
mod tests {
    use super::groups;

    #[test]
    fn a_code_reads_by_groups() {
        assert_eq!(groups("012345678901234567890123456789"), ["01234  56789  01234", "56789  01234  56789"]);
        assert!(groups("").is_empty());
    }
}
