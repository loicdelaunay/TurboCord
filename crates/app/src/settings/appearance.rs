use crate::{
    bridge::follow,
    i18n::{Text, Translate, settings as t},
    look::Look,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Animations, Appearance as Mode, Change, Density, Settings};
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{segmented, switch},
    icons::{Glyph, icon},
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct Appearance {
    _follow: Subscription,
}

const MODES: [(&str, Text, Mode); 3] = [
    ("system", t::MODE_SYSTEM, Mode::System),
    ("light", t::MODE_LIGHT, Mode::Light),
    ("dark", t::MODE_DARK, Mode::Dark),
];
const DENSITIES: [(&str, Text, Density); 4] = [
    ("super-compact", t::SUPER_COMPACT, Density::SuperCompact),
    ("compact", t::COMPACT, Density::Compact),
    ("normal", t::NORMAL, Density::Normal),
    ("large", t::LARGE, Density::Large),
];
const ANIMATIONS: [(&str, Text, Animations); 3] = [
    ("always", t::ALWAYS, Animations::Always),
    ("on-hover", t::ON_HOVER, Animations::OnHover),
    ("never", t::NEVER, Animations::Never),
];

/// A choice between a few values, applied at once.
fn choice<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    label: Text,
    values: &'static [(&'static str, Text, T); N],
    current: T,
    set: fn(&mut Settings, T),
    cx: &App,
) -> impl IntoElement + use<T, N> {
    let selected = values.iter().find(|(.., v)| *v == current).map_or("", |(key, ..)| *key);
    let options: Vec<_> = values.iter().map(|(key, label, _)| (SharedString::from(*key), cx.t(*label))).collect();
    segmented(
        id,
        cx.t(label),
        options,
        selected,
        move |key, _, cx| {
            if let Some((.., value)) = values.iter().find(|(k, ..)| *k == key.as_ref()) {
                cx.core().update_settings(|s| set(s, *value));
            }
        },
        cx,
    )
}

impl Appearance {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.has(Change::Settings) {
                cx.notify();
            }
        });
        Self { _follow: follow }
    }

    fn themes(&self, current: &str, cx: &App) -> impl IntoElement + use<> {
        let cards = cx.global::<Look>().library.entries.iter().map(|entry| {
            let (id, theme) = (entry.theme.id.clone(), &entry.theme);
            let selected = id == current;
            div()
                .id(ElementId::Name(id.clone().into()))
                .role(Role::RadioButton)
                .aria_label(theme.name.clone())
                .aria_selected(selected)
                .tab_index(0)
                .flex()
                .items_center()
                .gap(px(10.0))
                .w(px(168.0))
                .p(px(10.0))
                .rounded(cx.ui().radius(12.0))
                .bg(color(if selected { ColorRole::SECONDARY_CONTAINER } else { ColorRole::SURFACE_CONTAINER_HIGH }))
                .cursor_pointer()
                .hover(|s| s.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(28.0))
                        .rounded_full()
                        .bg(rgb(theme.seed.to_u32()))
                        .text_color(white())
                        .children(selected.then(|| icon(Glyph::Check, px(18.0)))),
                )
                .child(div().min_w_0().truncate().type_scale(Type::Label).child(theme.name.clone()))
                .on_click(move |_, _, cx| cx.core().update_settings(|s| s.theme.clone_from(&id)))
        });
        div().flex().flex_wrap().gap(px(8.0)).children(cards.collect::<Vec<_>>())
    }
}

impl Render for Appearance {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = cx.core().read(|s| s.settings.clone());
        let zoom = |id: &'static str, glyph, step: i32| {
            IconBtn::new(id, glyph, cx.t(t::ZOOM)).on_click(move |_, _, cx| {
                cx.core().update_settings(|s| s.zoom = (i32::from(s.zoom) + step).clamp(50, 200) as u16);
            })
        };
        let zoom = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(zoom("zoom-out", Glyph::ChevronLeft, -10))
            .child(div().w(px(56.0)).text_center().child(format!("{} %", s.zoom)))
            .child(zoom("zoom-in", Glyph::ChevronRight, 10));
        let auto = switch("auto-density", cx.t(t::AUTO_DENSITY), s.auto_density, |on, _, cx| {
            let on = *on;
            cx.core().update_settings(|s| s.auto_density = on);
        });
        let look = [
            SettingRow::new(cx.t(t::MODE)).control(choice(
                "mode",
                t::MODE,
                &MODES,
                s.appearance,
                |s, v| s.appearance = v,
                cx,
            )),
            SettingRow::new(cx.t(t::THEME)).below().control(self.themes(&s.theme, cx)),
        ];
        let space = [
            SettingRow::new(cx.t(t::DENSITY)).detail(cx.t(t::DENSITY_DETAIL)).below().control(choice(
                "density",
                t::DENSITY,
                &DENSITIES,
                s.density,
                // Choosing one is wanting it now.
                |s, v| (s.density, s.auto_density) = (v, false),
                cx,
            )),
            SettingRow::new(cx.t(t::AUTO_DENSITY)).detail(cx.t(t::AUTO_DENSITY_DETAIL)).control(auto),
            SettingRow::new(cx.t(t::ZOOM)).control(zoom),
            SettingRow::new(cx.t(t::ANIMATIONS)).control(choice(
                "animations",
                t::ANIMATIONS,
                &ANIMATIONS,
                s.animations,
                |s, v| s.animations = v,
                cx,
            )),
        ];
        let rows = |rows: Vec<SettingRow>| rows.into_iter().map(IntoElement::into_any_element).collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(setting_group(None, rows(look.into()), cx))
            .child(setting_group(None, rows(space.into()), cx))
    }
}
