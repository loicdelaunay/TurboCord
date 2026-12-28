use crate::i18n::{Translate, settings as t};
use gpui_kit::{prelude::*, *};
use turbocord_ui::{
    controls::{Emphasis, button},
    page::{SettingRow, setting_group},
};

pub struct About;

impl Render for About {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = [
            SettingRow::new("TurboCord").detail(cx.t(t::ABOUT_TEXT)),
            SettingRow::new(t::version(cx.lang(), env!("CARGO_PKG_VERSION"))).detail(cx.t(t::LICENCE)).control(
                button("source", cx.t(t::SOURCE), Emphasis::Tonal, cx)
                    .on_click(|_, _, cx| _ = turbocord_ui::open_link(env!("CARGO_PKG_REPOSITORY"), cx)),
            ),
        ];
        setting_group(None, rows.map(IntoElement::into_any_element), cx)
    }
}
