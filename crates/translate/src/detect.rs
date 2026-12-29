//! Which language a text is in.
//!
//! Two detectors look at it. `whichlang` is seldom wrong on a few words, but only knows 16
//! languages and always answers. `whatlang` knows all of ours and how sure it is, but
//! misses a third of the short texts. The rules below were chosen by measuring them on
//! 2,000 sentences of Tatoeba in each language: see the test at the end.

use crate::{Language, markup};
use std::sync::LazyLock;
use whatlang::{Detector, Lang};

/// What `whatlang` calls ours.
const NAMES: &[(&str, Lang)] = &[
    ("ar", Lang::Ara),
    ("cs", Lang::Ces),
    ("da", Lang::Dan),
    ("de", Lang::Deu),
    ("el", Lang::Ell),
    ("en", Lang::Eng),
    ("es", Lang::Spa),
    ("fi", Lang::Fin),
    ("fr", Lang::Fra),
    ("hu", Lang::Hun),
    ("it", Lang::Ita),
    ("ja", Lang::Jpn),
    ("ko", Lang::Kor),
    ("nl", Lang::Nld),
    ("pl", Lang::Pol),
    ("pt", Lang::Por),
    ("ro", Lang::Ron),
    ("ru", Lang::Rus),
    ("sv", Lang::Swe),
    ("tr", Lang::Tur),
    ("uk", Lang::Ukr),
    ("zh", Lang::Cmn),
];

/// Languages without a pack that would pass for a neighbour. The more there are, the more
/// often the others are missed.
const NEIGHBOURS: [Lang; 8] = [Lang::Bul, Lang::Cat, Lang::Epo, Lang::Hrv, Lang::Ind, Lang::Lat, Lang::Slk, Lang::Vie];

static DETECTOR: LazyLock<Detector> =
    LazyLock::new(|| Detector::with_allowlist(NAMES.iter().map(|(_, l)| *l).chain(NEIGHBOURS).collect()));

/// Enough to choose between two answers.
const LETTERS: usize = 12;

impl Language {
    /// The language of a message, `None` when it cannot be told.
    pub fn of(message: &str) -> Option<Self> {
        detect(&markup::words(message))
    }
}

fn detect(words: &str) -> Option<Language> {
    let info = DETECTOR.detect(words)?;
    let name = |lang: Lang| NAMES.iter().find(|(_, l)| *l == lang).and_then(|(code, _)| Language::from_code(code));
    let sure = info.confidence() >= 0.9;
    let first = name(info.lang());
    // A script of its own says it all: the other one would only guess.
    if sure && first.is_some() {
        return first;
    }
    let second = whichlang::detect_language(words);
    let known = |lang: Lang| whichlang::LANGUAGES.iter().any(|l| l.three_letter_code() == lang.code());
    let second_name = Lang::from_code(second.three_letter_code()).and_then(name);
    if first.is_some() && first == second_name {
        return first;
    }
    if known(info.lang()) {
        // They disagree about languages that both know: the second is the better one.
        let letters = words.chars().filter(|c| c.is_alphabetic()).count();
        return second_name.filter(|_| letters >= LETTERS);
    }
    // One that only the first knows, ours or not.
    first.filter(|_| info.confidence() >= 0.3)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> Option<&'static str> {
        Language::of(text).map(Language::code)
    }

    #[test]
    fn ordinary_messages() {
        for (language, text) in [
            ("en", "Hey, what are you up to tonight?"),
            ("fr", "Salut, tu fais quoi ce soir ?"),
            ("de", "Ich glaube, der Fehler liegt an der neuen Version."),
            ("es", "No entiendo por qué la aplicación se cierra sola."),
            ("it", "Non capisco perché non funziona più niente."),
            ("pt", "Obrigado pela ajuda, agora está funcionando bem."),
            ("ru", "Кто-нибудь хочет поиграть сегодня вечером?"),
            ("ja", "今日は一緒に遊びませんか？"),
            ("pl", "Nie wiem, dlaczego to nie działa."),
        ] {
            assert_eq!(of(text), Some(language), "{text}");
        }
    }

    #[test]
    fn what_is_in_no_language_is_not_guessed() {
        for text in ["", "😀 👍", "<@123> 42", "lol", "gg", "xd", "ok", "`let x = 1;` https://example.org/bonjour"]
        {
            assert_eq!(of(text), None, "{text}");
        }
    }

    /// `SENTENCES=folder cargo test -p turbocord-translate -- --ignored --nocapture`, with a
    /// file of sentences per language, named by its code.
    #[test]
    #[ignore = "needs sentences to read"]
    fn measure() {
        let folder = std::env::var("SENTENCES").unwrap();
        for file in std::fs::read_dir(folder).unwrap().flatten() {
            let name = file.path().file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(file.path()).unwrap();
            for (label, long) in [("under 25 characters", false), ("longer", true)] {
                let lines: Vec<_> = text.lines().filter(|l| (l.chars().count() >= 25) == long).collect();
                let said: Vec<_> = lines.iter().filter_map(|l| of(l)).collect();
                let right = said.iter().filter(|l| **l == name).count();
                let share = |n: usize| 100.0 * n as f64 / lines.len().max(1) as f64;
                println!("{name} {label}: {:.1} % right, {:.1} % wrong", share(right), share(said.len() - right));
            }
        }
    }
}
