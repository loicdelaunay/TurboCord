use crate::{
    bridge::follow,
    dev,
    i18n::{Text, Translate, dev as d, settings as t},
    interface,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::Change;
use turbocord_ui::{
    controls::{Emphasis, button, switch},
    page::{SettingRow, setting_group},
};

pub struct Advanced {
    _subscriptions: [Subscription; 2],
}

impl Advanced {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let hub = cx.hub();
        let subscriptions = [
            follow(cx, |_, batch, cx| {
                if batch.has(Change::Settings) {
                    cx.notify();
                }
            }),
            cx.subscribe(&hub, |_, _, _: &dev::Changed, cx| cx.notify()),
        ];
        Self { _subscriptions: subscriptions }
    }
}

fn tool(id: &'static str, title: Text, detail: Text, on: bool, set: fn(&mut dev::Open, bool), cx: &App) -> SettingRow {
    SettingRow::new(cx.t(title)).detail(cx.t(detail)).control(switch(id, cx.t(title), on, move |on, _, cx| {
        let on = *on;
        dev::change(cx, |open| set(open, on));
    }))
}

impl Render for Advanced {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on = dev::is_on(cx);
        let folder = cx.shared().data_dir.clone();
        let mut rows = vec![SettingRow::new(cx.t(t::DEVELOPER)).detail(cx.t(t::DEVELOPER_DETAIL)).control(switch(
            "developer",
            cx.t(t::DEVELOPER),
            on,
            |on, _, cx| {
                let on = *on;
                cx.core().update_settings(|s| s.developer_mode = on);
            },
        ))];
        if on {
            let open = interface::read(cx.core()).tools;
            rows.push(tool("panel", d::TOOLS, d::TOOLS_DETAIL, open.panel, |o, on| o.panel = on, cx));
            rows.push(tool("overlay", d::OVERLAY, d::OVERLAY_DETAIL, open.overlay, |o, on| o.overlay = on, cx));
        }
        rows.push(
            SettingRow::new(cx.t(t::DATA_FOLDER)).detail(folder.display().to_string()).control(
                button("folder", cx.t(t::OPEN_FOLDER), Emphasis::Tonal, cx)
                    .on_click(move |_, _, cx| cx.open_with_system(&folder)),
            ),
        );
        setting_group(None, rows.into_iter().map(IntoElement::into_any_element), cx)
    }
}
