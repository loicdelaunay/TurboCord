//! Themes and densities as small pictures of the window.

use crate::{
    i18n::{Translate, themes as th},
    look::{Look, ui_theme},
};
use gpui_kit::{prelude::*, *};
use std::collections::HashMap;
use turbocord_core::Density;
use turbocord_theme::Theme;
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    icons::{Glyph, icon},
    theme::{ColorRole, Type, TypeExt, color, text_px, tint},
};

/// The few colours a theme is recognized by. Deriving them takes long enough to
/// do it once.
#[derive(Clone, Copy)]
struct Swatches {
    rail: Hsla,
    side: Hsla,
    chat: Hsla,
    text: Hsla,
    quiet: Hsla,
    accent: Hsla,
    selected: Hsla,
    danger: Hsla,
}

impl Swatches {
    fn of(theme: &Theme, dark: bool) -> Self {
        let dark = theme.is_dark(dark);
        let scheme = ui_theme(theme, dark).scheme();
        let get = |role| Hsla::from(rgb(scheme.get(role).to_argb() & 0xFF_FFFF));
        Self {
            rail: get(ColorRole::SURFACE_CONTAINER_LOWEST),
            side: get(ColorRole::SURFACE_CONTAINER_LOW),
            chat: get(ColorRole::SURFACE),
            text: get(ColorRole::ON_SURFACE),
            quiet: get(ColorRole::ON_SURFACE_VARIANT),
            accent: get(ColorRole::PRIMARY),
            selected: get(ColorRole::SECONDARY_CONTAINER),
            danger: get(if dark { ColorRole::ERROR_CONTAINER } else { ColorRole::ERROR }),
        }
    }
}

#[derive(Default)]
pub struct Previews(HashMap<String, (Theme, bool, Swatches)>);

impl Previews {
    fn get(&mut self, theme: &Theme, dark: bool) -> Swatches {
        if let Some((known, was_dark, swatches)) = self.0.get(&theme.id)
            && known == theme
            && *was_dark == dark
        {
            return *swatches;
        }
        let swatches = Swatches::of(theme, dark);
        self.0.insert(theme.id.clone(), (theme.clone(), dark, swatches));
        swatches
    }
}

fn line(width: f32, ink: Hsla) -> Div {
    div().w(px(width)).h(px(4.0)).rounded_full().bg(ink)
}

/// The window in small: servers, channels, messages.
fn picture(s: Swatches, theme: &Theme) -> Div {
    let corner = |side: f32| px(side * (theme.shape.scale * 0.5).min(1.0));
    let person = |ink: Hsla, first: f32, second: f32| {
        div().flex().gap(px(5.0)).child(div().flex_none().size(px(12.0)).rounded_full().bg(ink)).child(
            div().flex().flex_col().gap(px(4.0)).pt(px(1.0)).child(line(first, s.text)).child(line(second, s.quiet)),
        )
    };
    div()
        .flex()
        .w_full()
        .h(px(74.0))
        .overflow_hidden()
        .bg(s.chat)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .gap(px(4.0))
                .w(px(18.0))
                .pt(px(6.0))
                .bg(s.rail)
                .children([
                    div().size(px(10.0)).rounded(corner(8.0)).bg(s.accent),
                    div().size(px(10.0)).rounded_full().bg(s.selected),
                    div().size(px(10.0)).rounded_full().bg(s.danger),
                ]),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(5.0))
                .w(px(44.0))
                .p(px(6.0))
                .bg(s.side)
                .child(line(26.0, s.text))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(11.0))
                        .px(px(4.0))
                        .rounded(corner(10.0))
                        .bg(s.selected)
                        .child(line(18.0, s.text)),
                )
                .child(line(22.0, s.quiet))
                .child(line(28.0, s.quiet)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .justify_between()
                .p(px(7.0))
                .child(person(s.accent, 24.0, 52.0))
                .child(person(s.danger, 30.0, 40.0))
                .child(div().w_full().h(px(11.0)).rounded(corner(11.0)).bg(s.side)),
        )
}

type OnMenu = Box<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

/// One of the themes: a click chooses it, its button offers the rest.
pub struct Card {
    pub selected: bool,
    pub dark: bool,
    pub menu_label: SharedString,
    pub on_menu: OnMenu,
}

pub fn theme_card(theme: &Theme, card: Card, previews: &mut Previews, cx: &App) -> AnyElement {
    let Card { selected, dark, menu_label, on_menu } = card;
    let id = theme.id.clone();
    let swatches = previews.get(theme, dark);
    let frame = if selected { color(ColorRole::PRIMARY) } else { color(ColorRole::OUTLINE_VARIANT) };
    let radius = cx.ui().radius(12.0);
    div()
        .id(ElementId::Name(id.clone().into()))
        .role(Role::RadioButton)
        .aria_label(theme.name.clone())
        .aria_selected(selected)
        .tab_index(0)
        .flex()
        .flex_col()
        .w(px(166.0))
        .overflow_hidden()
        .rounded(radius)
        .border_2()
        .border_color(frame)
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
        .cursor_pointer()
        .hover(|s| s.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)))
        .child(picture(swatches, theme).rounded_t(radius - px(2.0)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .pl(px(10.0))
                .pr(px(4.0))
                .h(px(34.0))
                .children(selected.then(|| icon(Glyph::Check, px(16.0)).text_color(color(ColorRole::PRIMARY))))
                .child(div().flex_1().min_w_0().truncate().type_scale(Type::Label).child(theme.name.clone()))
                .child(
                    turbocord_ui::base::IconBtn::new("more", Glyph::More, menu_label)
                        .size(28.0)
                        .icon_size(16.0)
                        .on_click(move |e, window, cx| {
                            cx.stop_propagation();
                            on_menu(e.position(), window, cx);
                        }),
                ),
        )
        .on_click(move |_, _, cx| choose(&id, cx))
        .into_any_element()
}

fn choose(id: &str, cx: &mut App) {
    use crate::shared::AppExt;
    cx.core().update_settings(|s| s.theme = id.to_owned());
}

/// A font, which writes its own name.
pub fn font_card(family: SharedString, label: SharedString, selected: bool, cx: &App) -> Stateful<Div> {
    let frame = if selected { ColorRole::PRIMARY } else { ColorRole::OUTLINE_VARIANT };
    div()
        .id(ElementId::Name(format!("font-{label}").into()))
        .role(Role::RadioButton)
        .aria_label(label.clone())
        .aria_selected(selected)
        .tab_index(0)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .w(px(127.0))
        .px(px(12.0))
        .py(px(10.0))
        .rounded(cx.ui().radius(12.0))
        .border_2()
        .border_color(color(frame))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
        .cursor_pointer()
        .hover(|s| s.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)))
        .font_family(family)
        .child(div().text_size(text_px(26.0)).line_height(relative(1.2)).font_weight(FontWeight::MEDIUM).child("Aa"))
        .child(div().truncate().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(label))
}

/// A message as it would be written with a font.
pub fn font_sample(family: SharedString, cx: &App) -> impl IntoElement + use<> {
    let head = div()
        .flex()
        .items_baseline()
        .gap(px(8.0))
        .child(
            div()
                .type_scale(Type::Label)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(ColorRole::PRIMARY))
                .child(cx.t(th::FONT_SAMPLE_NAME)),
        )
        .child(
            div()
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(cx.t(th::FONT_SAMPLE_TIME)),
        );
    div()
        .debug_selector(|| "font-sample".into())
        .flex()
        .gap(px(12.0))
        .p(px(14.0))
        .rounded(cx.ui().radius(12.0))
        .bg(color(ColorRole::SURFACE))
        .font_family(family)
        .child(Avatar::new("sample", cx.t(th::FONT_SAMPLE_NAME), 40.0))
        .child(div().flex_1().min_w_0().child(head).child(div().type_scale(Type::Body).child(cx.t(th::FONT_SAMPLE))))
}

/// `None` lets the width of the window decide.
pub fn density_card(
    density: Option<Density>,
    label: SharedString,
    selected: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let ink = Hsla::from(color(ColorRole::ON_SURFACE_VARIANT));
    let face = || Hsla::from(color(ColorRole::PRIMARY));
    // Rows as they are at this density, a fifth of their size.
    let row = |avatar: f32, height: f32, lines: usize, widths: [f32; 2]| {
        let text = div().flex().flex_col().gap(px(2.0)).children((0..lines).map(|i| {
            div().w(px(widths[i])).h(px(height)).rounded_full().bg(if i == 0 { ink } else { ink.opacity(0.55) })
        }));
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .children((avatar > 0.0).then(|| div().flex_none().size(px(avatar)).rounded_full().bg(face())))
            .child(text)
    };
    let widths = [[30.0, 58.0], [22.0, 70.0], [36.0, 46.0], [26.0, 62.0], [40.0, 52.0], [30.0, 66.0], [24.0, 48.0]];
    let (count, gap, avatar, height, lines) = match density {
        Some(Density::SuperCompact) => (7, 3.0, 0.0, 3.0, 1),
        Some(Density::Compact) => (5, 4.0, 6.0, 3.0, 1),
        Some(Density::Normal) => (3, 7.0, 11.0, 4.0, 2),
        Some(Density::Large) => (2, 10.0, 16.0, 5.0, 2),
        None => (4, 4.0, 0.0, 3.0, 1),
    };
    let rows = widths.iter().take(count).enumerate().map(|(i, w)| {
        // Automatic: from tight to airy.
        let (avatar, height) =
            if density.is_none() { (4.0 + 3.0 * i as f32, 2.0 + i as f32) } else { (avatar, height) };
        let w = if lines == 1 { [w[1], w[0]] } else { *w };
        row(avatar, height, lines, w)
    });
    let frame = if selected { ColorRole::PRIMARY } else { ColorRole::OUTLINE_VARIANT };
    div()
        .id(ElementId::Name(format!("density-{density:?}").into()))
        .role(Role::RadioButton)
        .aria_label(label.clone())
        .aria_selected(selected)
        .tab_index(0)
        .flex()
        .flex_col()
        .w(px(127.0))
        .overflow_hidden()
        .rounded(cx.ui().radius(12.0))
        .border_2()
        .border_color(color(frame))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
        .cursor_pointer()
        .hover(|s| s.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)))
        .child(
            div()
                .flex()
                .flex_col()
                .justify_center()
                .h(px(62.0))
                .px(px(10.0))
                .gap(px(gap))
                .bg(tint(ColorRole::SURFACE, 0.6))
                .children(rows),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .h(px(32.0))
                .children(selected.then(|| icon(Glyph::Check, px(16.0)).text_color(color(ColorRole::PRIMARY))))
                .child(div().truncate().type_scale(Type::Label).child(label)),
        )
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}

/// The themes to show, as they are now.
pub fn themes(cx: &App) -> Vec<(Theme, bool)> {
    let entries = &cx.global::<Look>().library.entries;
    entries.iter().map(|e| (e.theme.clone(), matches!(e.source, turbocord_theme::Source::File(_)))).collect()
}
