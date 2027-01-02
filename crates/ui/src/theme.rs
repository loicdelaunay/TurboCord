//! Colours, sizes and strings shared by every component, as one GPUI global.

use crate::strings::{Label, Strings};
use gpui_kit::base::input::CursorBlink;
use gpui_kit::component::Theme as KitTheme;
use gpui_kit::{App, Global, Hsla, Pixels, Rems, SharedString, Styled, Window, WindowId, px, rgb};
use gpui_kit_material::color::dynamic::SeedScheme;
pub use gpui_kit_material::color::dynamic::Variant;
use gpui_kit_material::color::{Color, Scheme};
pub use gpui_kit_material::prelude::{ColorRole, color};
use gpui_kit_material::theme as material;
use std::time::Duration;

/// Body text size at which the Material type scale has its nominal sizes.
const BASE_FONT_SIZE: f32 = 14.0;

/// What a theme decides. Its text and dimensions also depend on [`Metrics`].
#[derive(Clone, Debug, PartialEq)]
pub struct UiTheme {
    /// `0xRRGGBB`, like every colour here.
    pub seed: u32,
    pub variant: Variant,
    /// -1 to 1.
    pub contrast: f32,
    pub dark: bool,
    pub overrides: Vec<(ColorRole, u32)>,
    /// Multiplies every corner radius.
    pub shape_scale: f32,
    pub font_family: Option<SharedString>,
    pub mono_family: Option<SharedString>,
    /// Body text, before the density's text scale.
    pub font_size: f32,
    /// Tint of messages that mention the user, of deleted ones, and of the
    /// user's own. Without a colour, the first two follow the palette.
    pub mention: Option<u32>,
    pub deleted: Option<u32>,
    pub own_message: Option<u32>,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            seed: 0x5865F2,
            variant: Variant::TonalSpot,
            contrast: 0.0,
            dark: true,
            overrides: Vec::new(),
            shape_scale: 1.0,
            font_family: None,
            mono_family: None,
            font_size: BASE_FONT_SIZE,
            mention: None,
            deleted: None,
            own_message: None,
        }
    }
}

impl UiTheme {
    pub fn scheme(&self) -> Scheme {
        let seeded = SeedScheme::new(self.seed)
            .variant(self.variant)
            .dark(self.dark)
            .contrast(f64::from(self.contrast.clamp(-1.0, 1.0)))
            .scheme();
        self.overrides.iter().fold(seeded, |scheme, (role, rgb)| scheme.with_role(*role, Color::hex(*rgb)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageLayout {
    /// Time, author and text on one line, without an avatar.
    Inline,
    /// Avatar on the left, author above the text.
    Cozy,
}

/// Dimensions of a density, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub message_layout: MessageLayout,
    /// Multiplies every text size of the theme.
    pub text_scale: f32,
    pub rail_width: f32,
    pub rail_item: f32,
    pub sidebar_width: f32,
    pub members_width: f32,
    pub header_height: f32,
    /// The least height of the tabs: they may hold the buttons of the window.
    pub tabs_min_height: f32,
    pub channel_row: f32,
    pub member_row: f32,
    /// A row of menus, settings and pickers.
    pub list_row: f32,
    pub composer_height: f32,
    pub avatar_message: f32,
    pub avatar_list: f32,
    pub icon: f32,
    pub icon_small: f32,
    /// Inside panels and cards.
    pub padding: f32,
    /// Between neighbouring controls.
    pub gap: f32,
    /// Between two messages of the same author.
    pub message_gap: f32,
    /// Between two groups of messages.
    pub group_gap: f32,
    /// The smallest side of anything clickable.
    pub touch_target: f32,
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            message_layout: MessageLayout::Cozy,
            text_scale: 1.0,
            rail_width: 72.0,
            rail_item: 48.0,
            sidebar_width: 248.0,
            members_width: 240.0,
            header_height: 48.0,
            tabs_min_height: 26.0,
            channel_row: 34.0,
            member_row: 42.0,
            list_row: 40.0,
            composer_height: 48.0,
            avatar_message: 40.0,
            avatar_list: 32.0,
            icon: 20.0,
            icon_small: 18.0,
            padding: 14.0,
            gap: 8.0,
            message_gap: 2.0,
            group_gap: 16.0,
            touch_target: 32.0,
        }
    }
}

/// State of the design system, read with [`UiExt::ui`].
pub struct Ui {
    theme: UiTheme,
    metrics: Metrics,
    strings: Strings,
    scheme: Scheme,
    /// Installed fonts, resolved once.
    default_sans: SharedString,
    default_mono: SharedString,
    emoji: SharedString,
    emoji_images: bool,
    /// The window whose frames drive the current colour transition.
    animating: Option<WindowId>,
}

impl Global for Ui {}

impl Ui {
    pub fn theme(&self) -> &UiTheme {
        &self.theme
    }

    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    pub fn strings(&self) -> &Strings {
        &self.strings
    }

    /// A Material corner radius, scaled by the theme.
    pub fn radius(&self, material: f32) -> Pixels {
        px(material * self.theme.shape_scale)
    }

    /// The radius of what is round, such as an avatar, for its side. A theme with
    /// sharper corners leaves it round, unless it asks for squares.
    pub fn round(&self, side: f32) -> Pixels {
        px(side / 2.0 * (self.theme.shape_scale * 2.0).min(1.0))
    }

    /// What is used when neither the theme nor the user asks for another one.
    pub fn default_family(&self) -> SharedString {
        self.default_sans.clone()
    }

    /// Roboto, which the Material components ask for, if installed; the theme may
    /// name another.
    pub fn font_family(&self) -> SharedString {
        self.theme.font_family.clone().unwrap_or_else(|| self.default_sans.clone())
    }

    pub fn mono_family(&self) -> SharedString {
        self.theme.mono_family.clone().unwrap_or_else(|| self.default_mono.clone())
    }

    /// Named rather than left to font fallback, which may prefer a text font
    /// that draws emoji in black and white.
    pub fn emoji_family(&self) -> SharedString {
        self.emoji.clone()
    }

    pub(crate) fn emoji_images(&self) -> bool {
        self.emoji_images
    }

    pub fn is_inline(&self) -> bool {
        self.metrics.message_layout == MessageLayout::Inline
    }

    fn text_scale(&self) -> f32 {
        self.theme.font_size / BASE_FONT_SIZE * self.metrics.text_scale
    }
}

pub trait UiExt {
    fn ui(&self) -> &Ui;

    /// A translated string.
    fn tr(&self, label: Label) -> SharedString {
        self.ui().strings.get(label)
    }
}

impl UiExt for App {
    fn ui(&self) -> &Ui {
        self.global()
    }
}

/// Starts the design system. Call once, before opening a window.
pub fn init(theme: UiTheme, metrics: Metrics, strings: Strings, cx: &mut App) {
    gpui_kit::init(cx);
    gpui_kit_material::init(cx);
    for family in theme.font_family.iter().chain(&theme.mono_family) {
        crate::fonts::load(family, cx);
    }
    let ui = Ui {
        scheme: theme.scheme(),
        default_sans: installed(&SANS_FONTS, cx).unwrap_or(".SystemUIFont").into(),
        default_mono: installed(&MONO_FONTS, cx).unwrap_or("monospace").into(),
        emoji: installed(&EMOJI_FONTS, cx).unwrap_or("emoji").into(),
        emoji_images: crate::media::emoji_as_images(),
        theme,
        metrics,
        strings,
        animating: None,
    };
    material::init_component_theme(ui.scheme, ui.text_scale(), cx);
    cx.set_global(ui);
    // A field left alone must not redraw the window twice a second forever.
    let blink = CursorBlink::default().with_idle_timeout(Duration::from_secs(10));
    KitTheme::update(cx, |theme| theme.cursor_blink = blink);
    sync_fonts(cx);
}

/// Changes the theme; colours cross-fade over a few frames.
pub fn set_theme(theme: UiTheme, window: &mut Window, cx: &mut App) {
    for family in theme.font_family.iter().chain(&theme.mono_family) {
        crate::fonts::load(family, cx);
    }
    let ui = cx.global_mut::<Ui>();
    ui.scheme = theme.scheme();
    ui.theme = theme;
    sync_fonts(cx);
    refresh(window, cx);
}

pub fn set_metrics(metrics: Metrics, window: &mut Window, cx: &mut App) {
    cx.global_mut::<Ui>().metrics = metrics;
    refresh(window, cx);
}

pub fn set_strings(strings: Strings, window: &mut Window, cx: &mut App) {
    cx.global_mut::<Ui>().strings = strings;
    refresh(window, cx);
}

fn refresh(window: &mut Window, cx: &mut App) {
    window.refresh();
    let id = window.window_handle().window_id();
    let ui = cx.global_mut::<Ui>();
    // A transition already running picks up the new target by itself.
    if ui.animating != Some(id) {
        ui.animating = Some(id);
        window.defer(cx, step);
    }
}

/// One frame of the transition; asks for another only while colours still move.
fn step(window: &mut Window, cx: &mut App) {
    let (scheme, scale) = (cx.ui().scheme, cx.ui().text_scale());
    if material::advance_component_theme(scheme, scale, window, cx) {
        window.on_next_frame(step);
    } else {
        cx.global_mut::<Ui>().animating = None;
    }
}

fn sync_fonts(cx: &mut App) {
    let mono = cx.ui().mono_family();
    if KitTheme::global(cx).mono_font_family != mono {
        KitTheme::update(cx, |theme| theme.mono_font_family = mono);
    }
}

/// Common interface fonts that have the weights the type scale needs.
const SANS_FONTS: [&str; 8] =
    ["Roboto", "Inter", "Segoe UI", "Noto Sans", "Ubuntu", "Cantarell", "Liberation Sans", "DejaVu Sans"];
const MONO_FONTS: [&str; 9] = [
    "JetBrains Mono",
    "Cascadia Mono",
    "SF Mono",
    "Menlo",
    "Consolas",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Courier New",
];
const EMOJI_FONTS: [&str; 5] =
    ["Noto Color Emoji", "Apple Color Emoji", "Segoe UI Emoji", "Twitter Color Emoji", "Twemoji Mozilla"];

fn installed(known: &[&'static str], cx: &App) -> Option<&'static str> {
    let names = cx.text_system().all_font_names();
    known.iter().find(|name| names.iter().any(|n| n == *name)).copied()
}

/// What is red and full, such as a counter or a button that deletes: its
/// container and what is written on it. On dark, Material's `error` is a light
/// salmon made for text; its container is the one that reads as red.
pub fn danger() -> (ColorRole, ColorRole) {
    if material::is_dark() {
        (ColorRole::ERROR_CONTAINER, ColorRole::ON_ERROR_CONTAINER)
    } else {
        (ColorRole::ERROR, ColorRole::ON_ERROR)
    }
}

// ---- Painting helpers -------------------------------------------------------

/// A role at some opacity, for state layers and tints.
pub fn tint(role: ColorRole, opacity: f32) -> Hsla {
    Hsla::from(color(role)).opacity(opacity)
}

/// A colour chosen by someone (role, embed), made readable on the current surface.
pub fn readable(rgb_value: u32) -> Hsla {
    let mut color = Hsla::from(rgb(rgb_value));
    let dark = material::is_dark();
    // Bounded search: lightness moves by steps until the contrast is comfortable.
    let surface = material::scheme().get(ColorRole::SURFACE);
    for _ in 0..12 {
        let c = gpui_kit::Rgba::from(color);
        let contrast = Color { r: c.r, g: c.g, b: c.b, a: 1.0 }.contrast(surface);
        if contrast >= 4.5 {
            break;
        }
        color.l = (color.l + if dark { 0.06 } else { -0.06 }).clamp(0.0, 1.0);
    }
    color
}

/// Text sizes of the Material type scale. They follow the text scale.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Type {
    /// Counters and badges.
    Tiny,
    Small,
    Body,
    /// Names, buttons, emphasised rows.
    Label,
    /// Headers of panels.
    Title,
    Headline,
}

impl Type {
    /// Size and line height, in pixels at the nominal scale.
    pub const fn size(self) -> (f32, f32) {
        match self {
            Self::Tiny => (11.0, 14.0),
            Self::Small => (12.0, 16.0),
            Self::Body | Self::Label => (14.0, 20.0),
            Self::Title => (16.0, 22.0),
            Self::Headline => (22.0, 28.0),
        }
    }
}

/// A nominal pixel size that follows the text scale.
pub const fn text_px(size: f32) -> Rems {
    gpui_kit_material::prelude::rem(size)
}

pub trait TypeExt: Styled {
    fn type_scale(self, scale: Type) -> Self {
        let (size, line) = scale.size();
        let weight = match scale {
            Type::Label | Type::Title => gpui_kit::FontWeight::MEDIUM,
            _ => gpui_kit::FontWeight::NORMAL,
        };
        self.text_size(text_px(size)).line_height(text_px(line)).font_weight(weight)
    }
}

impl<E: Styled> TypeExt for E {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_replace_roles() {
        let theme = UiTheme { overrides: vec![(ColorRole::PRIMARY, 0x123456)], ..Default::default() };
        let plain = UiTheme::default().scheme();
        let scheme = theme.scheme();
        assert_eq!(scheme.get(ColorRole::PRIMARY), Color::hex(0x123456));
        assert_eq!(scheme.get(ColorRole::SURFACE), plain.get(ColorRole::SURFACE));
        assert!(scheme.is_dark());
    }

    #[gpui_kit::test]
    fn transitions_end(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext, Context, IntoElement, Render, div};
        struct Empty;
        impl Render for Empty {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
            }
        }
        cx.update(|cx| init(UiTheme::default(), Metrics::default(), Strings::keys(), cx));
        let window = cx.add_window(|_, _| Empty);
        let light = UiTheme { dark: false, ..Default::default() };
        let _ = cx.new(|_| ());
        window.update(cx, |_, window, cx| set_theme(light.clone(), window, cx)).unwrap();
        cx.run_until_parked();
        let mut frames = 0;
        loop {
            cx.executor().advance_clock(std::time::Duration::from_millis(50));
            let ran = window.update(cx, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
            if ran == 0 {
                break;
            }
            frames += 1;
            assert!(frames < 100, "the transition never ends");
        }
        assert!(frames > 1);
        assert_eq!(material::scheme(), light.scheme());
        cx.update(|cx| assert_eq!(cx.ui().animating, None));
    }
}
