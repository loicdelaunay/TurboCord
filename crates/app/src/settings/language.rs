use crate::{
    bridge::follow,
    i18n::{Translate, settings as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Language as Choice};
use turbocord_ui::{
    controls::segmented,
    page::{SettingRow, setting_group},
};

pub struct Language {
    _follow: Subscription,
}

impl Language {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.has(Change::Settings) {
                cx.notify();
            }
        });
        Self { _follow: follow }
    }
}

impl Render for Language {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = match cx.core().read(|s| s.settings.language) {
            Choice::System => "system",
            Choice::French => "fr",
            Choice::English => "en",
        };
        // Languages are written in themselves: whoever is lost finds theirs.
        let options = [
            ("system".into(), cx.t(t::LANGUAGE_SYSTEM)),
            ("fr".into(), "Français".into()),
            ("en".into(), "English".into()),
        ];
        let choice = segmented(
            "language",
            cx.t(t::LANGUAGE),
            options,
            selected,
            |key, _, cx| {
                let language = match key.as_ref() {
                    "fr" => Choice::French,
                    "en" => Choice::English,
                    _ => Choice::System,
                };
                cx.core().update_settings(|s| s.language = language);
            },
            cx,
        );
        let row = SettingRow::new(cx.t(t::LANGUAGE)).detail(cx.t(t::LANGUAGE_DETAIL)).control(choice);
        setting_group(None, [row.into_any_element()], cx)
    }
}
