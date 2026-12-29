//! Names of the languages that can be translated.

use super::{Lang, texts};
use turbocord_translate::Language;

/// Within a sentence, where French writes them in lower case.
pub fn name(lang: Lang, language: Language) -> &'static str {
    let code = language.code();
    NAMES.iter().find(|(known, _)| *known == code).map_or(code, |(_, name)| name.get(lang))
}

/// On its own, as in a list.
pub fn title(lang: Lang, language: Language) -> String {
    let name = name(lang, language);
    let first = name.chars().next().map_or(0, char::len_utf8);
    name[..first].to_uppercase() + &name[first..]
}

/// All of them, by name.
pub fn all(lang: Lang) -> impl Iterator<Item = Language> {
    let mut all: Vec<_> = Language::all().collect();
    // Without accents where it matters: at the beginning of a name.
    all.sort_by_key(|l| name(lang, *l));
    all.into_iter()
}

const NAMES: &[(&str, super::Text)] = &[
    ("ar", ARABIC),
    ("cs", CZECH),
    ("da", DANISH),
    ("de", GERMAN),
    ("el", GREEK),
    ("en", ENGLISH),
    ("es", SPANISH),
    ("fi", FINNISH),
    ("fr", FRENCH),
    ("hu", HUNGARIAN),
    ("it", ITALIAN),
    ("ja", JAPANESE),
    ("ko", KOREAN),
    ("nl", DUTCH),
    ("pl", POLISH),
    ("pt", PORTUGUESE),
    ("ro", ROMANIAN),
    ("ru", RUSSIAN),
    ("sv", SWEDISH),
    ("tr", TURKISH),
    ("uk", UKRAINIAN),
    ("zh", CHINESE),
];

texts! {
    ARABIC = "Arabic" | "arabe";
    CZECH = "Czech" | "tchèque";
    DANISH = "Danish" | "danois";
    GERMAN = "German" | "allemand";
    GREEK = "Greek" | "grec";
    ENGLISH = "English" | "anglais";
    SPANISH = "Spanish" | "espagnol";
    FINNISH = "Finnish" | "finnois";
    FRENCH = "French" | "français";
    HUNGARIAN = "Hungarian" | "hongrois";
    ITALIAN = "Italian" | "italien";
    JAPANESE = "Japanese" | "japonais";
    KOREAN = "Korean" | "coréen";
    DUTCH = "Dutch" | "néerlandais";
    POLISH = "Polish" | "polonais";
    PORTUGUESE = "Portuguese" | "portugais";
    ROMANIAN = "Romanian" | "roumain";
    RUSSIAN = "Russian" | "russe";
    SWEDISH = "Swedish" | "suédois";
    TURKISH = "Turkish" | "turc";
    UKRAINIAN = "Ukrainian" | "ukrainien";
    CHINESE = "Chinese" | "chinois";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_its_name() {
        for language in Language::all() {
            assert_ne!(name(Lang::French, language), language.code());
        }
        assert_eq!(title(Lang::French, Language::from_code("cs").unwrap()), "Tchèque");
    }
}
