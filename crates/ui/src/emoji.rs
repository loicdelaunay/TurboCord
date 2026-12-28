//! Unicode emoji: names and keywords in English and French, shortcodes, groups.
//!
//! The table is `assets/emoji.tsv` (see `scripts/emoji.py`). It stays in the
//! binary's read-only data; the heap only holds small indexes built on first use.

use std::sync::OnceLock;

static DATA: &str = include_str!("../assets/emoji.tsv");

const TONES: [char; 5] = ['\u{1F3FB}', '\u{1F3FC}', '\u{1F3FD}', '\u{1F3FE}', '\u{1F3FF}'];
const VARIATION: char = '\u{FE0F}';

/// Language of the names.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Lang {
    #[default]
    English,
    French,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Group {
    Smileys,
    People,
    Nature,
    Food,
    Travel,
    Activities,
    Objects,
    Symbols,
    Flags,
}

impl Group {
    pub const ALL: [Self; 9] = [
        Self::Smileys,
        Self::People,
        Self::Nature,
        Self::Food,
        Self::Travel,
        Self::Activities,
        Self::Objects,
        Self::Symbols,
        Self::Flags,
    ];

    fn from_code(code: &str) -> Self {
        match code {
            "0" => Self::Smileys,
            "1" => Self::People,
            "3" => Self::Nature,
            "4" => Self::Food,
            "5" => Self::Travel,
            "6" => Self::Activities,
            "7" => Self::Objects,
            "8" => Self::Symbols,
            _ => Self::Flags,
        }
    }
}

/// One emoji: a line of the table.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Emoji(&'static str);

impl Emoji {
    fn field(self, index: usize) -> &'static str {
        self.0.split('\t').nth(index).unwrap_or_default()
    }

    pub fn glyph(self) -> &'static str {
        self.field(0)
    }

    pub fn group(self) -> Group {
        Group::from_code(self.field(1))
    }

    pub fn has_tones(self) -> bool {
        self.field(2) == "1"
    }

    /// Without the colons. The first one is what Discord inserts.
    pub fn shortcodes(self) -> impl Iterator<Item = &'static str> {
        self.field(3).split(' ')
    }

    pub fn shortcode(self) -> &'static str {
        self.shortcodes().next().unwrap_or_default()
    }

    pub fn name(self, lang: Lang) -> &'static str {
        self.field(match lang {
            Lang::English => 4,
            Lang::French => 6,
        })
    }

    /// The emoji with a skin tone from 1 (light) to 5 (dark); any other value,
    /// or an emoji without tones, gives the plain form.
    pub fn with_tone(self, tone: u8) -> String {
        let glyph = self.glyph();
        let mut chars = glyph.chars();
        match (self.has_tones(), usize::from(tone).checked_sub(1).and_then(|i| TONES.get(i)), chars.next()) {
            (true, Some(tone), Some(first)) => {
                let rest = chars.as_str();
                let rest = rest.strip_prefix(VARIATION).unwrap_or(rest);
                format!("{first}{tone}{rest}")
            }
            _ => glyph.to_owned(),
        }
    }

    /// How well the emoji answers a folded query; lower is better.
    fn rank(self, query: &str, lang: Lang) -> Option<u8> {
        if self.shortcodes().any(|c| c == query) {
            return Some(0);
        }
        if self.shortcodes().any(|c| c.starts_with(query)) {
            return Some(1);
        }
        let (own, other) = if lang == Lang::French { ([6, 7], [4, 5]) } else { ([4, 5], [6, 7]) };
        let words = |fields: [usize; 2], base: u8| {
            (0u8..).zip(fields).find(|(_, f)| word_starts_with(self.field(*f), query)).map(|(i, _)| base + i)
        };
        words(own, 2).or_else(|| words(other, 4))
    }
}

struct Index {
    all: Vec<Emoji>,
    /// Sorted by shortcode.
    codes: Vec<(&'static str, u16)>,
    /// Sorted by the glyph without variation selectors.
    glyphs: Vec<(String, u16)>,
}

fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| {
        let all: Vec<_> = DATA.lines().map(Emoji).collect();
        let mut codes: Vec<_> =
            (0u16..).zip(&all).flat_map(|(i, e)| e.shortcodes().map(move |code| (code, i))).collect();
        // Stable: when two emoji share a code, the first in display order wins.
        codes.sort_by_key(|(code, _)| *code);
        codes.dedup_by_key(|(code, _)| *code);
        codes.shrink_to_fit();
        let mut glyphs: Vec<_> = (0u16..).zip(&all).map(|(i, e)| (plain(e.glyph()), i)).collect();
        glyphs.sort_unstable();
        Index { all, codes, glyphs }
    })
}

/// Every emoji, in display order.
pub fn all() -> &'static [Emoji] {
    &index().all
}

/// `code` without colons.
pub fn by_shortcode(code: &str) -> Option<Emoji> {
    let index = index();
    let found = index.codes.binary_search_by_key(&code, |(c, _)| c).ok()?;
    Some(index.all[usize::from(index.codes[found].1)])
}

/// Finds an emoji from its characters, whatever its skin tone or presentation.
pub fn by_glyph(glyph: &str) -> Option<Emoji> {
    let index = index();
    let find = |glyph: &str| {
        let found = index.glyphs.binary_search_by(|(g, _)| g.as_str().cmp(glyph)).ok()?;
        Some(index.all[usize::from(index.glyphs[found].1)])
    };
    let glyph = plain(glyph);
    find(&glyph).or_else(|| find(&glyph.replace(TONES, "")))
}

fn plain(glyph: &str) -> String {
    glyph.chars().filter(|c| *c != VARIATION).collect()
}

/// Best matches first, over shortcodes, names and keywords of both languages.
pub fn search(query: &str, lang: Lang, limit: usize) -> Vec<Emoji> {
    let query: String = fold(query.trim().trim_matches(':')).collect();
    if query.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<_> = all().iter().filter_map(|e| Some((e.rank(&query, lang)?, *e))).collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().take(limit).map(|(_, e)| e).collect()
}

/// Whether a word of `text` starts with the folded `query`.
fn word_starts_with(text: &str, query: &str) -> bool {
    let mut at_start = true;
    text.char_indices().any(|(i, c)| {
        let hit = at_start && {
            let mut rest = fold(&text[i..]);
            query.chars().all(|q| rest.next() == Some(q))
        };
        at_start = !c.is_alphanumeric();
        hit
    })
}

/// Lower case without the accents and ligatures of French and English names.
fn fold(text: &str) -> impl Iterator<Item = char> {
    text.chars().flat_map(|c| {
        let c = c.to_lowercase().next().unwrap_or(c);
        let folded = match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ñ' => 'n',
            'ô' | 'ö' | 'ó' | 'õ' | 'œ' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            '’' => '\'',
            c => c,
        };
        [Some(folded), (c == 'œ').then_some('e')].into_iter().flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_complete() {
        assert!(all().len() > 1800);
        for group in Group::ALL {
            assert!(all().iter().any(|e| e.group() == group), "{group:?} is empty");
        }
        for e in all() {
            assert_eq!(e.0.split('\t').count(), 8, "{}", e.0);
            assert!(!e.glyph().is_empty() && !e.shortcode().is_empty() && !e.name(Lang::French).is_empty(), "{}", e.0);
            assert_eq!(by_glyph(e.glyph()), Some(*e));
        }
    }

    #[test]
    fn finds_shortcodes_and_glyphs() {
        assert_eq!(by_shortcode("thumbsup").map(Emoji::glyph), Some("👍"));
        assert_eq!(by_shortcode("+1").map(Emoji::glyph), Some("👍"));
        assert_eq!(by_shortcode("nope"), None);
        assert_eq!(by_glyph("👍🏿").map(Emoji::shortcode), Some("thumbsup"));
        assert_eq!(by_glyph("❤").map(Emoji::glyph), Some("❤️"));
        assert_eq!(by_glyph("a"), None);
    }

    #[test]
    fn searches_both_languages_without_accents() {
        let has = |query, lang, glyph| search(query, lang, 40).iter().any(|e| e.glyph() == glyph);
        assert!(has("fusée", Lang::French, "🚀"));
        assert!(has("FUSEE", Lang::French, "🚀"));
        assert!(has("rocket", Lang::French, "🚀"));
        assert!(has("coeur", Lang::English, "❤️") && has("cœur", Lang::English, "❤️"));
        assert_eq!(search("tada", Lang::English, 1)[0].glyph(), "🎉");
        assert!(search("", Lang::English, 5).is_empty());
        assert!(search("zzzzqq", Lang::English, 5).is_empty());
    }

    #[test]
    fn applies_skin_tones() {
        let thumb = by_shortcode("thumbsup").unwrap();
        assert_eq!(thumb.with_tone(5), "👍🏿");
        assert_eq!(thumb.with_tone(0), "👍");
        assert_eq!(thumb.with_tone(9), "👍");
        assert_eq!(by_shortcode("rocket").unwrap().with_tone(3), "🚀");
    }
}
