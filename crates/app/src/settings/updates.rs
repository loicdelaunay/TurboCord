use crate::{
    bridge::follow,
    format,
    i18n::{Text, Translate, updates as t},
    shared::AppExt,
    updates::{self, State, percent},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::Change;
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, segmented, switch},
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};
use turbocord_update::{Manual, Unmanaged};

pub struct Updates {
    calling: bool,
    _follow: Subscription,
}

const MODES: [(&str, Text); 3] = [("automatic", t::AUTOMATIC), ("notify", t::NOTIFY), ("off", t::OFF)];

impl Updates {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            // Who talks in a call changes nothing here.
            let calling = updates::in_call(cx);
            if std::mem::replace(&mut this.calling, calling) != calling || batch.has(Change::Settings) {
                cx.notify();
            }
        });
        let follow = match updates::updater(cx) {
            Some(updater) => Subscription::join(follow, cx.observe(&updater, |_, _, cx| cx.notify())),
            None => follow,
        };
        Self { calling: updates::in_call(cx), _follow: follow }
    }

    /// What is known, and the button that goes with it.
    fn state(&self, cx: &App) -> SettingRow {
        let lang = cx.lang();
        let current = SettingRow::new(t::current(lang, updates::current()));
        let Some(entity) = updates::updater(cx) else { return current };
        let check = |busy: bool| {
            let entity = entity.clone();
            button("check", cx.t(t::CHECK_NOW), Emphasis::Tonal, cx)
                .disabled(busy)
                .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.check(false, cx)))
        };
        let page = |url: String| {
            button("page", cx.t(t::OPEN_PAGE), Emphasis::Tonal, cx)
                .on_click(move |_, _, cx| _ = turbocord_ui::open_link(&url, cx))
        };
        match &entity.read(cx).state {
            State::Disabled => {
                let url = format!("{}/releases", updates::repository().url());
                current.detail(cx.t(t::NO_KEY)).control(page(url))
            }
            State::NotChecked => current.detail(cx.t(t::NOT_CHECKED)).control(check(false)),
            State::Checking => current.detail(cx.t(t::CHECKING)).control(check(true)),
            State::UpToDate => current.detail(cx.t(t::UP_TO_DATE)).control(check(false)),
            State::Failed => current.detail(cx.t(t::FAILED)).control(check(false)),
            State::Available(update) => {
                let entity = entity.clone();
                current.detail(t::available(lang, &update.version, format::bytes(lang, update.size))).control(
                    button("download", cx.t(t::DOWNLOAD), Emphasis::Filled, cx)
                        .on_click(move |_, _, cx| entity.update(cx, |this, cx| this.download(cx))),
                )
            }
            State::Downloading { version, done, total } => {
                current.detail(t::downloading(lang, version, percent(done, *total)))
            }
            State::Ready(version) => {
                let entity = entity.clone();
                let calling = updates::in_call(cx);
                let when = if calling { t::READY_CALL } else { t::READY_DETAIL };
                let detail = format!("{}. {}", t::ready(lang, version), when.get(lang));
                current.detail(detail).control(
                    button("restart", cx.t(t::RESTART), Emphasis::Filled, cx)
                        .disabled(calling)
                        .on_click(move |_, _, cx| entity.read(cx).restart(cx)),
                )
            }
            State::Manual { version, reason, url } => {
                let why = match reason {
                    Manual::Unmanaged(Unmanaged::Flatpak | Unmanaged::Snap | Unmanaged::PackageManager) => {
                        t::MANUAL_PACKAGE
                    }
                    Manual::Unmanaged(_) => t::MANUAL_PLACE,
                    Manual::NoFile => t::MANUAL_NO_FILE,
                    Manual::TooOld => t::MANUAL_TOO_OLD,
                };
                let detail = format!("{}. {}", t::manual(lang, version), why.get(lang));
                current.detail(detail).control(page(url.clone()))
            }
            State::Rejected(version) => current.detail(t::rejected(lang, version)).control(check(false)),
        }
    }
}

impl Render for Updates {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = cx.core().read(|s| s.settings.updates.clone());
        let mode = match (s.check, s.download) {
            (false, _) => "off",
            (true, true) => "automatic",
            (true, false) => "notify",
        };
        let modes = MODES.map(|(key, label)| (SharedString::from(key), cx.t(label)));
        let choice = segmented(
            "mode",
            cx.t(t::MODE),
            modes,
            mode,
            |key, _, cx| {
                let (check, download) = (key.as_ref() != "off", key.as_ref() == "automatic");
                cx.core().update_settings(|s| (s.updates.check, s.updates.download) = (check, download));
            },
            cx,
        );
        let extensions = switch("extensions", cx.t(t::EXTENSIONS), s.plugins, |on, _, cx| {
            let on = *on;
            cx.core().update_settings(|s| s.updates.plugins = on);
        });
        let mut rows = vec![
            SettingRow::new(cx.t(t::MODE)).detail(cx.t(t::MODE_DETAIL)).below().control(choice).into_any_element(),
        ];
        if s.check {
            let row = SettingRow::new(cx.t(t::EXTENSIONS)).detail(cx.t(t::EXTENSIONS_DETAIL)).control(extensions);
            rows.push(row.into_any_element());
        }
        let notes = updates::updater(cx).and_then(|u| u.read(cx).notes.clone()).map(|notes| {
            let text = div()
                .py(px(cx.ui().metrics().gap))
                .type_scale(Type::Body)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(notes);
            setting_group(Some(cx.t(t::NOTES)), [text.into_any_element()], cx)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(setting_group(None, [self.state(cx).into_any_element()], cx))
            .children(notes)
            .child(setting_group(None, rows, cx))
    }
}
