//! Comparing what people type with names, the same way on both sides.

/// Letters without accents nor case, so that `ecole` finds `École`.
pub fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    match c.to_lowercase().next().unwrap_or(c) {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' | 'į' => 'i',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'š' | 'ś' => 's',
        'ž' | 'ź' | 'ż' => 'z',
        c => c,
    }
}

/// A whole text, for `contains`. Accents written apart from their letter, as macOS does,
/// go too.
pub fn folded(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\u{300}'..='\u{36f}')).map(fold).collect()
}

#[cfg(test)]
mod tests {
    use super::folded;

    #[test]
    fn accents_and_case_do_not_count() {
        assert_eq!(folded("Marie-Hélène ÉCHECS Čapek"), "marie-helene echecs capek");
        assert_eq!(folded("E\u{301}lodie"), "elodie");
        assert_eq!(folded("ЖУК 日本 🎲"), "жук 日本 🎲");
    }
}
