//! The language of the user, and the language packs.

use crate::{
    format,
    i18n::{Translate, common, languages, translate as t},
    overlay,
    shared::AppExt,
    translate::{self, Progress, Translations},
};
use gpui_kit::{prelude::*, *};
use turbocord_translate::{LICENCE, Language, Packs, State};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button, chip},
    icons::Glyph,
    overlay::MenuEntry,
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct TranslatorSettings {
    /// The packs as first shown: one must not leave the pointer that presses its button.
    order: Vec<Language>,
    _changed: Option<Subscription>,
}

fn with(cx: &mut App, f: impl FnOnce(&mut Translations, &mut Context<Translations>)) {
    if let Some(translations) = translate::shared(cx) {
        translations.update(cx, f);
    }
}

impl TranslatorSettings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { order: Vec::new(), _changed: translate::shared(cx).map(|t| cx.observe(&t, |_, _, cx| cx.notify())) }
    }

    fn own_language(&self, own: Language, cx: &App) -> AnyElement {
        let choose = button("own-language", languages::title(cx.lang(), own), Emphasis::Tonal, cx);
        let choose = choose.on_click(|e, window, cx| {
            overlay::menu(e.position(), window, cx, |_, cx| {
                let chosen = cx.core().read(|s| s.settings.features.translate_to.clone());
                let lang = cx.lang();
                let same = t::as_application(lang, languages::name(lang, translate::of_application(lang)));
                let set = |to: Option<String>| {
                    move |_: &mut Window, cx: &mut App| {
                        let to = to.clone();
                        cx.core().update_settings(|s| s.features.translate_to = to);
                    }
                };
                let mut entries = vec![MenuEntry::new(same, set(None)).checked(chosen.is_none())];
                for (i, language) in languages::all(lang).enumerate() {
                    let checked = chosen.as_deref() == Some(language.code());
                    let entry = MenuEntry::new(languages::title(lang, language), set(Some(language.code().to_owned())))
                        .checked(checked);
                    entries.push(if i == 0 { entry.separated() } else { entry });
                }
                entries
            });
        });
        SettingRow::new(cx.t(t::MY_LANGUAGE)).detail(cx.t(t::MY_LANGUAGE_DETAIL)).control(choose).into_any_element()
    }

    fn read_languages(&self, own: Language, cx: &App) -> AnyElement {
        let read = cx.core().read(|s| s.settings.features.languages_read.clone());
        let chips = languages::all(cx.lang()).filter(|l| *l != own).map(|language| {
            let code = language.code();
            chip(
                ("read", language_id(language)),
                languages::title(cx.lang(), language),
                read.contains(code),
                move |on, _, cx| {
                    let on = *on;
                    cx.core().update_settings(|s| {
                        let read = &mut s.features.languages_read;
                        if on {
                            read.insert(code.to_owned())
                        } else {
                            read.remove(code)
                        };
                    });
                },
            )
        });
        let chips = div().flex().flex_wrap().gap(px(cx.ui().metrics().gap)).children(chips.collect::<Vec<_>>());
        SettingRow::new(cx.t(t::READ)).detail(cx.t(t::READ_DETAIL)).below().control(chips).into_any_element()
    }

    fn pack(&self, language: Language, needed: bool, packs: &Translations, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let m = cx.ui().metrics();
        let name = languages::title(lang, language);
        let size = format::bytes(lang, Packs::size(language));
        let id = |what: &'static str| (what, language_id(language));
        let (progress, state) = (packs.progress(language), packs.state(language));
        let get = |label: SharedString, about: String| {
            button(id("get"), label, Emphasis::Tonal, cx)
                .accessibility_label(about)
                .on_click(move |_, _, cx| with(cx, |t, cx| t.download(language, cx)))
        };
        let delete = || {
            IconBtn::new(id("delete"), Glyph::Delete, t::delete_pack(lang, &name))
                .on_click(move |_, _, cx| with(cx, |t, cx| t.delete(language, cx)))
        };
        let mut row = div().flex().items_center().gap(px(m.gap));
        let mut ink = ColorRole::ON_SURFACE_VARIANT;
        let mut share = None;
        let detail = match (progress, state) {
            (Some(Progress::Running(done)), _) => {
                share = Some(done as f32 / Packs::size(language).max(1) as f32);
                row = row.child(
                    button(id("cancel"), cx.t(t::CANCEL), Emphasis::Text, cx)
                        .accessibility_label(t::cancel_pack(lang, &name))
                        .on_click(move |_, _, cx| with(cx, |t, cx| t.cancel(language, cx))),
                );
                t::downloading(lang, format::bytes(lang, done), size)
            }
            (_, State::Installed) => {
                row = row.child(delete());
                t::installed(lang, size)
            }
            (failed, state) => {
                let begun = if let State::Begun(done) = state { Some(done) } else { None };
                let (label, about) = match begun {
                    Some(_) => (cx.t(t::RESUME), t::resume_pack(lang, &name)),
                    None if failed.is_some() => (cx.t(common::RETRY), t::download_pack(lang, &name)),
                    None => (cx.t(t::DOWNLOAD), t::download_pack(lang, &name)),
                };
                row = row.children(begun.map(|_| delete())).child(get(label, about));
                match (failed, begun) {
                    (Some(Progress::Failed(why)), _) => {
                        ink = ColorRole::ERROR;
                        why.get(lang).to_owned()
                    }
                    (_, Some(done)) => t::begun(lang, format::bytes(lang, done), size),
                    _ if needed => format!("{size} · {}", cx.t(t::NEEDED)),
                    _ => size,
                }
            }
        };
        let bar = share.map(|share| {
            div()
                .w_full()
                .h(px(4.0))
                .mt(px(4.0))
                .rounded_full()
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .child(div().h_full().w(relative(share.clamp(0.0, 1.0))).rounded_full().bg(color(ColorRole::PRIMARY)))
        });
        div()
            .flex()
            .items_center()
            .min_h(px(m.list_row))
            .py(px(m.gap * 0.5))
            .gap(px(m.padding))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_scale(Type::Label).child(name))
                    .child(div().type_scale(Type::Small).text_color(color(ink)).child(detail))
                    .children(bar),
            )
            .child(row.flex_none())
            .into_any_element()
    }
}

/// Identifiers of elements are made of numbers.
fn language_id(language: Language) -> usize {
    Language::all().position(|l| l == language).unwrap_or(0)
}

impl Render for TranslatorSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(translations) = translate::shared(cx) else { return div() };
        let packs = translations.read(cx);
        let own = translate::own_language(cx);
        let lang = cx.lang();
        if self.order.is_empty() {
            self.order = languages::all(lang).filter(|l| *l != Language::ENGLISH).collect();
            // What one has, or needs, before what one could have.
            self.order.sort_by_key(|l| (*l != own, packs.state(*l) == State::Absent));
        }
        let about = SettingRow::new(cx.t(t::PACKS)).detail(format!(
            "{} {}",
            t::packs_detail(lang, format::bytes(lang, packs.used())),
            t::source(lang, LICENCE)
        ));
        let mut rows = vec![self.own_language(own, cx), self.read_languages(own, cx), about.into_any_element()];
        rows.extend(self.order.iter().map(|language| self.pack(*language, *language == own, packs, cx)));
        setting_group(Some(cx.t(t::SECTION)), rows, cx)
    }
}
