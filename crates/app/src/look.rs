//! From the settings to what is on screen: theme, density, zoom, language, motion.

use crate::{
    i18n::{self, Lang},
    shared::AppExt,
};
use gpui_kit::{App, Global, SharedString, Window, WindowAppearance};
use turbocord_core::{Animations, Appearance, Settings};
use turbocord_theme::{self as theme, Library, Theme};
use turbocord_ui::{
    Media, Metrics, UiExt, UiTheme,
    media::Animate,
    theme::{ColorRole, MessageLayout, Variant, set_metrics, set_strings, set_theme},
};

/// Themes that can be chosen, and the density of the moment.
pub struct Look {
    pub library: Library,
    /// The system's language, in case the settings follow it.
    locale: String,
    density: theme::Density,
    animate: Animate,
}

impl Global for Look {}

/// What the settings ask for, given the window and the system.
struct Wanted {
    theme: UiTheme,
    metrics: Metrics,
    density: theme::Density,
    lang: Lang,
    animate: Animate,
}

impl Look {
    fn wanted(&self, settings: &Settings, system_dark: bool, width: Option<f32>) -> Wanted {
        let theme = self.library.get_or_default(&settings.theme).map(|e| &e.theme);
        let prefers_dark = match settings.appearance {
            Appearance::System => system_dark,
            Appearance::Light => false,
            Appearance::Dark => true,
        };
        let zoom = f32::from(settings.zoom.clamp(50, 200)) / 100.0;
        let density = match width {
            // Zoomed in, a window holds as much as a smaller one.
            Some(width) if settings.auto_density => theme::Density::auto(width / zoom, Some(self.density)),
            _ => density(settings.density),
        };
        Wanted {
            theme: theme.map_or_else(UiTheme::default, |t| ui_theme(t, t.is_dark(prefers_dark))),
            metrics: metrics(density.metrics(), zoom),
            density,
            lang: i18n::choose(settings.language, &self.locale),
            animate: match settings.animations {
                Animations::Always => Animate::Always,
                Animations::OnHover => Animate::OnHover,
                Animations::Never => Animate::Never,
            },
        }
    }
}

/// The density in use, which may come from the width of the window.
pub fn current_density(cx: &App) -> theme::Density {
    cx.global::<Look>().density
}

/// Zoomed metrics of the density in use, for the layout of the panels.
pub fn panel_metrics(cx: &App) -> theme::Metrics {
    let zoom = cx.core().read(|s| f32::from(s.settings.zoom.clamp(50, 200)) / 100.0);
    let m = *current_density(cx).metrics();
    theme::Metrics {
        rail_width: m.rail_width * zoom,
        sidebar_width: m.sidebar_width * zoom,
        members_width: m.members_width * zoom,
        chat_min_width: m.chat_min_width * zoom,
        ..m
    }
}

fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

/// Starts the components with what the settings say.
pub fn init(library: Library, cx: &mut App) {
    let mut look =
        Look { library, locale: i18n::system_locale(), density: theme::Density::Normal, animate: Animate::default() };
    let settings = cx.core().read(|s| s.settings.clone());
    let wanted = look.wanted(&settings, is_dark(cx.window_appearance()), None);
    (look.density, look.animate) = (wanted.density, wanted.animate);
    turbocord_ui::init(wanted.theme, wanted.metrics, i18n::strings(wanted.lang), cx);
    cx.set_global(look);
}

/// Brings the screen in line with the settings, the system and the width of the
/// window. Costs nothing when all of it is already so.
pub fn apply(window: &mut Window, cx: &mut App) {
    let settings = cx.core().read(|s| s.settings.clone());
    let look = cx.global::<Look>();
    let width = f32::from(window.bounds().size.width);
    let Wanted { theme, metrics, density, lang, animate } =
        look.wanted(&settings, is_dark(window.appearance()), Some(width));
    let moves = look.animate != animate;
    let look = cx.global_mut::<Look>();
    (look.density, look.animate) = (density, animate);
    if moves {
        Media::set_animate(animate, cx);
    }
    if *cx.ui().theme() != theme {
        set_theme(theme, window, cx);
    }
    if *cx.ui().metrics() != metrics {
        set_metrics(metrics, window, cx);
    }
    if cx.ui().strings().lang() != lang {
        set_strings(i18n::strings(lang), window, cx);
    }
}

pub fn density(density: turbocord_core::Density) -> theme::Density {
    match density {
        turbocord_core::Density::SuperCompact => theme::Density::SuperCompact,
        turbocord_core::Density::Compact => theme::Density::Compact,
        turbocord_core::Density::Normal => theme::Density::Normal,
        turbocord_core::Density::Large => theme::Density::Large,
    }
}

fn metrics(m: &theme::Metrics, zoom: f32) -> Metrics {
    Metrics {
        message_layout: match m.message_layout {
            theme::MessageLayout::Inline => MessageLayout::Inline,
            theme::MessageLayout::Cozy => MessageLayout::Cozy,
        },
        text_scale: m.text_scale * zoom,
        rail_width: m.rail_width * zoom,
        rail_item: m.rail_item * zoom,
        sidebar_width: m.sidebar_width * zoom,
        members_width: m.members_width * zoom,
        header_height: m.header_height * zoom,
        channel_row: m.channel_row * zoom,
        member_row: m.member_row * zoom,
        list_row: m.list_row * zoom,
        composer_height: m.composer_height * zoom,
        avatar_message: m.avatar_message * zoom,
        avatar_list: m.avatar_list * zoom,
        icon: m.icon * zoom,
        icon_small: m.icon_small * zoom,
        padding: m.padding * zoom,
        gap: m.gap * zoom,
        message_gap: m.message_gap * zoom,
        group_gap: m.group_gap * zoom,
        touch_target: m.touch_target * zoom,
    }
}

fn variant(variant: theme::Variant) -> Variant {
    match variant {
        theme::Variant::TonalSpot => Variant::TonalSpot,
        theme::Variant::Vibrant => Variant::Vibrant,
        theme::Variant::Expressive => Variant::Expressive,
        theme::Variant::Fidelity => Variant::Fidelity,
        theme::Variant::Content => Variant::Content,
        theme::Variant::Neutral => Variant::Neutral,
        theme::Variant::Monochrome => Variant::Monochrome,
        theme::Variant::Rainbow => Variant::Rainbow,
        theme::Variant::FruitSalad => Variant::FruitSalad,
    }
}

/// Both sides use the names of Material: `on_primary` is `ON_PRIMARY`.
fn role(role: theme::Role) -> Option<ColorRole> {
    let name = role.name().to_uppercase();
    ColorRole::ALL.iter().copied().find(|r| format!("{r:?}") == name)
}

pub fn ui_theme(theme: &Theme, dark: bool) -> UiTheme {
    let tint = |tint: Option<theme::Tint>| tint.map(|t| t.get(dark).to_u32());
    UiTheme {
        seed: theme.seed.to_u32(),
        variant: variant(theme.variant),
        contrast: theme.contrast,
        dark,
        overrides: theme.overrides.get(dark).iter().filter_map(|(r, c)| Some((role(*r)?, c.to_u32()))).collect(),
        shape_scale: theme.shape.scale,
        font_family: theme.font.family.clone().map(SharedString::from),
        mono_family: theme.font.mono.clone().map(SharedString::from),
        font_size: theme.font.size,
        mention: tint(theme.chat.mention),
        deleted: tint(theme.chat.deleted),
        own_message: tint(theme.chat.own_message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Look {
        Look {
            library: Library::built_in(),
            locale: "fr-FR".into(),
            density: theme::Density::Normal,
            animate: Animate::Always,
        }
    }

    #[test]
    fn every_role_of_a_theme_is_known_to_the_components() {
        for name in theme::Role::ALL {
            assert!(role(*name).is_some(), "{name:?}");
        }
    }

    #[test]
    fn the_default_is_blurple_and_dark() {
        let wanted = look().wanted(&Settings::default(), false, Some(1280.0));
        assert!(wanted.theme.dark);
        assert_eq!(wanted.theme.seed, look().library.get("blurple").unwrap().theme.seed.to_u32());
        assert_eq!(wanted.metrics, metrics(theme::Density::Normal.metrics(), 1.0));
        assert_eq!(wanted.lang, Lang::French);
    }

    #[test]
    fn light_and_dark_follow_the_system_when_asked() {
        let settings = Settings { appearance: Appearance::System, ..Settings::default() };
        assert!(!look().wanted(&settings, false, None).theme.dark);
        assert!(look().wanted(&settings, true, None).theme.dark);
        let settings = Settings { appearance: Appearance::Light, theme: "gone".into(), ..Settings::default() };
        assert!(!look().wanted(&settings, true, None).theme.dark, "an unknown theme gives way to the default");
    }

    #[test]
    fn density_follows_the_width_and_the_zoom() {
        let settings = Settings { auto_density: true, density: turbocord_core::Density::Large, ..Settings::default() };
        let wide = look().wanted(&settings, true, Some(1900.0)).density;
        let narrow = look().wanted(&settings, true, Some(420.0)).density;
        assert_ne!(wide, narrow);
        let fixed = Settings { auto_density: false, zoom: 150, ..settings };
        let wanted = look().wanted(&fixed, true, Some(420.0));
        assert_eq!(wanted.density, theme::Density::Large);
        assert_eq!(wanted.metrics.rail_width, theme::Density::Large.metrics().rail_width * 1.5);
    }
}
