use crate::{
    bridge::follow,
    i18n::{Translate, settings as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::Change;
use turbocord_ui::{
    controls::switch,
    page::{SettingRow, setting_group},
};

pub struct Chat {
    _follow: Subscription,
}

impl Chat {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.has(Change::Settings) {
                cx.notify();
            }
        });
        Self { _follow: follow }
    }
}

impl Render for Chat {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (typing, members) = cx.core().read(|s| (s.settings.send_typing, s.settings.show_member_list));
        let rows = [
            SettingRow::new(cx.t(t::SEND_TYPING)).control(switch(
                "typing",
                cx.t(t::SEND_TYPING),
                typing,
                |on, _, cx| {
                    let on = *on;
                    cx.core().update_settings(|s| s.send_typing = on);
                },
            )),
            SettingRow::new(cx.t(t::SHOW_MEMBERS)).control(switch(
                "members",
                cx.t(t::SHOW_MEMBERS),
                members,
                |on, _, cx| {
                    let on = *on;
                    cx.core().update_settings(|s| s.show_member_list = on);
                },
            )),
        ];
        setting_group(None, rows.map(IntoElement::into_any_element), cx)
    }
}
