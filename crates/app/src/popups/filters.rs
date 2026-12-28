//! What a search looks for besides words, written `from:someone` as on Discord.

use crate::{
    format,
    i18n::{Lang, Text, find as t},
    lookup::{self, Found, Kind},
};
use chrono::{Days, Local, NaiveDate, NaiveTime, TimeZone};
use gpui_kit::SharedString;
use turbocord_core::{Key, Snowflake, State, client::SearchQuery};
use turbocord_ui::{
    composer::{CompletionIcon, CompletionItem},
    icons::Glyph,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Name {
    From,
    Mentions,
    In,
    Has,
    Before,
    After,
    During,
    Pinned,
}

impl Name {
    /// In the order they are offered.
    pub const ALL: [Self; 8] =
        [Self::From, Self::Mentions, Self::In, Self::Has, Self::Before, Self::After, Self::During, Self::Pinned];

    /// The word before the colon, and what it does.
    pub const fn texts(self) -> (Text, Text, Glyph) {
        match self {
            Self::From => (t::KEY_FROM, t::FROM, Glyph::Person),
            Self::Mentions => (t::KEY_MENTIONS, t::MENTIONS, Glyph::At),
            Self::In => (t::KEY_IN, t::IN, Glyph::Text),
            Self::Has => (t::KEY_HAS, t::HAS, Glyph::Attach),
            Self::Before => (t::KEY_BEFORE, t::BEFORE, Glyph::Event),
            Self::After => (t::KEY_AFTER, t::AFTER, Glyph::Event),
            Self::During => (t::KEY_DURING, t::DURING, Glyph::Event),
            Self::Pinned => (t::KEY_PINNED, t::PINNED, Glyph::Pin),
        }
    }
}

/// What a message can have, as servers name it.
const HAS: [(&str, Text, Glyph); 8] = [
    ("link", t::LINK, Glyph::Link),
    ("embed", t::EMBED, Glyph::Info),
    ("file", t::FILE, Glyph::File),
    ("image", t::IMAGE, Glyph::Image),
    ("video", t::VIDEO, Glyph::Video),
    ("sound", t::SOUND, Glyph::Audio),
    ("sticker", t::STICKER, Glyph::Sticker),
    ("poll", t::POLL, Glyph::Poll),
];

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Id(Snowflake),
    What(&'static str),
    Day(NaiveDate),
    Is(bool),
}

/// A filter that was chosen.
#[derive(Clone, PartialEq, Debug)]
pub struct Filter {
    pub name: Name,
    pub value: Value,
    pub label: SharedString,
}

/// The filter being typed: its name, what follows, and where it starts.
#[derive(Clone, PartialEq, Debug)]
pub struct Typed<'a> {
    pub name: Name,
    pub text: &'a str,
    pub start: usize,
}

/// The last filter of the text. Both languages are understood, whatever the one
/// of the interface: habits follow people.
pub fn typed(text: &str) -> Option<Typed<'_>> {
    let starts = |at: usize| at == 0 || text[..at].ends_with(char::is_whitespace);
    let words = Name::ALL.into_iter().flat_map(|name| [(name, name.texts().0.en), (name, name.texts().0.fr)]);
    let found = words.filter_map(|(name, word)| {
        let key = format!("{word}:");
        // Lower case changes no length for these words, but it may elsewhere.
        let at = text.to_lowercase().rfind(&key).filter(|at| text.is_char_boundary(*at))?;
        let after = at + key.len();
        (starts(at) && text.is_char_boundary(after)).then_some((at, name, after))
    });
    let (start, name, after) = found.max_by_key(|(at, ..)| *at)?;
    Some(Typed { name, text: text[after..].trim_start(), start })
}

/// 2026-12-28, or 28/12/2026 in French and 12/28/2026 in English.
pub fn date(text: &str, lang: Lang) -> Option<NaiveDate> {
    let text = text.trim();
    let local = if lang == Lang::French { "%d/%m/%Y" } else { "%m/%d/%Y" };
    NaiveDate::parse_from_str(text, "%Y-%m-%d").or_else(|_| NaiveDate::parse_from_str(text, local)).ok()
}

/// What can be chosen for the filter being typed.
pub fn suggestions(
    state: &State,
    place: Key,
    typed: &Typed,
    today: NaiveDate,
    lang: Lang,
) -> Vec<(CompletionItem, Filter)> {
    const SHOWN: usize = 12;
    let name = typed.name;
    let text = typed.text.trim().to_lowercase();
    let known = |kind: Kind| {
        let named = |f: Found| (f.item(), Filter { name, value: Value::Id(f.id), label: f.name });
        lookup::find(state, place, &kind, &text, SHOWN).into_iter().map(named).collect::<Vec<_>>()
    };
    let plain = |glyph, label: String, detail: Option<String>, value| {
        let label = SharedString::from(label);
        let item = CompletionItem::new(CompletionIcon::Glyph(glyph), label.clone(), detail.map(Into::into));
        (item, Filter { name, value, label })
    };
    match name {
        Name::From | Name::Mentions => known(Kind::User),
        Name::In => known(Kind::Channel(Vec::new())),
        Name::Has => {
            let wanted = HAS
                .into_iter()
                .filter(|(word, label, _)| word.starts_with(&text) || label.get(lang).starts_with(&text));
            wanted.map(|(word, label, glyph)| plain(glyph, label.get(lang).into(), None, Value::What(word))).collect()
        }
        Name::Pinned => {
            let both = [(t::YES, true), (t::NO, false)];
            let wanted = both.into_iter().filter(|(label, _)| label.get(lang).starts_with(&text));
            wanted.map(|(label, on)| plain(Glyph::Pin, label.get(lang).into(), None, Value::Is(on))).collect()
        }
        Name::Before | Name::After | Name::During => {
            let days = [(t::TODAY, 0), (t::YESTERDAY, 1), (t::WEEK_AGO, 7), (t::MONTH_AGO, 30)];
            let usual =
                days.into_iter().filter(|(label, _)| label.get(lang).contains(&text)).filter_map(|(label, ago)| {
                    let day = today.checked_sub_days(Days::new(ago))?;
                    let (_, filter) = plain(Glyph::Event, format::short_date(lang, day), None, Value::Day(day));
                    let shown = format::short_date(lang, day);
                    Some((
                        CompletionItem::new(CompletionIcon::Glyph(Glyph::Event), label.get(lang), Some(shown.into())),
                        filter,
                    ))
                });
            let written = date(&text, lang).map(|day| {
                plain(Glyph::Event, format::short_date(lang, day), Some(format::date(lang, day)), Value::Day(day))
            });
            written.into_iter().chain(usual).collect()
        }
    }
}

/// The first identifier of a day, as counted here.
fn start_of(day: NaiveDate) -> Option<Snowflake> {
    let start = Local.from_local_datetime(&day.and_time(NaiveTime::MIN)).earliest()?;
    Some(Snowflake::from_timestamp_ms(u64::try_from(start.timestamp_millis()).ok()?))
}

/// What to ask the server.
pub fn query(words: &str, filters: &[Filter]) -> SearchQuery {
    let mut query = SearchQuery { content: words.trim().to_owned(), ..Default::default() };
    let next = |day: NaiveDate| day.succ_opt().and_then(start_of);
    // Several dates narrow the search: the closest bounds win.
    let mut no_later = |bound: Option<Snowflake>| {
        query.before = [query.before, bound].into_iter().flatten().min();
    };
    for filter in filters {
        match (filter.name, &filter.value) {
            (Name::Before, Value::Day(day)) => no_later(start_of(*day)),
            (Name::During, Value::Day(day)) => no_later(next(*day)),
            _ => {}
        }
    }
    for filter in filters {
        match (filter.name, &filter.value) {
            (Name::From, Value::Id(id)) => query.authors.push(*id),
            (Name::Mentions, Value::Id(id)) => query.mentions.push(*id),
            (Name::In, Value::Id(id)) => query.channels.push(*id),
            (Name::Has, Value::What(what)) => query.has.push((*what).to_owned()),
            (Name::Pinned, Value::Is(on)) => query.pinned = Some(*on),
            (Name::After, Value::Day(day)) => query.after = query.after.max(next(*day)),
            (Name::During, Value::Day(day)) => query.after = query.after.max(start_of(*day)),
            _ => {}
        }
    }
    query
}

/// Whether both cannot be true at once, so that the new one replaces the other.
pub fn replaces(new: &Filter, old: &Filter) -> bool {
    let single = matches!(new.name, Name::Pinned | Name::Before | Name::After | Name::During);
    new.name == old.name && (single || new.value == old.value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn filter(name: Name, value: Value) -> Filter {
        Filter { name, value, label: "x".into() }
    }

    #[test]
    fn the_filter_being_typed() {
        let read = |text| typed(text).map(|t| (t.name, t.text.to_owned(), t.start));
        assert_eq!(read("hello from:amé du"), Some((Name::From, "amé du".into(), 6)));
        assert_eq!(read("de:"), Some((Name::From, "".into(), 0)));
        assert_eq!(read("après:2026"), Some((Name::After, "2026".into(), 0)));
        assert_eq!(read("from:ana has:im"), Some((Name::Has, "im".into(), 9)));
        assert_eq!(read("HAS: link"), Some((Name::Has, "link".into(), 0)));
        for none in ["", "hello", "within:x", "http://x"] {
            assert_eq!(read(none), None, "{none}");
        }
    }

    #[test]
    fn dates_as_people_write_them() {
        assert_eq!(date("2026-12-28", Lang::French), Some(day(2026, 12, 28)));
        assert_eq!(date("28/12/2026", Lang::French), Some(day(2026, 12, 28)));
        assert_eq!(date("12/28/2026", Lang::English), Some(day(2026, 12, 28)));
        assert_eq!(date("28/12/2026", Lang::English), None);
        assert_eq!(date("soon", Lang::English), None);
    }

    #[test]
    fn filters_become_a_query() {
        let chosen = [
            filter(Name::From, Value::Id(Snowflake(5))),
            filter(Name::From, Value::Id(Snowflake(6))),
            filter(Name::Has, Value::What("image")),
            filter(Name::Pinned, Value::Is(true)),
            filter(Name::During, Value::Day(day(2026, 3, 10))),
        ];
        let q = query(" cats ", &chosen);
        assert_eq!(
            (q.content.as_str(), q.authors, q.has),
            ("cats", vec![Snowflake(5), Snowflake(6)], vec!["image".into()])
        );
        assert_eq!(q.pinned, Some(true));
        let (from, to) = (q.after.unwrap().timestamp_ms(), q.before.unwrap().timestamp_ms());
        assert_eq!(to - from, 86_400_000);
        let narrow = query("", &[filter(Name::Before, Value::Day(day(2026, 3, 10))), chosen[4].clone()]);
        assert_eq!(narrow.before, start_of(day(2026, 3, 10)));
    }

    #[test]
    fn a_new_date_takes_the_place_of_the_former_one() {
        let (a, b) = (Value::Day(day(2026, 1, 1)), Value::Day(day(2026, 1, 2)));
        assert!(replaces(&filter(Name::After, a.clone()), &filter(Name::After, b)));
        let (x, y) = (Value::Id(Snowflake(1)), Value::Id(Snowflake(2)));
        assert!(!replaces(&filter(Name::From, x), &filter(Name::From, y)));
        assert!(!replaces(&filter(Name::After, a.clone()), &filter(Name::Before, a)));
    }
}
