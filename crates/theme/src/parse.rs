//! Reads theme files by hand rather than through serde, to report every
//! mistake with its line and to treat unknown keys as mere warnings.

use crate::theme::{Chat, Mode, Role, Theme, Tint, Variant, valid_id};
use crate::{Density, Rgb};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::{Range, RangeInclusive};
use toml::Spanned;
use toml::de::{DeTable, DeValue};

pub(crate) const MAX_ID: usize = 64;
const MAX_TEXT: usize = 100;
const COLOR: Expected = Expected::Color;

#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub theme: Theme,
    pub warnings: Vec<Problem>,
}

/// Something wrong at one place of a theme file. `Display` is English; the UI
/// translates from `kind`.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// From 1. 1 when the problem is something missing.
    pub line: usize,
    pub column: usize,
    /// Dotted path such as `overrides.dark.surface`, empty for a syntax error.
    pub field: String,
    pub kind: ProblemKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProblemKind {
    /// Not valid TOML. The text comes from the parser, in English.
    Syntax(String),
    Missing,
    /// Only a warning: the key is ignored.
    Unknown {
        suggestion: Option<&'static str>,
    },
    WrongType(Expected),
    InvalidColor,
    OutOfRange {
        min: f32,
        max: f32,
    },
    UnknownValue {
        allowed: &'static [&'static str],
    },
    InvalidId,
    TooLong {
        max: usize,
    },
    /// Only a warning: another file has the same id, so the file name is used.
    DuplicateId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expected {
    Text,
    Number,
    Table,
    Color,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}", self.line)?;
        if !self.field.is_empty() {
            write!(f, ", `{}`", self.field)?;
        }
        f.write_str(": ")?;
        match &self.kind {
            ProblemKind::Syntax(message) => f.write_str(message),
            ProblemKind::Missing => f.write_str("this field is required"),
            ProblemKind::Unknown { suggestion: None } => f.write_str("unknown field, ignored"),
            ProblemKind::Unknown { suggestion: Some(name) } => {
                write!(f, "unknown field, ignored; did you mean `{name}`?")
            }
            ProblemKind::WrongType(Expected::Text) => f.write_str("expected a text in quotes"),
            ProblemKind::WrongType(Expected::Number) => f.write_str("expected a number"),
            ProblemKind::WrongType(Expected::Table) => f.write_str("expected a section"),
            ProblemKind::WrongType(Expected::Color) | ProblemKind::InvalidColor => {
                f.write_str("expected a colour such as \"#5B7FFF\"")
            }
            ProblemKind::OutOfRange { min, max } => write!(f, "must be between {min} and {max}"),
            ProblemKind::UnknownValue { allowed } => write!(f, "must be one of: {}", allowed.join(", ")),
            ProblemKind::InvalidId => {
                write!(f, "use 1 to {MAX_ID} lowercase letters, digits, `-` or `_`")
            }
            ProblemKind::TooLong { max } => write!(f, "too long, {max} characters at most"),
            ProblemKind::DuplicateId => f.write_str("another theme has this id; the file name is used instead"),
        }
    }
}

pub(crate) fn parse(text: &str, default_id: &str) -> Result<Parsed, Vec<Problem>> {
    let mut reader = Reader { text, errors: Vec::new(), warnings: Vec::new() };
    let table = match DeTable::parse(text) {
        Ok(table) => table.into_inner(),
        Err(e) => {
            let kind = ProblemKind::Syntax(e.message().to_owned());
            return Err(vec![reader.problem(e.span().unwrap_or(0..0), "", kind)]);
        }
    };
    let theme = reader.theme(&table, default_id);
    match theme {
        Some(theme) if reader.errors.is_empty() => Ok(Parsed { theme, warnings: reader.warnings }),
        _ => Err(reader.errors),
    }
}

struct Reader<'a> {
    text: &'a str,
    errors: Vec<Problem>,
    warnings: Vec<Problem>,
}

/// One table of the file, and its path to name fields with.
#[derive(Clone, Copy)]
struct Section<'a> {
    path: &'static str,
    table: Option<&'a DeTable<'a>>,
}

impl<'a> Section<'a> {
    fn get(self, key: &str) -> Option<&'a Spanned<DeValue<'a>>> {
        self.table?.get(key)
    }

    fn field(self, key: &str) -> String {
        if self.path.is_empty() { key.into() } else { format!("{}.{key}", self.path) }
    }
}

impl Reader<'_> {
    fn theme(&mut self, table: &DeTable<'_>, default_id: &str) -> Option<Theme> {
        let root = Section { path: "", table: Some(table) };
        self.unknown(
            root,
            &[
                "id",
                "name",
                "author",
                "seed",
                "variant",
                "contrast",
                "mode",
                "density",
                "shape",
                "font",
                "chat",
                "overrides",
            ],
        );
        let id = self.text(root, "id").unwrap_or_else(|| default_id.to_owned());
        if !valid_id(&id) {
            self.error(root, "id", ProblemKind::InvalidId);
        }
        let name = self.required(root, "name", Self::text);
        let seed = self.required(root, "seed", Self::color);
        // A placeholder keeps the checks below going when these are missing.
        let mut theme = Theme::new(id, name.clone().unwrap_or_default(), seed.unwrap_or(Rgb(0, 0, 0)));
        theme.author = self.text(root, "author");
        set(&mut theme.variant, self.choice(root, "variant", Variant::NAMES, Variant::from_name));
        set(&mut theme.contrast, self.number(root, "contrast", -1.0..=1.0));
        set(&mut theme.mode, self.choice(root, "mode", Mode::NAMES, Mode::from_name));
        theme.density = self.choice(root, "density", Density::NAMES, Density::from_name);

        let shape = self.section(root, "shape", "shape");
        self.unknown(shape, &["scale"]);
        set(&mut theme.shape.scale, self.number(shape, "scale", 0.0..=2.0));

        let font = self.section(root, "font", "font");
        self.unknown(font, &["family", "mono", "size"]);
        theme.font.family = self.text(font, "family");
        theme.font.mono = self.text(font, "mono");
        set(&mut theme.font.size, self.number(font, "size", 8.0..=32.0));

        let chat = self.section(root, "chat", "chat");
        self.unknown(chat, &["mention", "deleted", "own_message"]);
        theme.chat = Chat {
            mention: self.tint(chat, "mention"),
            deleted: self.tint(chat, "deleted"),
            own_message: self.tint(chat, "own_message"),
        };

        let overrides = self.section(root, "overrides", "overrides");
        self.unknown(overrides, &["light", "dark"]);
        let light = self.section(overrides, "light", "overrides.light");
        theme.overrides.light = self.roles(light);
        let dark = self.section(overrides, "dark", "overrides.dark");
        theme.overrides.dark = self.roles(dark);
        (name.is_some() && seed.is_some()).then_some(theme)
    }

    fn problem(&self, span: Range<usize>, field: impl Into<String>, kind: ProblemKind) -> Problem {
        let before = self.text.get(..span.start).unwrap_or(self.text);
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        Problem {
            line: before.matches('\n').count() + 1,
            column: before[line_start..].chars().count() + 1,
            field: field.into(),
            kind,
        }
    }

    fn error(&mut self, section: Section<'_>, key: &str, kind: ProblemKind) {
        let span = section.get(key).map_or(0..0, Spanned::span);
        let problem = self.problem(span, section.field(key), kind);
        self.errors.push(problem);
    }

    fn unknown(&mut self, section: Section<'_>, known: &'static [&'static str]) {
        for key in section.table.into_iter().flat_map(|table| table.keys()) {
            let name = key.get_ref().as_ref();
            if !known.contains(&name) {
                let kind = ProblemKind::Unknown { suggestion: closest(name, known) };
                self.warnings.push(self.problem(key.span(), section.field(name), kind));
            }
        }
    }

    fn required<'t, T>(
        &mut self,
        section: Section<'t>,
        key: &str,
        read: fn(&mut Self, Section<'t>, &str) -> Option<T>,
    ) -> Option<T> {
        if section.get(key).is_none() {
            self.error(section, key, ProblemKind::Missing);
        }
        read(self, section, key)
    }

    fn section<'t>(&mut self, parent: Section<'t>, key: &str, path: &'static str) -> Section<'t> {
        let value = parent.get(key);
        let table = value.and_then(|v| v.get_ref().as_table());
        if value.is_some() && table.is_none() {
            self.error(parent, key, ProblemKind::WrongType(Expected::Table));
        }
        Section { path, table }
    }

    fn text(&mut self, section: Section<'_>, key: &str) -> Option<String> {
        let value = section.get(key)?;
        let Some(text) = value.get_ref().as_str() else {
            self.error(section, key, ProblemKind::WrongType(Expected::Text));
            return None;
        };
        if text.chars().count() > MAX_TEXT {
            self.error(section, key, ProblemKind::TooLong { max: MAX_TEXT });
            return None;
        }
        Some(text.trim().to_owned()).filter(|text| !text.is_empty())
    }

    fn number(&mut self, section: Section<'_>, key: &str, range: RangeInclusive<f32>) -> Option<f32> {
        let number = match section.get(key)?.get_ref() {
            DeValue::Integer(i) => i.as_str().parse::<f32>().ok(),
            DeValue::Float(f) => f.as_str().parse().ok(),
            _ => None,
        };
        let Some(number) = number else {
            self.error(section, key, ProblemKind::WrongType(Expected::Number));
            return None;
        };
        if !range.contains(&number) {
            self.error(section, key, ProblemKind::OutOfRange { min: *range.start(), max: *range.end() });
            return None;
        }
        Some(number)
    }

    fn choice<T>(
        &mut self,
        section: Section<'_>,
        key: &str,
        allowed: &'static [&'static str],
        from_name: fn(&str) -> Option<T>,
    ) -> Option<T> {
        let text = self.text(section, key)?;
        let value = from_name(&text);
        if value.is_none() {
            self.error(section, key, ProblemKind::UnknownValue { allowed });
        }
        value
    }

    fn color(&mut self, section: Section<'_>, key: &str) -> Option<Rgb> {
        let kind = match section.get(key)?.get_ref().as_str().map(Rgb::parse) {
            Some(Some(color)) => return Some(color),
            Some(None) => ProblemKind::InvalidColor,
            None => ProblemKind::WrongType(COLOR),
        };
        self.error(section, key, kind);
        None
    }

    /// `"#RRGGBB"`, or `{ light = "..", dark = ".." }`.
    fn tint(&mut self, section: Section<'_>, key: &'static str) -> Option<Tint> {
        let Some(table) = section.get(key)?.get_ref().as_table() else {
            let color = self.color(section, key)?;
            return Some(Tint { light: color, dark: color });
        };
        let path = match key {
            "mention" => "chat.mention",
            "deleted" => "chat.deleted",
            _ => "chat.own_message",
        };
        let pair = Section { path, table: Some(table) };
        self.unknown(pair, &["light", "dark"]);
        let light = self.required(pair, "light", Self::color);
        let dark = self.required(pair, "dark", Self::color);
        Some(Tint { light: light?, dark: dark? })
    }

    fn roles(&mut self, section: Section<'_>) -> BTreeMap<Role, Rgb> {
        self.unknown(section, Role::NAMES);
        Role::ALL.iter().filter_map(|role| Some((*role, self.color(section, role.name())?))).collect()
    }
}

fn set<T>(target: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *target = value;
    }
}

/// The known name at most two typing mistakes away.
fn closest(name: &str, known: &'static [&'static str]) -> Option<&'static str> {
    // Also bounds the work on absurdly long keys.
    if name.len() > 40 {
        return None;
    }
    let normalized = name.to_lowercase().replace('-', "_");
    known
        .iter()
        .map(|k| (distance(&normalized, k), *k))
        .filter(|(d, k)| *d <= 2 && *d < k.len() / 2)
        .min()
        .map(|(_, k)| k)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = diagonal + usize::from(ca != *cb);
            diagonal = row[j + 1];
            row[j + 1] = cost.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = "name = \"Mine\"\nseed = \"#5B7FFF\"\n";

    fn errors(text: &str) -> Vec<Problem> {
        Theme::parse(text, "file").unwrap_err()
    }

    #[test]
    fn name_and_seed_are_enough() {
        let Parsed { theme, warnings } = Theme::parse(MINIMAL, "my-file").unwrap();
        assert_eq!(theme, Theme::new("my-file", "Mine", Rgb(0x5b, 0x7f, 0xff)));
        assert_eq!(warnings, []);
    }

    #[test]
    fn unknown_keys_are_warnings_with_a_suggestion() {
        let text = format!("{MINIMAL}contrsat = 1\n\n[overrides.dark]\nSurface-Dim = \"#000\"\nzzz = 1\n");
        let warnings = Theme::parse(&text, "x").unwrap().warnings;
        let seen: Vec<_> = warnings.iter().map(|w| (w.line, w.field.as_str(), w.kind.clone())).collect();
        let unknown = |suggestion| ProblemKind::Unknown { suggestion };
        assert!(seen.contains(&(3, "contrsat", unknown(Some("contrast")))));
        assert!(seen.contains(&(6, "overrides.dark.Surface-Dim", unknown(Some("surface_dim")))));
        assert!(seen.contains(&(7, "overrides.dark.zzz", unknown(None))));
        assert_eq!(seen.len(), 3);
    }

    #[test]
    fn every_error_is_reported_with_its_line_and_field() {
        let text = "seed = \"blue\"\nvariant = \"tonal\"\ncontrast = 3\nmode = 1\nshape = 2\n\
                    [font]\nsize = \"big\"\n[chat]\nmention = { light = \"#fff\" }\n[overrides.light]\n  surface = 12\n";
        let errors = errors(text);
        let seen: Vec<_> = errors.iter().map(|e| (e.line, e.field.as_str())).collect();
        for expected in [
            (1, "name"),
            (1, "seed"),
            (2, "variant"),
            (3, "contrast"),
            (4, "mode"),
            (5, "shape"),
            (7, "font.size"),
            (1, "chat.mention.dark"),
            (11, "overrides.light.surface"),
        ] {
            assert!(seen.contains(&expected), "{expected:?} not in {seen:?}");
        }
        assert_eq!(errors.len(), 9);
        let contrast = errors.iter().find(|e| e.field == "contrast").unwrap();
        assert_eq!(contrast.column, 12);
        assert_eq!(contrast.to_string(), "line 3, `contrast`: must be between -1 and 1");
    }

    #[test]
    fn syntax_errors_point_at_the_line() {
        let errors = errors("name = \"A\"\nseed = #123456\n");
        assert_eq!((errors.len(), errors[0].line), (1, 2));
        assert!(matches!(errors[0].kind, ProblemKind::Syntax(_)));
    }

    #[test]
    fn hostile_input_is_refused_without_panicking() {
        for text in
            ["", "\u{0}", "id = \"../x\"", "seed = nan", "contrast = nan\nname='a'\nseed='#fff'", "a.b.c.d = 1", "é"]
        {
            assert!(Theme::parse(text, "x").is_err(), "{text:?}");
        }
        assert!(Theme::parse(&format!("{MINIMAL}author = \"{}\"", "é".repeat(101)), "x").is_err());
    }
}
