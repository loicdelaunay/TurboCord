use crate::names::named;
use crate::parse::{self, Parsed, Problem};
use crate::{Density, Rgb};
use serde::{Serialize, Serializer};
use std::collections::BTreeMap;

named! {
    /// How a palette is derived from the seed colour, as in Material 3.
    pub enum Variant {
        TonalSpot = "tonal_spot",
        Vibrant = "vibrant",
        Expressive = "expressive",
        Fidelity = "fidelity",
        Content = "content",
        Neutral = "neutral",
        Monochrome = "monochrome",
        Rainbow = "rainbow",
        FruitSalad = "fruit_salad",
    }
}

named! {
    pub enum Mode {
        /// Follows the system.
        Auto = "auto",
        Light = "light",
        Dark = "dark",
    }
}

named! {
    /// The Material 3 colour roles a theme may override, plus the three status
    /// colours the kit adds to them.
    pub enum Role {
        Primary = "primary",
        OnPrimary = "on_primary",
        PrimaryContainer = "primary_container",
        OnPrimaryContainer = "on_primary_container",
        InversePrimary = "inverse_primary",
        Secondary = "secondary",
        OnSecondary = "on_secondary",
        SecondaryContainer = "secondary_container",
        OnSecondaryContainer = "on_secondary_container",
        Tertiary = "tertiary",
        OnTertiary = "on_tertiary",
        TertiaryContainer = "tertiary_container",
        OnTertiaryContainer = "on_tertiary_container",
        Error = "error",
        OnError = "on_error",
        ErrorContainer = "error_container",
        OnErrorContainer = "on_error_container",
        Surface = "surface",
        SurfaceDim = "surface_dim",
        SurfaceBright = "surface_bright",
        SurfaceContainerLowest = "surface_container_lowest",
        SurfaceContainerLow = "surface_container_low",
        SurfaceContainer = "surface_container",
        SurfaceContainerHigh = "surface_container_high",
        SurfaceContainerHighest = "surface_container_highest",
        SurfaceVariant = "surface_variant",
        OnSurface = "on_surface",
        OnSurfaceVariant = "on_surface_variant",
        InverseSurface = "inverse_surface",
        InverseOnSurface = "inverse_on_surface",
        Outline = "outline",
        OutlineVariant = "outline_variant",
        Shadow = "shadow",
        Scrim = "scrim",
        PrimaryFixed = "primary_fixed",
        PrimaryFixedDim = "primary_fixed_dim",
        OnPrimaryFixed = "on_primary_fixed",
        OnPrimaryFixedVariant = "on_primary_fixed_variant",
        SecondaryFixed = "secondary_fixed",
        SecondaryFixedDim = "secondary_fixed_dim",
        OnSecondaryFixed = "on_secondary_fixed",
        OnSecondaryFixedVariant = "on_secondary_fixed_variant",
        TertiaryFixed = "tertiary_fixed",
        TertiaryFixedDim = "tertiary_fixed_dim",
        OnTertiaryFixed = "on_tertiary_fixed",
        OnTertiaryFixedVariant = "on_tertiary_fixed_variant",
        Success = "success",
        OnSuccess = "on_success",
        Warning = "warning",
        OnWarning = "on_warning",
        Info = "info",
        OnInfo = "on_info",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Theme {
    /// Lowercase letters, digits, `-` and `_`: it is also the file name.
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub seed: Rgb,
    pub variant: Variant,
    /// -1 (least) to 1 (most), 0 being Material's default.
    pub contrast: f32,
    pub mode: Mode,
    /// A density this theme is designed for. The user's own choice comes first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<Density>,
    pub shape: Shape,
    pub font: Font,
    #[serde(skip_serializing_if = "Chat::is_empty")]
    pub chat: Chat,
    #[serde(skip_serializing_if = "Overrides::is_empty")]
    pub overrides: Overrides,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Shape {
    /// Multiplies every corner radius: 0 is square, 1 is Material's default.
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Font {
    /// `None` is the system's interface font.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// The font of code blocks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mono: Option<String>,
    /// Body text size in pixels, before the density's text scale.
    pub size: f32,
}

/// Colours of things Material has no role for. `None` lets the UI derive one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Chat {
    /// Bar and tint of a message that mentions the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mention: Option<Tint>,
    /// Text of a deleted message that is still shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<Tint>,
    /// Tint behind the user's own messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own_message: Option<Tint>,
}

impl Chat {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// One colour for both modes, or one for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tint {
    pub light: Rgb,
    pub dark: Rgb,
}

impl Tint {
    pub const fn get(self, dark: bool) -> Rgb {
        if dark { self.dark } else { self.light }
    }
}

impl Serialize for Tint {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.light == self.dark {
            return self.light.serialize(s);
        }
        BTreeMap::from([("dark", self.dark), ("light", self.light)]).serialize(s)
    }
}

/// Exact colours for some roles, instead of the ones derived from the seed.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Overrides {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub light: BTreeMap<Role, Rgb>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub dark: BTreeMap<Role, Rgb>,
}

impl Overrides {
    pub const fn get(&self, dark: bool) -> &BTreeMap<Role, Rgb> {
        if dark { &self.dark } else { &self.light }
    }

    fn is_empty(&self) -> bool {
        self.light.is_empty() && self.dark.is_empty()
    }
}

impl Theme {
    /// A theme with every option at its default.
    pub fn new(id: impl Into<String>, name: impl Into<String>, seed: Rgb) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            author: None,
            seed,
            variant: Variant::TonalSpot,
            contrast: 0.0,
            mode: Mode::Auto,
            density: None,
            shape: Shape { scale: 1.0 },
            font: Font { family: None, mono: None, size: 14.0 },
            chat: Chat::default(),
            overrides: Overrides::default(),
        }
    }

    /// Reads a theme file. `default_id` is used when the file has no `id`, and is
    /// normally the file name without its extension.
    ///
    /// Every problem is reported at once, so an author fixes a file in one go.
    pub fn parse(text: &str, default_id: &str) -> Result<Parsed, Vec<Problem>> {
        parse::parse(text, default_id)
    }

    pub fn to_toml(&self) -> String {
        // Fails only on maps with non-string keys, which a theme cannot contain.
        toml::to_string_pretty(self).unwrap_or_default()
    }

    pub const fn is_dark(&self, system_is_dark: bool) -> bool {
        match self.mode {
            Mode::Auto => system_is_dark,
            Mode::Light => false,
            Mode::Dark => true,
        }
    }
}

/// Makes a theme id out of a name typed by the user.
pub fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'a'..='z' | '0'..='9' => c,
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            _ if slug.is_empty() || slug.ends_with('-') => continue,
            _ => '-',
        };
        slug.push(c);
        if slug.len() == parse::MAX_ID {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { "theme".into() } else { slug.into() }
}

pub(crate) fn valid_id(id: &str) -> bool {
    (1..=parse::MAX_ID).contains(&id.len()) && id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_valid_ids() {
        assert_eq!(slug("Forêt d'été !"), "foret-d-ete");
        assert_eq!(slug("  ★ "), "theme");
        for name in ["夜", "a".repeat(500).as_str(), "../../etc/passwd", "CON "] {
            assert!(valid_id(&slug(name)), "{name}");
        }
        assert!(!valid_id("../x") && !valid_id("") && !valid_id("A"));
    }

    #[test]
    fn a_written_theme_reads_back_the_same() {
        let mut theme = Theme::new("mine", "Mon \"thème\"", Rgb(1, 2, 3));
        assert_eq!(Theme::parse(&theme.to_toml(), "x").unwrap().theme, theme);

        theme.author = Some("Loïc".into());
        theme.variant = Variant::FruitSalad;
        theme.contrast = -0.25;
        theme.mode = Mode::Dark;
        theme.density = Some(Density::SuperCompact);
        theme.shape.scale = 0.5;
        theme.font = Font { family: Some("Inter".into()), mono: Some("Fira Code".into()), size: 15.5 };
        theme.chat.mention = Some(Tint { light: Rgb(9, 9, 9), dark: Rgb(8, 8, 8) });
        theme.chat.deleted = Some(Tint { light: Rgb(7, 7, 7), dark: Rgb(7, 7, 7) });
        theme.overrides.dark.extend(Role::ALL.iter().map(|role| (*role, Rgb(0, 0, 0))));
        let parsed = Theme::parse(&theme.to_toml(), "x").unwrap();
        assert_eq!(parsed.theme, theme);
        assert_eq!(parsed.warnings, []);
    }

    #[test]
    fn mode_follows_the_system_only_when_automatic() {
        let mut theme = Theme::new("a", "A", Rgb(0, 0, 0));
        assert!(theme.is_dark(true) && !theme.is_dark(false));
        theme.mode = Mode::Light;
        assert!(!theme.is_dark(true));
    }
}
