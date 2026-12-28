//! Approximate matching of names, without allocating for each of them.

/// Letters without accents nor case, so that `ecole` finds `École`.
fn fold(c: char) -> char {
    match c {
        'A'..='Z' => c.to_ascii_lowercase(),
        _ if c.is_ascii() => c,
        'à'..='å' | 'À'..='Å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'Ç' | 'ć' | 'č' => 'c',
        'è'..='ë' | 'È'..='Ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'Ì'..='Ï' | 'ī' | 'į' => 'i',
        'ñ' | 'Ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'Ò'..='Ö' | 'ø' | 'Ø' | 'ō' | 'ő' => 'o',
        'ù'..='ü' | 'Ù'..='Ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' | 'Ý' | 'Ÿ' => 'y',
        'š' | 'ś' | 'Š' | 'Ś' => 's',
        'ž' | 'ź' | 'ż' | 'Ž' | 'Ź' | 'Ż' => 'z',
        _ => c.to_lowercase().next().unwrap_or(c),
    }
}

fn is_separator(c: char) -> bool {
    !c.is_alphanumeric()
}

pub(crate) struct Matcher {
    query: Vec<char>,
    words: Vec<Vec<char>>,
    /// The name under examination, reused from one to the next.
    text: Vec<char>,
    raw: Vec<char>,
}

impl Matcher {
    pub fn new(query: &str) -> Self {
        let chars = |s: &str| s.chars().map(fold).collect::<Vec<_>>();
        Self {
            query: query.chars().map(fold).filter(|c| !c.is_whitespace()).collect(),
            words: query.split_whitespace().map(chars).collect(),
            text: Vec::new(),
            raw: Vec::new(),
        }
    }

    /// Higher is better. `None` unless every letter is found, in order.
    pub fn score(&mut self, text: &str) -> Option<i32> {
        self.load(text);
        score(&self.query, &self.text, &self.raw)
    }

    /// The best split of a query of several words between a name and its context.
    pub fn score_pair(&mut self, name: &str, context: &str) -> Option<i32> {
        if self.words.len() < 2 {
            return None;
        }
        let mut total = 0;
        let mut in_name = false;
        for i in 0..self.words.len() {
            self.load(name);
            let own = score(&self.words[i], &self.text, &self.raw);
            in_name |= own.is_some();
            total += match own {
                Some(score) => score,
                None => {
                    self.load(context);
                    score(&self.words[i], &self.text, &self.raw)? - 4
                }
            };
        }
        in_name.then_some(total)
    }

    fn load(&mut self, text: &str) {
        self.raw.clear();
        self.raw.extend(text.chars().take(128));
        self.text.clear();
        self.text.extend(self.raw.iter().copied().map(fold));
    }
}

fn score(query: &[char], text: &[char], raw: &[char]) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    if text == query {
        return Some(query.len() as i32 * 8 + 40);
    }
    // Whole occurrences beat scattered letters, at the start of a word above all.
    let starts =
        |i: usize| i == 0 || is_separator(text[i - 1]) || (raw[i].is_uppercase() && !raw[i - 1].is_uppercase());
    let long = (text.len() as i32 - query.len() as i32).min(20) / 2;
    let whole = (0..=text.len().checked_sub(query.len())?).filter(|i| text[*i..].starts_with(query));
    let best = whole.map(|i| query.len() as i32 * 8 + if i == 0 { 24 } else { 12 * i32::from(starts(i)) }).max();
    if let Some(best) = best {
        return Some(best - long);
    }
    let (mut total, mut previous, mut from) = (0, None, 0);
    for wanted in query {
        let here = |i: &usize| text[*i] == *wanted;
        let next = (from..text.len()).find(here)?;
        // Prefer the start of a word, unless letters already follow each other.
        let next = match previous {
            Some(p) if next == p + 1 => next,
            _ => (next..text.len()).filter(here).find(|i| starts(*i)).unwrap_or(next),
        };
        total += match previous {
            Some(p) if next == p + 1 => 6,
            _ if starts(next) => 5,
            _ => 1,
        };
        previous = Some(next);
        from = next + 1;
    }
    let scattered = total < query.len() as i32 * 2;
    (!scattered || query.len() < 3).then_some(total - long)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best<'a>(query: &str, names: &[&'a str]) -> Option<&'a str> {
        let mut m = Matcher::new(query);
        let scored = names.iter().filter_map(|n| Some((m.score(n)?, *n)));
        scored.max_by_key(|(score, _)| *score).map(|(_, n)| n)
    }

    #[test]
    fn the_expected_name_comes_first() {
        assert_eq!(best("gen", &["gegen", "general", "annonces"]), Some("general"));
        assert_eq!(best("general", &["general-chat", "general", "my-general"]), Some("general"));
        assert_eq!(best("ecole", &["École 42", "coeleo"]), Some("École 42"));
        assert_eq!(best("gc", &["magic", "general-chat"]), Some("general-chat"));
        assert_eq!(best("tc", &["attic", "TurboCord"]), Some("TurboCord"));
        assert_eq!(best("xyz", &["general"]), None);
        assert_eq!(best("chat gen", &["general"]), None);
    }

    #[test]
    fn words_split_between_channel_and_guild() {
        let mut m = Matcher::new("gen rust");
        assert!(m.score_pair("general", "Rust FR").is_some());
        assert!(m.score_pair("random", "Rust gen").is_none(), "one word must be in the name");
        assert!(Matcher::new("gen").score_pair("general", "x").is_none());
    }
}
