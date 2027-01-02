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

/// A language that can be recognised when it is spoken: there are many more of them.
pub fn spoken(lang: Lang, language: turbocord_speech::Language) -> &'static str {
    let code = language.code();
    SPOKEN.iter().find(|(known, ..)| *known == code).map_or(code, |(_, english, french)| match lang {
        Lang::English => english,
        Lang::French => french,
    })
}

const SPOKEN: &[(&str, &str, &str)] = &[
    ("en", "English", "anglais"),
    ("ru", "Russian", "russe"),
    ("uk", "Ukrainian", "ukrainien"),
    ("es", "Spanish", "espagnol"),
    ("it", "Italian", "italien"),
    ("pt", "Portuguese", "portugais"),
    ("fr", "French", "français"),
    ("de", "German", "allemand"),
    ("pl", "Polish", "polonais"),
    ("cs", "Czech", "tchèque"),
    ("sk", "Slovak", "slovaque"),
    ("nl", "Dutch", "néerlandais"),
    ("sv", "Swedish", "suédois"),
    ("no", "Norwegian", "norvégien"),
    ("da", "Danish", "danois"),
    ("is", "Icelandic", "islandais"),
    ("af", "Afrikaans", "afrikaans"),
    ("ro", "Romanian", "roumain"),
    ("sq", "Albanian", "albanais"),
    ("hu", "Hungarian", "hongrois"),
    ("fi", "Finnish", "finnois"),
    ("et", "Estonian", "estonien"),
    ("el", "Greek", "grec"),
    ("bg", "Bulgarian", "bulgare"),
    ("sr", "Serbian", "serbe"),
    ("hr", "Croatian", "croate"),
    ("bs", "Bosnian", "bosnien"),
    ("sl", "Slovenian", "slovène"),
    ("mk", "Macedonian", "macédonien"),
    ("be", "Belarusian", "biélorusse"),
    ("lt", "Lithuanian", "lituanien"),
    ("lv", "Latvian", "letton"),
    ("hi", "Hindi", "hindi"),
    ("mr", "Marathi", "marathi"),
    ("ur", "Urdu", "ourdou"),
    ("bn", "Bengali", "bengali"),
    ("gu", "Gujarati", "gujarati"),
    ("pa", "Punjabi", "pendjabi"),
    ("si", "Sinhala", "cingalais"),
    ("or", "Odia", "odia"),
    ("as", "Assamese", "assamais"),
    ("ta", "Tamil", "tamoul"),
    ("te", "Telugu", "télougou"),
    ("kn", "Kannada", "kannada"),
    ("ml", "Malayalam", "malayalam"),
    ("zh", "Chinese", "chinois"),
    ("ja", "Japanese", "japonais"),
    ("yue", "Cantonese", "cantonais"),
    ("ko", "Korean", "coréen"),
    ("ar", "Arabic", "arabe"),
    ("fa", "Persian", "persan"),
    ("am", "Amharic", "amharique"),
    ("ku", "Kurdish", "kurde"),
    ("he", "Hebrew", "hébreu"),
    ("id", "Indonesian", "indonésien"),
    ("ms", "Malay", "malais"),
    ("vi", "Vietnamese", "vietnamien"),
    ("th", "Thai", "thaï"),
    ("lo", "Lao", "lao"),
    ("my", "Burmese", "birman"),
    ("km", "Khmer", "khmer"),
    ("tr", "Turkish", "turc"),
    ("az", "Azerbaijani", "azéri"),
    ("uz", "Uzbek", "ouzbek"),
    ("kk", "Kazakh", "kazakh"),
    ("ky", "Kyrgyz", "kirghiz"),
    ("tg", "Tajik", "tadjik"),
    ("tk", "Turkmen", "turkmène"),
    ("mn", "Mongolian", "mongol"),
    ("tt", "Tatar", "tatar"),
    ("ba", "Bashkir", "bachkir"),
    ("ka", "Georgian", "géorgien"),
    ("hy", "Armenian", "arménien"),
];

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
