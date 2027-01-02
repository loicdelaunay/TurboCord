//! Everything the application says, in English and French, one file per area.
//!
//! ```ignore
//! texts! {
//!     FRIENDS = "Friends" | "Amis";
//!     replying(name) = "Replying to {name}" | "Réponse à {name}";
//! }
//! cx.t(friends::FRIENDS)              // a constant
//! friends::replying(cx.lang(), name)  // a sentence with values
//! ```
//! Both languages are written side by side: one cannot be forgotten.

pub mod account;
pub mod accounts;
pub mod admin;
pub mod arrival;
pub mod audit;
pub mod background;
pub mod bots;
pub mod calls;
pub mod chat;
pub mod common;
pub mod compose;
pub mod dev;
pub mod dialogs;
pub mod errors;
pub mod events;
pub mod extensions;
pub mod features;
pub mod find;
pub mod host;
pub mod invites;
pub mod labels;
pub mod languages;
pub mod lighten;
pub mod live;
pub mod manage;
pub mod media;
pub mod menus;
pub mod moderation;
pub mod notes;
pub mod pages;
pub mod people;
pub mod permissions;
pub mod popups;
pub mod preferences;
pub mod settings;
pub mod shell;
pub mod social;
pub mod sound;
pub mod speech;
pub mod system;
pub mod themes;
pub mod translate;
pub mod updates;
pub mod video;

use gpui_kit::{App, SharedString};
use turbocord_core::Language;
pub use turbocord_ui::emoji::Lang;
use turbocord_ui::{Strings, UiExt};

/// A text without values.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Text {
    pub en: &'static str,
    pub fr: &'static str,
}

impl Text {
    pub const fn get(self, lang: Lang) -> &'static str {
        match lang {
            Lang::English => self.en,
            Lang::French => self.fr,
        }
    }
}

macro_rules! texts {
    (@one $name:ident = $en:literal | $fr:literal) => {
        pub const $name: $crate::i18n::Text = $crate::i18n::Text { en: $en, fr: $fr };
    };
    (@one $name:ident($($arg:ident),+) = $en:literal | $fr:literal) => {
        pub fn $name(lang: $crate::i18n::Lang, $($arg: impl std::fmt::Display),+) -> String {
            match lang {
                $crate::i18n::Lang::English => format!($en),
                $crate::i18n::Lang::French => format!($fr),
            }
        }
    };
    ($($name:ident $(($($arg:ident),+))? = $en:literal | $fr:literal;)+) => {
        $($crate::i18n::texts!(@one $name $(($($arg),+))? = $en | $fr);)+
        #[cfg(test)]
        pub const TEXTS: &[(&str, &str, &str)] = &[$((stringify!($name), $en, $fr)),+];
    };
}
pub(crate) use texts;

/// `one` for a single thing, `many` otherwise; `{}` is the number. French
/// treats zero as a singular.
pub fn plural(lang: Lang, count: u64, one: Text, many: Text) -> String {
    let single = count == 1 || (count == 0 && lang == Lang::French);
    let text = if single { one } else { many };
    text.get(lang).replace("{}", &grouped(lang, count))
}

/// A number with its thousands apart.
pub fn grouped(lang: Lang, number: u64) -> String {
    let digits = number.to_string();
    let separator = if lang == Lang::French { '\u{202F}' } else { ',' };
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(digit);
    }
    out
}

pub trait Translate {
    fn lang(&self) -> Lang;
    fn t(&self, text: Text) -> SharedString {
        text.get(self.lang()).into()
    }
}

impl Translate for App {
    fn lang(&self) -> Lang {
        self.ui().strings().lang()
    }
}

/// The language of the system, such as `fr-FR`.
pub fn system_locale() -> String {
    sys_locale::get_locale().unwrap_or_else(|| "en-US".into())
}

pub fn choose(wanted: Language, system: &str) -> Lang {
    match wanted {
        Language::English => Lang::English,
        Language::French => Lang::French,
        Language::System if system.to_ascii_lowercase().starts_with("fr") => Lang::French,
        Language::System => Lang::English,
    }
}

/// The table of the component library.
pub fn strings(lang: Lang) -> Strings {
    Strings::new(lang, move |label| labels::text(lang, label).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    type Area = (&'static str, &'static [(&'static str, &'static str, &'static str)]);
    const AREAS: &[Area] = &[
        ("account", account::TEXTS),
        ("accounts", accounts::TEXTS),
        ("bots", bots::TEXTS),
        ("calls", calls::TEXTS),
        ("background", background::TEXTS),
        ("admin", admin::TEXTS),
        ("arrival", arrival::TEXTS),
        ("audit", audit::TEXTS),
        ("chat", chat::TEXTS),
        ("compose", compose::TEXTS),
        ("find", find::TEXTS),
        ("media", media::TEXTS),
        ("preferences", preferences::TEXTS),
        ("social", social::TEXTS),
        ("sound", sound::TEXTS),
        ("common", common::TEXTS),
        ("dev", dev::TEXTS),
        ("dialogs", dialogs::TEXTS),
        ("errors", errors::TEXTS),
        ("extensions", extensions::TEXTS),
        ("features", features::TEXTS),
        ("events", events::TEXTS),
        ("host", host::TEXTS),
        ("invites", invites::TEXTS),
        ("manage", manage::TEXTS),
        ("menus", menus::TEXTS),
        ("moderation", moderation::TEXTS),
        ("pages", pages::TEXTS),
        ("people", people::TEXTS),
        ("permissions", permissions::TEXTS),
        ("popups", popups::TEXTS),
        ("settings", settings::TEXTS),
        ("shell", shell::TEXTS),
        ("system", system::TEXTS),
        ("languages", languages::TEXTS),
        ("lighten", lighten::TEXTS),
        ("live", live::TEXTS),
        ("notes", notes::TEXTS),
        ("speech", speech::TEXTS),
        ("themes", themes::TEXTS),
        ("translate", translate::TEXTS),
        ("updates", updates::TEXTS),
        ("video", video::TEXTS),
    ];

    /// The names between braces, sorted.
    fn values(text: &str) -> Vec<&str> {
        let mut found: Vec<_> = text.split('{').skip(1).filter_map(|t| Some(t.split_once('}')?.0)).collect();
        found.sort_unstable();
        found
    }

    #[test]
    fn both_languages_say_the_same_thing() {
        for (area, texts) in AREAS {
            for (name, en, fr) in *texts {
                assert!(!en.trim().is_empty() && !fr.trim().is_empty(), "{area}::{name} is empty");
                assert_eq!(values(en), values(fr), "{area}::{name} has different values");
                assert_eq!(en.ends_with('…'), fr.ends_with('…'), "{area}::{name}");
                assert_eq!(en.ends_with('.'), fr.ends_with('.'), "{area}::{name}");
                // Typed quickly, these are the usual slips.
                assert!(!en.contains("...") && !fr.contains("..."), "{area}::{name}: use …");
                assert!(!fr.contains('\''), "{area}::{name}: use ’ in French");
            }
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(grouped(Lang::English, 1_234_567), "1,234,567");
        assert_eq!(grouped(Lang::French, 1234), "1\u{202F}234");
        assert_eq!(grouped(Lang::French, 12), "12");
        let (one, many) = (Text { en: "{} day", fr: "{} jour" }, Text { en: "{} days", fr: "{} jours" });
        assert_eq!(plural(Lang::English, 0, one, many), "0 days");
        assert_eq!(plural(Lang::French, 0, one, many), "0 jour");
        assert_eq!(plural(Lang::French, 2, one, many), "2 jours");
    }

    #[test]
    fn language_of_the_system() {
        assert_eq!(choose(Language::System, "fr_CA.UTF-8"), Lang::French);
        assert_eq!(choose(Language::System, "de-DE"), Lang::English);
        assert_eq!(choose(Language::English, "fr"), Lang::English);
    }
}
