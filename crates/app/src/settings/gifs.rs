//! Where GIFs come from, and the keys that some sources want.

use crate::{
    bridge::follow,
    dialogs::form::Form,
    i18n::{Translate, common, preferences as t},
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Settings, gif::GifSource};
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, switch},
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct Gifs {
    _follow: Subscription,
}

struct Provider {
    source: GifSource,
    name: &'static str,
    /// Where people get a key.
    site: &'static str,
    address: &'static str,
}

const PROVIDERS: [Provider; 2] = [
    Provider {
        source: GifSource::Klipy,
        name: "KLIPY",
        site: "partner.klipy.com",
        address: "https://partner.klipy.com/api-keys",
    },
    Provider {
        source: GifSource::Giphy,
        name: "GIPHY",
        site: "developers.giphy.com",
        address: "https://developers.giphy.com/dashboard/",
    },
];

impl Gifs {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.has(Change::Settings) {
                cx.notify();
            }
        });
        Self { _follow: follow }
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                cx.update(|cx| cx.core().update_settings(|s| s.gifs.folder = paths.into_iter().next()));
            }
        })
        .detach();
    }
}

fn ask_key(source: GifSource, name: &'static str, window: &mut Window, cx: &mut App) {
    Form::new(t::key_title(cx.lang(), name), cx.t(common::SAVE))
        .text(cx.t(t::KEY_TEXT))
        .field(cx.t(t::KEY_FIELD), "")
        .open(window, cx, move |values, core| async move { core.set_gif_key(source, values.into_iter().next()).await });
}

fn on(id: &'static str, title: SharedString, on: bool, change: fn(&mut Settings, bool)) -> impl IntoElement {
    switch(id, title, on, move |on, _, cx| {
        let on = *on;
        cx.core().update_settings(|s| change(s, on));
    })
}

impl Render for Gifs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let gap = cx.ui().metrics().gap;
        let (wanted, keys, favourites) =
            cx.core().read(|s| (s.settings.gifs.clone(), s.gif_keys.clone(), s.saved.gif_favourites.len()));
        let mut rows = vec![
            SettingRow::new(cx.t(t::OWN_SEARCH))
                .detail(cx.t(t::OWN_SEARCH_DETAIL))
                .control(on("instance", cx.t(t::OWN_SEARCH), wanted.instance, |s, on| s.gifs.instance = on))
                .into_any_element(),
        ];
        for Provider { source, name, site, address } in PROVIDERS {
            let known = keys.contains(&source);
            let (enabled, change): (_, fn(&mut Settings, bool)) = match source {
                GifSource::Klipy => (wanted.klipy, |s, on| s.gifs.klipy = on),
                _ => (wanted.giphy, |s, on| s.gifs.giphy = on),
            };
            let detail = if known { cx.t(t::KEY_SET) } else { t::key_needed(cx.lang(), site).into() };
            let ask = move |_: &ClickEvent, window: &mut Window, cx: &mut App| ask_key(source, name, window, cx);
            let label = |text: &str| ElementId::Name(format!("{name}-{text}").into());
            let actions = if known {
                vec![
                    button(label("replace"), cx.t(t::REPLACE_KEY), Emphasis::Text, cx).on_click(ask),
                    button(label("forget"), cx.t(t::FORGET_KEY), Emphasis::Text, cx).on_click(move |_, _, cx| {
                        act(cx, |core| async move { core.set_gif_key(source, None).await });
                    }),
                ]
            } else {
                vec![
                    button(label("get"), cx.t(t::GET_KEY), Emphasis::Text, cx)
                        .on_click(move |_, _, cx| _ = turbocord_ui::open_link(address, cx)),
                    button(label("add"), cx.t(t::ADD_KEY), Emphasis::Tonal, cx).on_click(ask),
                ]
            };
            let control = div().flex().items_center().gap(px(gap)).children(actions).child(on(
                name,
                name.into(),
                enabled,
                change,
            ));
            rows.push(SettingRow::new(name).detail(detail).control(control).into_any_element());
        }
        rows.push(
            SettingRow::new(cx.t(t::FAVOURITES))
                .detail(t::favourites_detail(cx.lang(), favourites))
                .control(on("favourites", cx.t(t::FAVOURITES), wanted.favourites, |s, on| s.gifs.favourites = on))
                .into_any_element(),
        );
        let folder = wanted.folder.as_ref().map(|f| f.display().to_string());
        let remove = folder.is_some().then(|| {
            button("no-folder", cx.t(t::REMOVE), Emphasis::Text, cx)
                .on_click(|_, _, cx| cx.core().update_settings(|s| s.gifs.folder = None))
        });
        rows.push(
            SettingRow::new(cx.t(t::FOLDER))
                .detail(folder.map_or_else(|| cx.t(t::FOLDER_NONE), Into::into))
                .control(
                    div().flex().gap(px(gap)).children(remove).child(
                        button("folder", cx.t(t::CHOOSE), Emphasis::Tonal, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.browse(cx))),
                    ),
                )
                .into_any_element(),
        );
        let safe = [SettingRow::new(cx.t(t::SAFE))
            .detail(cx.t(t::SAFE_DETAIL))
            .control(on("safe", cx.t(t::SAFE), wanted.safe, |s, on| s.gifs.safe = on))
            .into_any_element()];
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(
                div()
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(cx.t(t::SOURCES_DETAIL)),
            )
            .child(setting_group(Some(cx.t(t::SOURCES)), rows, cx))
            .child(setting_group(None, safe, cx))
    }
}
