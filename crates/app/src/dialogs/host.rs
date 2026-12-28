//! What it takes to run one's own server, from nothing to the first invitation.

use crate::{
    accounts::Accounts,
    i18n::{Lang, Text, Translate, host as t},
    overlay,
    shared::copy,
};
use gpui_kit::{prelude::*, *};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button},
    icons::Glyph,
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

const GUIDE: &str = "https://github.com/loicdelaunay/TurboCord/blob/main/docs/SELF_HOSTING.md";

/// The same as in docs/SELF_HOSTING.md.
fn commands(lang: Lang) -> String {
    let domain = if lang == Lang::French { "chat.exemple.fr" } else { "chat.example.org" };
    format!(
        "git clone https://github.com/loicdelaunay/TurboCord\n\
         cd TurboCord/deploy\n\
         echo \"TURBOCORD_DOMAIN={domain}\" > .env\n\
         docker compose run --rm server init --owner alice\n\
         docker compose up -d"
    )
}

fn guide(lang: Lang) -> String {
    let language = if lang == Lang::French { "français" } else { "english" };
    format!("{GUIDE}#{language}")
}

struct Host;

pub fn open(window: &mut Window, cx: &mut App) {
    let view = cx.new(|_| Host);
    overlay::dialog(view, window, cx);
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let step = |number: usize, title: Text, detail: Text, more: Option<AnyElement>| {
            div()
                .flex()
                .gap(px(m.padding * 0.75))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(28.0))
                        .rounded_full()
                        .bg(color(ColorRole::PRIMARY_CONTAINER))
                        .text_color(color(ColorRole::ON_PRIMARY_CONTAINER))
                        .type_scale(Type::Label)
                        .child(number.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(4.0))
                        .child(div().type_scale(Type::Label).child(cx.t(title)))
                        .child(div().type_scale(Type::Body).text_color(muted).child(cx.t(detail)))
                        .children(more),
                )
        };
        let code = commands(lang);
        let copied = code.clone();
        let block = div()
            .relative()
            .mt(px(4.0))
            .p(px(10.0))
            .pr(px(40.0))
            .rounded(cx.ui().radius(10.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
            .text_color(color(ColorRole::ON_SURFACE))
            .font_family(cx.ui().mono_family())
            .text_size(turbocord_ui::theme::text_px(12.0))
            .line_height(relative(1.5))
            .children(code.lines().map(|line| div().child(line.to_owned())).collect::<Vec<_>>())
            .child(
                div().absolute().top(px(4.0)).right(px(4.0)).child(
                    IconBtn::new("copy", Glyph::Copy, cx.t(t::COPY_COMMANDS))
                        .on_click(move |_, _, cx| copy(copied.clone(), cx)),
                ),
            );
        dialog("host", cx.t(t::TITLE), |window, cx| _ = overlay::close(window, cx))
            .max_width(600.0)
            .content(
                dialog_body()
                    .gap(px(m.padding))
                    .child(div().text_color(muted).child(cx.t(t::INTRO)))
                    .child(step(1, t::STEP_1, t::STEP_1_D, None))
                    .child(step(2, t::STEP_2, t::STEP_2_D, Some(block.into_any_element())))
                    .child(step(3, t::STEP_3, t::STEP_3_D, None))
                    .child(step(4, t::STEP_4, t::STEP_4_D, None)),
            )
            .action(
                button("guide", cx.t(t::GUIDE), Emphasis::Text, cx)
                    .on_click(move |_, _, cx| _ = turbocord_ui::open_link(&guide(cx.lang()), cx)),
            )
            .action(button("connect", cx.t(t::CONNECT), Emphasis::Filled, cx).on_click(|_, window, cx| {
                overlay::close(window, cx);
                Accounts::open_address(window, cx);
            }))
    }
}
