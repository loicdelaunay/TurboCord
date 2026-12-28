use crate::{
    bridge::follow,
    i18n::{Translate, settings as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::Change;
use turbocord_ui::{
    controls::{Emphasis, button, switch},
    page::{SettingRow, setting_group},
};

pub struct Advanced {
    _follow: Subscription,
}

impl Advanced {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.has(Change::Settings) {
                cx.notify();
            }
        });
        Self { _follow: follow }
    }
}

impl Render for Advanced {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on = cx.core().read(|s| s.settings.developer_mode);
        let folder = cx.shared().data_dir.clone();
        let rows = [
            SettingRow::new(cx.t(t::DEVELOPER)).detail(cx.t(t::DEVELOPER_DETAIL)).control(switch(
                "developer",
                cx.t(t::DEVELOPER),
                on,
                |on, _, cx| {
                    let on = *on;
                    cx.core().update_settings(|s| s.developer_mode = on);
                },
            )),
            SettingRow::new(cx.t(t::DATA_FOLDER)).detail(folder.display().to_string()).control(
                button("folder", cx.t(t::OPEN_FOLDER), Emphasis::Tonal, cx)
                    .on_click(move |_, _, cx| cx.open_with_system(&folder)),
            ),
        ];
        setting_group(None, rows.map(IntoElement::into_any_element), cx)
    }
}
