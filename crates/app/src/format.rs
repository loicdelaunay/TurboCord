//! Dates, durations and sizes, as people write them in each language.

use crate::i18n::{Lang, common};
use jiff::{Timestamp, ZonedDateTime, civil::Date, tz::TimeZone};
use turbocord_ui::markdown::{Time, TimeStyle};

pub fn local(ms: u64) -> ZonedDateTime {
    let at = i64::try_from(ms).ok().and_then(|ms| Timestamp::from_millisecond(ms).ok());
    at.unwrap_or_default().to_zoned_datetime(TimeZone::system())
}

pub fn now() -> ZonedDateTime {
    ZonedDateTime::now()
}

/// `3:07`, `1:02:09`.
pub fn elapsed(time: std::time::Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours == 0 { format!("{minutes}:{seconds:02}") } else { format!("{hours}:{minutes:02}:{seconds:02}") }
}

const MONTHS: [(&str, &str); 12] = [
    ("January", "janvier"),
    ("February", "février"),
    ("March", "mars"),
    ("April", "avril"),
    ("May", "mai"),
    ("June", "juin"),
    ("July", "juillet"),
    ("August", "août"),
    ("September", "septembre"),
    ("October", "octobre"),
    ("November", "novembre"),
    ("December", "décembre"),
];
/// From Monday.
const DAYS: [(&str, &str); 7] = [
    ("Monday", "lundi"),
    ("Tuesday", "mardi"),
    ("Wednesday", "mercredi"),
    ("Thursday", "jeudi"),
    ("Friday", "vendredi"),
    ("Saturday", "samedi"),
    ("Sunday", "dimanche"),
];

fn word(lang: Lang, (en, fr): (&'static str, &'static str)) -> &'static str {
    if lang == Lang::French { fr } else { en }
}

/// 14:05 in French, 2:05 PM in English.
pub fn clock(lang: Lang, time: &ZonedDateTime) -> String {
    let (hour, minute) = (time.hour(), time.minute());
    match lang {
        Lang::French => format!("{hour:02}:{minute:02}"),
        Lang::English => {
            let half = if hour < 12 { "AM" } else { "PM" };
            format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
        }
    }
}

/// 28 December 2026
pub fn date(lang: Lang, date: Date) -> String {
    let (day, year) = (date.day(), date.year());
    let month = word(lang, MONTHS[date.month() as usize - 1]);
    match (lang, day) {
        (Lang::French, 1) => format!("1er {month} {year}"),
        (Lang::French, _) => format!("{day} {month} {year}"),
        (Lang::English, _) => format!("{month} {day}, {year}"),
    }
}

/// 28/12/2026
pub fn short_date(lang: Lang, date: Date) -> String {
    let (day, month, year) = (date.day(), date.month(), date.year());
    match lang {
        Lang::French => format!("{day:02}/{month:02}/{year}"),
        Lang::English => format!("{month}/{day}/{year}"),
    }
}

/// Monday, 28 December 2026 14:05
pub fn full(lang: Lang, time: &ZonedDateTime) -> String {
    let day = word(lang, DAYS[time.weekday().to_monday_zero_offset() as usize]);
    let (date, clock) = (date(lang, time.date()), clock(lang, time));
    match lang {
        Lang::French => format!("{day} {date} {clock}"),
        Lang::English => format!("{day}, {date} {clock}"),
    }
}

/// Next to a message: only the hour today, the day before that.
pub fn message_time(lang: Lang, time: &ZonedDateTime, today: Date) -> String {
    let clock = clock(lang, time);
    match (today - time.date()).get_days() {
        0 => common::today_at(lang, clock),
        1 => common::yesterday_at(lang, clock),
        _ => format!("{} {clock}", short_date(lang, time.date())),
    }
}

/// "in 3 hours", "il y a 2 jours".
pub fn relative(lang: Lang, seconds: i64) -> String {
    const UNITS: [(i64, &str, &str); 6] = [
        (31_536_000, "year", "an"),
        (2_592_000, "month", "mois"),
        (86_400, "day", "jour"),
        (3600, "hour", "heure"),
        (60, "minute", "minute"),
        (1, "second", "seconde"),
    ];
    let distance = seconds.abs();
    let (size, en, fr) = UNITS.into_iter().find(|(size, ..)| distance >= *size).unwrap_or(UNITS[5]);
    let count = distance / size;
    let plural = if (lang == Lang::French && count < 2) || count == 1 || fr == "mois" && lang == Lang::French {
        ""
    } else {
        "s"
    };
    match (lang, seconds > 0) {
        (Lang::French, true) => format!("dans {count} {fr}{plural}"),
        (Lang::French, false) => format!("il y a {count} {fr}{plural}"),
        (Lang::English, true) => format!("in {count} {en}{plural}"),
        (Lang::English, false) => format!("{count} {en}{plural} ago"),
    }
}

/// A `<t:…>` of a message.
pub fn timestamp(lang: Lang, unix: i64, style: TimeStyle) -> Time {
    let Ok(at) = Timestamp::from_second(unix) else { return Time::default() };
    let time = at.to_zoned_datetime(TimeZone::system());
    let day = time.date();
    let text = match style {
        TimeStyle::ShortTime => clock(lang, &time),
        TimeStyle::LongTime => format!("{:02}:{:02}:{:02}", time.hour(), time.minute(), time.second()),
        TimeStyle::ShortDate => short_date(lang, day),
        TimeStyle::LongDate => date(lang, day),
        TimeStyle::ShortDateTime => format!("{} {}", date(lang, day), clock(lang, &time)),
        TimeStyle::LongDateTime => full(lang, &time),
        TimeStyle::Relative => relative(lang, unix - now().timestamp().as_second()),
    };
    Time { text: text.into(), full: full(lang, &time).into() }
}

/// 12 s, 3 min 20 s, 2 h 5 min.
pub fn duration(seconds: u64) -> String {
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes) {
        (0, 0) => format!("{rest} s"),
        (0, _) if rest == 0 => format!("{minutes} min"),
        (0, _) => format!("{minutes} min {rest} s"),
        (_, 0) => format!("{hours} h"),
        _ => format!("{hours} h {minutes} min"),
    }
}

pub fn bytes(lang: Lang, size: u64) -> String {
    let scaled = |unit: u64| {
        let tenths = size.saturating_mul(10) / unit;
        let point = if lang == Lang::French { ',' } else { '.' };
        if tenths >= 100 || tenths.is_multiple_of(10) {
            (tenths / 10).to_string()
        } else {
            format!("{}{point}{}", tenths / 10, tenths % 10)
        }
    };
    match size {
        0..1024 => common::bytes(lang, size),
        1024..0x10_0000 => common::kilobytes(lang, scaled(1024)),
        0x10_0000..0x4000_0000 => common::megabytes(lang, scaled(0x10_0000)),
        _ => common::gigabytes(lang, scaled(0x4000_0000)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Lang::{English, French};

    fn at(y: i16, m: i8, d: i8, h: i8, min: i8) -> ZonedDateTime {
        jiff::civil::date(y, m, d).at(h, min, 0, 0).to_zoned_datetime(TimeZone::system()).unwrap()
    }

    #[test]
    fn dates_in_both_languages() {
        let time = at(2026, 12, 28, 14, 5);
        assert_eq!(clock(French, &time), "14:05");
        assert_eq!(clock(English, &time), "2:05 PM");
        assert_eq!(clock(English, &at(2026, 1, 1, 0, 30)), "12:30 AM");
        assert_eq!(full(French, &time), "lundi 28 décembre 2026 14:05");
        assert_eq!(full(English, &time), "Monday, December 28, 2026 2:05 PM");
        assert_eq!(date(French, at(2026, 8, 1, 0, 0).date()), "1er août 2026");
    }

    #[test]
    fn a_message_says_its_day_only_when_needed() {
        let today = at(2026, 12, 28, 0, 0).date();
        assert_eq!(message_time(French, &at(2026, 12, 28, 9, 0), today), "Aujourd’hui à 09:00");
        assert_eq!(message_time(English, &at(2026, 12, 27, 9, 0), today), "Yesterday at 9:00 AM");
        assert_eq!(message_time(French, &at(2026, 12, 1, 9, 0), today), "01/12/2026 09:00");
    }

    #[test]
    fn distances_in_time() {
        assert_eq!(relative(English, -86_400 * 3), "3 days ago");
        assert_eq!(relative(English, 3600), "in 1 hour");
        assert_eq!(relative(French, -86_400 * 70), "il y a 2 mois");
        assert_eq!(relative(French, 7200), "dans 2 heures");
        assert_eq!(relative(French, 0), "il y a 0 seconde");
        assert_eq!((duration(5), duration(200), duration(7200)), ("5 s".into(), "3 min 20 s".into(), "2 h".into()));
    }

    /// Whoever writes a message chooses the number.
    #[test]
    fn no_timestamp_is_too_far() {
        let styles = [
            TimeStyle::ShortTime,
            TimeStyle::LongTime,
            TimeStyle::ShortDate,
            TimeStyle::LongDate,
            TimeStyle::ShortDateTime,
            TimeStyle::LongDateTime,
            TimeStyle::Relative,
        ];
        let limits = [Timestamp::MIN.as_second(), Timestamp::MAX.as_second(), 8_210_266_876_799, -8_334_601_228_800];
        let around = limits.into_iter().flat_map(|l| (-200_000..=200_000).step_by(3600).map(move |d| l + d));
        for unix in around.chain([i64::MIN, i64::MAX, i64::MIN + 1, 0]) {
            for style in styles {
                timestamp(French, unix, style);
                timestamp(English, unix, style);
            }
        }
        for ms in [0, i64::MAX as u64, u64::MAX, 253_402_300_799_999] {
            full(French, &local(ms));
        }
    }

    #[test]
    fn sizes() {
        assert_eq!(bytes(English, 12), "12 B");
        assert_eq!(bytes(French, 1536), "1,5 Ko");
        assert_eq!(bytes(English, 25 << 20), "25 MB");
        assert_eq!(bytes(French, u64::MAX), "1717986918 Go");
    }
}
