//! From the settings to what is on screen: theme, density, zoom, language, motion.

use crate::{
    i18n::{self, Lang},
    shared::AppExt,
};
use gpui_kit::{App, Global, SharedString, Window, WindowAppearance};
use serde::{Deserialize, Serialize};
use turbocord_core::{Animations, Appearance, Settings};
use turbocord_theme::{self as theme, Library, Source, Theme};
use turbocord_ui::{
    Media, Metrics, UiExt, UiTheme,
    media::Animate,
    theme::{ColorRole, MessageLayout, Variant, set_metrics, set_strings, set_theme},
};

/// What the user made of the panels, without the zoom. `None` is the width of the density.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Sizes {
    pub sidebar: Option<f32>,
    pub members: Option<f32>,
    /// The list of members is reduced to their avatars.
    pub faces: bool,
    /// The messages of a voice channel are beside its people.
    pub voice_chat: bool,
}

impl Sizes {
    fn apply(self, m: &theme::Metrics) -> theme::Metrics {
        let members = if self.faces { m.avatar_list + m.gap * 3.0 } else { self.members.unwrap_or(m.members_width) };
        theme::Metrics { sidebar_width: self.sidebar.unwrap_or(m.sidebar_width), members_width: members, ..*m }
    }
}

/// Themes that can be chosen, and the density of the moment.
pub struct Look {
    pub library: Library,
    /// Being edited: shown instead of the chosen one.
    preview: Option<Theme>,
    /// The system's language, in case the settings follow it.
    locale: String,
    density: theme::Density,
    animate: Animate,
    sizes: Sizes,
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
        let library = &self.library;
        let chosen = library.get(&settings.theme).or_else(|| library.get_or_default(&Settings::default().theme));
        let chosen = chosen.map(|e| &e.theme);
        let theme = self.preview.as_ref().or(chosen);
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
        let mut look = theme.map_or_else(UiTheme::default, |t| ui_theme(t, t.is_dark(prefers_dark)));
        if self.preview.is_none() {
            look.contrast = settings.contrast.unwrap_or(look.contrast).clamp(-1.0, 1.0);
            look.shape_scale = settings.roundness.unwrap_or(look.shape_scale).clamp(0.0, 2.0);
            look.font_family = settings.font.clone().map(SharedString::from).or(look.font_family);
        }
        Wanted {
            theme: look,
            metrics: metrics(&self.sizes.apply(density.metrics()), zoom),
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

/// Shows a theme before it is saved, or stops doing so.
pub fn preview(theme: Option<Theme>, cx: &mut App) {
    let look = cx.global_mut::<Look>();
    if look.preview != theme {
        look.preview = theme;
        crate::shared::with_window(cx, apply);
    }
}

/// The files of the themes changed. One being edited by hand is often wrong for a
/// moment: its last good version stays.
pub fn set_library(mut library: Library, cx: &mut App) {
    let look = cx.global_mut::<Look>();
    for former in std::mem::take(&mut look.library.entries) {
        let broken = matches!(&former.source, Source::File(path) if library.broken.iter().any(|b| b.path == *path));
        if broken && library.get(&former.theme.id).is_none() {
            library.entries.push(former);
        }
    }
    look.library = library;
    crate::shared::with_window(cx, apply);
}

/// The density in use, which may come from the width of the window.
pub fn current_density(cx: &App) -> theme::Density {
    cx.global::<Look>().density
}

/// When animated images move, to start [`Media`] with.
pub fn animate(cx: &App) -> Animate {
    cx.global::<Look>().animate
}

pub fn sizes(cx: &App) -> Sizes {
    cx.global::<Look>().sizes
}

/// Shows the panels at other sizes. They are kept by [`crate::interface`].
pub fn set_sizes(sizes: Sizes, window: &mut Window, cx: &mut App) {
    if self::sizes(cx) != sizes {
        cx.global_mut::<Look>().sizes = sizes;
        apply(window, cx);
    }
}

/// Zoomed metrics of the density in use, for the layout of the panels.
pub fn panel_metrics(cx: &App) -> theme::Metrics {
    let zoom = cx.core().read(|s| f32::from(s.settings.zoom.clamp(50, 200)) / 100.0);
    let m = sizes(cx).apply(current_density(cx).metrics());
    theme::Metrics {
        rail_width: m.rail_width * zoom,
        sidebar_width: m.sidebar_width * zoom,
        members_width: m.members_width * zoom,
        chat_min_width: m.chat_min_width * zoom,
        pane_min_width: m.pane_min_width * zoom,
        pane_min_height: m.pane_min_height * zoom,
        ..m
    }
}

fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

/// Starts the components with what the settings say.
pub fn init(library: Library, cx: &mut App) {
    let mut look = Look {
        library,
        preview: None,
        locale: i18n::system_locale(),
        density: theme::Density::Normal,
        animate: Animate::default(),
        sizes: crate::interface::read(cx.core()).panels,
    };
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

pub fn metrics(m: &theme::Metrics, zoom: f32) -> Metrics {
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
        tabs_min_height: if crate::shell::chrome::is_bare() { crate::shell::chrome::HEIGHT } else { 26.0 },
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
pub fn role(role: theme::Role) -> Option<ColorRole> {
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
            preview: None,
            locale: "fr-FR".into(),
            density: theme::Density::Normal,
            animate: Animate::Always,
            sizes: Sizes::default(),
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
    fn what_the_user_chose_wins_over_the_theme_but_not_while_editing_it() {
        let settings =
            Settings { contrast: Some(5.0), roundness: Some(0.0), font: Some("Inter".into()), ..Settings::default() };
        let theme = look().wanted(&settings, true, None).theme;
        assert_eq!((theme.contrast, theme.shape_scale, theme.font_family.as_deref()), (1.0, 0.0, Some("Inter")));
        let edited = Theme::new("mine", "Mine", theme::Rgb(1, 2, 3));
        let theme = Look { preview: Some(edited), ..look() }.wanted(&settings, true, None).theme;
        assert_eq!((theme.seed, theme.contrast, theme.shape_scale, theme.font_family), (0x010203, 0.0, 1.0, None));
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
