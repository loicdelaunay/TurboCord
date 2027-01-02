//! Several colours for a role, where the guild may have them: what the editor of a role adds
//! below the first one.

use super::role::{COLORS, Editor, hex, parse_hex};
use crate::{
    flair::gradient,
    i18n::{Translate, account, people as t},
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::Key;
use turbocord_model::{Role, RoleColors};
use turbocord_ui::{
    UiExt,
    controls::{segmented, text_field},
    flair,
    icons::{Glyph, icon},
    page::SettingRow,
    theme::{ColorRole, Type, TypeExt, color, readable},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Style {
    Solid,
    Gradient,
    Holographic,
}

/// What comes after the first colour, while it is being chosen.
pub struct Shades {
    style: Style,
    second: u32,
    hex: Entity<InputState>,
    _typed: Subscription,
}

fn style(colors: Option<RoleColors>) -> Style {
    match colors {
        Some(RoleColors { tertiary_color: Some(_), .. }) => Style::Holographic,
        Some(RoleColors { secondary_color: Some(_), .. }) => Style::Gradient,
        _ => Style::Solid,
    }
}

/// Those a role would have. Discord takes three colours only when they are these three.
fn chosen(style: Style, first: u32, second: u32) -> RoleColors {
    match style {
        Style::Solid => RoleColors { primary_color: first, ..Default::default() },
        Style::Gradient => RoleColors { primary_color: first, secondary_color: Some(second), tertiary_color: None },
        Style::Holographic => RoleColors::HOLOGRAPHIC,
    }
}

/// What to ask the server: nothing, the colour that every server knows, or all of them.
fn change(known: &Role, wanted: RoleColors) -> (Option<u32>, Option<RoleColors>) {
    if !wanted.is_gradient() && known.gradient().is_none() {
        return ((wanted.primary_color != known.color).then_some(wanted.primary_color), None);
    }
    (None, (known.gradient() != Some(wanted)).then_some(wanted))
}

impl Shades {
    pub fn new(known: &Role, window: &mut Window, cx: &mut Context<Editor>) -> Self {
        let second = known.gradient().and_then(|c| c.secondary_color).unwrap_or(COLORS[2]);
        let code = cx.new(|cx| InputState::new(window, cx).default_value(hex(second)));
        let typed = cx.subscribe(&code, |this: &mut Editor, code, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(rgb) = parse_hex(&code.read(cx).value())
            {
                this.shades.second = rgb;
                cx.notify();
            }
        });
        Self { style: style(known.gradient()), second, hex: code, _typed: typed }
    }

    /// Goes back to what the server has.
    pub fn reset(&mut self, known: &Role) {
        self.style = style(known.gradient());
        self.second = known.gradient().and_then(|c| c.secondary_color).unwrap_or(self.second);
    }

    /// The same for what is typed.
    pub fn rewrite(&self, window: &mut Window, cx: &mut App) {
        self.hex.update(cx, |field, cx| field.set_value(hex(self.second), window, cx));
    }

    pub fn change(&self, known: &Role, first: u32) -> (Option<u32>, Option<RoleColors>) {
        change(known, chosen(self.style, first, self.second))
    }
}

/// Whether the guild has them, or this role already.
fn offered(guild: Key, known: &Role, cx: &App) -> bool {
    const FEATURE: &str = "ENHANCED_ROLE_COLORS";
    known.gradient().is_some()
        || cx.core().read(|s| s.guild(guild).is_some_and(|g| g.info.features.iter().any(|f| f == FEATURE)))
}

/// The row of the editor. Nothing where there is only one colour to have.
pub fn row(editor: &Editor, guild: Key, known: &Role, locked: bool, cx: &mut Context<Editor>) -> Option<AnyElement> {
    if !offered(guild, known, cx) {
        return None;
    }
    let m = *cx.ui().metrics();
    let Shades { style, second, hex: code, .. } = &editor.shades;
    let this = cx.weak_entity();
    let name = |style| match style {
        Style::Solid => "solid",
        Style::Gradient => "gradient",
        Style::Holographic => "holographic",
    };
    let styles = [(Style::Solid, t::SOLID), (Style::Gradient, t::GRADIENT), (Style::Holographic, t::HOLOGRAPHIC)];
    let options = styles.map(|(style, label)| (name(style).into(), cx.t(label)));
    let picker = segmented(
        "shades",
        cx.t(t::GRADIENT),
        options,
        name(*style),
        move |wanted: &SharedString, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                if !locked {
                    let found = styles.iter().find(|(style, _)| name(*style) == wanted.as_ref());
                    this.shades.style = found.map_or(Style::Solid, |(style, _)| *style);
                    cx.notify();
                }
            });
        },
        cx,
    );
    let swatches = (*style == Style::Gradient).then(|| {
        let side = if m.list_row < 40.0 { 24.0 } else { 32.0 };
        let swatch = |(i, rgb): (usize, u32)| {
            div()
                .id(("second", i))
                .role(gpui_kit::Role::Button)
                .aria_label(hex(rgb))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(side))
                .rounded(cx.ui().radius(8.0))
                .bg(gpui_kit::rgb(rgb))
                .text_color(gpui_kit::rgb(0xff_ffff))
                .when(!locked, |d| {
                    d.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| {
                        this.shades.second = rgb;
                        this.shades.hex.update(cx, |h, cx| h.set_value(hex(rgb), window, cx));
                        cx.notify();
                    }))
                })
                .when(*second == rgb, |d| d.child(icon(Glyph::Check, px(side * 0.6))))
        };
        let all: Vec<_> = COLORS.into_iter().enumerate().map(swatch).collect();
        let wrong = parse_hex(&code.read(cx).value()).is_none();
        div().flex().flex_col().gap(px(m.gap * 1.5)).child(div().flex().flex_wrap().gap(px(8.0)).children(all)).child(
            div()
                .w(px(220.0))
                .child(text_field("second-hex", code, cx.t(t::SECOND_COLOR), cx).disabled(locked).error(wrong)),
        )
    });
    let colors = chosen(*style, editor.rgb(), *second);
    let ink = |c: u32| if c == 0 { color(ColorRole::ON_SURFACE).into() } else { readable(c) };
    let preview = div()
        .px(px(m.padding))
        .py(px(m.gap))
        .rounded(cx.ui().radius(8.0))
        .bg(color(ColorRole::SURFACE))
        .type_scale(Type::Title)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink(colors.primary_color))
        .child(flair::name(&editor.title(cx), gradient(colors)));
    let control = div().flex().flex_col().items_start().gap(px(m.gap * 1.5)).child(picker).children(swatches).child(
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(div().type_scale(Type::Small).child(cx.t(account::PREVIEW)))
            .child(preview),
    );
    Some(SettingRow::new(cx.t(t::GRADIENT)).detail(cx.t(t::GRADIENT_D)).control(control).below().into_any_element())
}

#[cfg(test)]
mod tests {
    use super::{Role, RoleColors, Style, change, chosen, style};

    #[test]
    fn servers_with_one_colour_are_asked_for_one() {
        let solid = Role { color: 5, ..Default::default() };
        assert_eq!(change(&solid, chosen(Style::Solid, 5, 9)), (None, None));
        assert_eq!(change(&solid, chosen(Style::Solid, 6, 9)), (Some(6), None));
        let two = chosen(Style::Gradient, 5, 9);
        assert_eq!(change(&solid, two), (None, Some(two)));
        // Back from two colours to one: the second has to go.
        let wide = Role { color: 5, colors: Some(two), ..Default::default() };
        assert_eq!(change(&wide, two), (None, None));
        let one = RoleColors { primary_color: 5, ..Default::default() };
        assert_eq!(change(&wide, chosen(Style::Solid, 5, 9)), (None, Some(one)));
    }

    #[test]
    fn three_colours_are_always_the_same() {
        assert_eq!(chosen(Style::Holographic, 1, 2), RoleColors::HOLOGRAPHIC);
        assert_eq!(style(Some(RoleColors::HOLOGRAPHIC)), Style::Holographic);
        assert_eq!((style(None), style(Some(chosen(Style::Gradient, 1, 2)))), (Style::Solid, Style::Gradient));
    }
}
