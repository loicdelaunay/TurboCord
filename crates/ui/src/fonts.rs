//! Fonts that come with the application, to choose from on any computer. None of them is given to
//! the system before it is needed: each costs memory. See `assets/fonts/LICENSE.txt`.

use gpui_kit::{App, Global};
use std::{borrow::Cow, collections::HashSet};

pub struct Font {
    pub name: &'static str,
    /// Regular, medium and bold.
    files: [&'static [u8]; 3],
}

macro_rules! fonts {
    ($($name:literal $file:literal,)+) => {
        &[$(Font {
            name: $name,
            files: [
                include_bytes!(concat!("../assets/fonts/", $file, "-400.ttf")),
                include_bytes!(concat!("../assets/fonts/", $file, "-500.ttf")),
                include_bytes!(concat!("../assets/fonts/", $file, "-700.ttf")),
            ],
        }),+]
    };
}

pub const ALL: &[Font] = fonts! {
    "Inter" "inter",
    "Geist" "geist",
    "Manrope" "manrope",
    "Plus Jakarta Sans" "plus-jakarta-sans",
    "DM Sans" "dm-sans",
    "Figtree" "figtree",
    "Outfit" "outfit",
    "Poppins" "poppins",
    "Nunito" "nunito",
    "Space Grotesk" "space-grotesk",
    "Atkinson Hyperlegible Next" "atkinson-hyperlegible-next",
};

#[derive(Default)]
struct Loaded(HashSet<&'static str>);

impl Global for Loaded {}

/// Whether we have it, whatever is installed.
pub fn is_ours(name: &str) -> bool {
    find(name).is_some()
}

fn find(name: &str) -> Option<&'static Font> {
    ALL.iter().find(|font| font.name.eq_ignore_ascii_case(name))
}

/// To call before drawing with a font: one of ours is then known to the system.
pub fn load(name: &str, cx: &mut App) {
    let Some(font) = find(name) else { return };
    if !cx.default_global::<Loaded>().0.insert(font.name) {
        return;
    }
    let files = font.files.iter().map(|file| Cow::Borrowed(*file)).collect();
    // The system keeps its own font when it cannot read one of ours, which the tests would say.
    let _added = cx.text_system().add_fonts(files);
    debug_assert!(_added.is_ok(), "{}: {_added:?}", font.name);
}

/// To show them all.
pub fn load_all(cx: &mut App) {
    for font in ALL {
        load(font.name, cx);
    }
}
