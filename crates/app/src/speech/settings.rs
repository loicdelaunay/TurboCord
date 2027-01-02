//! The models on the disk, and those that could be.

use super::{Speech, shared};
use crate::{
    format,
    i18n::{Translate, languages, speech as t, translate as tr},
};
use gpui_kit::{prelude::*, *};
use turbocord_speech::{LICENCE, Language, Need, Packs, State};
use turbocord_ui::{
    base::IconBtn,
    controls::{Emphasis, button},
    icons::Glyph,
    overlay::MenuEntry,
    page::{SettingRow, setting_group},
};

pub struct SpeechSettings {
    _changed: Option<Subscription>,
}

fn with(cx: &mut App, f: impl FnOnce(&mut Speech, &mut Context<Speech>)) {
    if let Some(speech) = shared(cx) {
        speech.update(cx, f);
    }
}

/// Languages that share a model come and go together: each group once, the one of the application first.
fn groups(cx: &App) -> Vec<Vec<Language>> {
    let mut groups: Vec<Vec<Language>> = Vec::new();
    for language in Language::all() {
        if !groups.iter().any(|group| group.contains(&language)) {
            groups.push(language.together());
        }
    }
    let own = Language::from_code(crate::translate::own_language(cx).code());
    groups.sort_by_key(|group| !own.is_some_and(|own| group.contains(&own)));
    groups
}

impl SpeechSettings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { _changed: shared(cx).map(|speech| cx.observe(&speech, |_, _, cx| cx.notify())) }
    }
}

impl Render for SpeechSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(speech) = shared(cx) else { return div() };
        let (speech, lang) = (speech.read(cx), cx.lang());
        let names =
            |group: &[Language]| group.iter().map(|l| languages::spoken(lang, *l)).collect::<Vec<_>>().join(", ");
        let groups = groups(cx);
        let needed = |group: &[Language]| Need::Language(group[0]);
        let (there, others): (Vec<_>, Vec<_>) = groups.into_iter().partition(|group| {
            group.iter().any(|l| speech.progress(Need::Language(*l)).is_some())
                || speech.packs().state(needed(group)) != State::Absent
        });
        let add = button("add", cx.t(t::ADD_LANGUAGE), Emphasis::Tonal, cx).on_click(move |e, window, cx| {
            let others = others.clone();
            crate::overlay::menu(e.position(), window, cx, move |_, cx| {
                let lang = cx.lang();
                let entry = |group: &Vec<Language>| {
                    let need = Need::Language(group[0]);
                    let names = group.iter().map(|l| languages::spoken(lang, *l)).collect::<Vec<_>>().join(", ");
                    MenuEntry::new(names, move |_, cx| with(cx, |speech, cx| drop(speech.fetch(need, cx))))
                };
                others.iter().map(entry).collect()
            });
        });
        let used = format::bytes(lang, speech.packs().used());
        let about = SettingRow::new(cx.t(t::MODELS)).detail(t::models(lang, used, LICENCE)).control(add);
        let mut rows = vec![about.into_any_element()];
        rows.extend(there.iter().enumerate().map(|(i, group)| {
            let coming = group.iter().map(|l| Need::Language(*l)).find(|need| speech.progress(*need).is_some());
            let size = format::bytes(lang, Packs::size(needed(group)));
            let language = group[0];
            let (detail, control) = match coming {
                Some(need) => {
                    let received = format::bytes(lang, speech.progress(need).unwrap_or(0));
                    let cancel = button(("cancel", i), cx.t(tr::CANCEL), Emphasis::Text, cx)
                        .on_click(move |_, _, cx| with(cx, |speech, cx| speech.cancel(need, cx)));
                    (t::downloading(lang, received, size), cancel.into_any_element())
                }
                None => {
                    let whole = speech.packs().has(needed(group));
                    let resume = (!whole).then(|| {
                        button(("resume", i), cx.t(tr::RESUME), Emphasis::Tonal, cx).on_click(move |_, _, cx| {
                            with(cx, |speech, cx| drop(speech.fetch(Need::Language(language), cx)));
                        })
                    });
                    let delete = IconBtn::new(("delete", i), Glyph::Delete, t::delete_model(lang, names(group)))
                        .on_click(move |_, _, cx| with(cx, |speech, cx| speech.delete(language, cx)));
                    let detail = if whole { tr::installed(lang, size) } else { cx.t(t::STOPPED).to_string() };
                    (detail, div().flex().items_center().children(resume).child(delete).into_any_element())
                }
            };
            SettingRow::new(names(group)).detail(detail).control(control).into_any_element()
        }));
        setting_group(Some(cx.t(t::SECTION)), rows, cx)
    }
}
