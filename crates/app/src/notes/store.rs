//! Notes on the disk, one file for each, and how several are read as a single exchange.

use crate::{
    format,
    i18n::{Lang, notes as t},
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use turbocord_core::{Key, Snowflake};

/// What someone did, or said, in the order of time.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Line {
    /// Unix milliseconds.
    pub at: u64,
    pub who: Snowflake,
    /// As they were called then.
    pub name: String,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum What {
    Said { text: String, language: String },
    Joined,
    Left,
}

/// What was noted from one moment to another, of a person or of a whole channel.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Note {
    /// When it began, in Unix milliseconds, which is also its name.
    pub began: u64,
    pub channel: Key,
    /// The channel and its guild, or the conversation, as they were called then.
    pub place: String,
    /// The only person it is about. Everybody otherwise.
    pub whom: Option<(Snowflake, String)>,
    /// Who was there when it began.
    #[serde(default)]
    pub there: Vec<String>,
    /// Absent while it goes on, and after a crash.
    #[serde(default)]
    pub ended: Option<u64>,
    #[serde(default)]
    pub lines: Vec<Line>,
}

impl Note {
    /// At its place in time: what is long to write comes after what was said later.
    pub fn add(&mut self, line: Line) {
        let place = self.lines.partition_point(|known| known.at <= line.at);
        self.lines.insert(place, line);
    }

    pub fn title(&self) -> String {
        match &self.whom {
            Some((_, name)) => format!("{name} · {}", self.place),
            None => self.place.clone(),
        }
    }

    /// The last thing that is known to have happened.
    pub fn end(&self) -> u64 {
        self.ended.or(self.lines.last().map(|l| l.at)).unwrap_or(self.began).max(self.began)
    }
}

/// Several notes as a single exchange. What two of them heard is there once.
pub fn together<'a>(notes: impl IntoIterator<Item = &'a Note>) -> Vec<Line> {
    let mut lines: Vec<_> = notes.into_iter().flat_map(|note| note.lines.iter().cloned()).collect();
    lines.sort_by_key(|line| (line.at, line.who));
    lines.dedup();
    lines
}

/// For another application, in Markdown: one paragraph for everything that someone says in a row.
pub fn written(notes: &[&Note], lang: Lang) -> String {
    let mut text = String::new();
    for note in notes {
        let time = format::local(note.began);
        text.push_str(&format!("# {}\n\n{}\n\n", note.title(), format::full(lang, &time)));
        if !note.there.is_empty() {
            text.push_str(&format!("{}\n\n", t::there(lang, note.there.join(", "))));
        }
    }
    let mut speaker = None;
    for line in together(notes.iter().copied()) {
        let time = format::clock(lang, &format::local(line.at));
        match &line.what {
            What::Said { text: said, .. } if speaker == Some(line.who) => text.push_str(&format!(" {said}")),
            What::Said { text: said, .. } => {
                let space = if speaker.is_some() { "\n\n" } else { "" };
                text.push_str(&format!("{space}**{}** ({time}) : {said}", line.name));
            }
            What::Joined | What::Left => {
                let space = if speaker.is_some() { "\n\n" } else { "" };
                let words =
                    if line.what == What::Joined { t::joined(lang, &line.name) } else { t::left(lang, &line.name) };
                text.push_str(&format!("{space}*{words} ({time})*\n\n"));
            }
        }
        speaker = matches!(line.what, What::Said { .. }).then_some(line.who);
    }
    text.trim_end().to_owned() + "\n"
}

/// The folder of the notes.
#[derive(Clone)]
pub struct Store(PathBuf);

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder)
    }

    fn file(&self, began: u64) -> PathBuf {
        self.0.join(format!("{began}.json"))
    }

    /// Every note, the last one first. What cannot be read is left alone.
    pub fn all(&self) -> Vec<Note> {
        let Ok(files) = fs::read_dir(&self.0) else { return Vec::new() };
        let read = |path: &Path| -> Option<Note> { serde_json::from_slice(&fs::read(path).ok()?).ok() };
        let files =
            files.flatten().map(|file| file.path()).filter(|path| path.extension().is_some_and(|e| e == "json"));
        let mut notes: Vec<_> = files.filter_map(|path| read(&path)).collect();
        notes.sort_by_key(|note| std::cmp::Reverse(note.began));
        notes
    }

    /// Returns what it takes on the disk. Whole or not at all: the former file stays until then.
    pub fn save(&self, note: &Note) -> io::Result<u64> {
        fs::create_dir_all(&self.0)?;
        let content = serde_json::to_vec(note)?;
        let (file, part) = (self.file(note.began), self.0.join(format!("{}.part", note.began)));
        fs::write(&part, &content)?;
        fs::rename(part, file)?;
        Ok(content.len() as u64)
    }

    pub fn delete(&self, began: u64) -> io::Result<()> {
        fs::remove_file(self.file(began))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_core::InstanceId;

    fn said(at: u64, who: u64, name: &str, text: &str) -> Line {
        let what = What::Said { text: text.into(), language: "fr".into() };
        Line { at, who: Snowflake(who), name: name.into(), what }
    }

    fn note(began: u64, lines: Vec<Line>) -> Note {
        let channel = Key::new(InstanceId(1), Snowflake(5));
        let mut note =
            Note { began, channel, place: "Lounge".into(), whom: None, there: vec![], ended: None, lines: vec![] };
        lines.into_iter().for_each(|line| note.add(line));
        note
    }

    #[test]
    fn several_notes_read_as_one_exchange() {
        let ana = note(1000, vec![said(3000, 1, "Ana", "Et toi ?"), said(1000, 1, "Ana", "Ça va ?")]);
        assert_eq!(ana.lines.iter().map(|l| l.at).collect::<Vec<_>>(), [1000, 3000], "in the order of time");
        let bob = note(1500, vec![said(2000, 2, "Bob", "Oui."), said(2500, 2, "Bob", "Très bien.")]);
        // That of the channel heard one of them too.
        let all = note(1, vec![said(2000, 2, "Bob", "Oui.")]);
        let lines = together([&bob, &ana, &all]);
        let words: Vec<_> = lines.iter().map(|l| (l.name.as_str(), l.at)).collect();
        assert_eq!(words, [("Ana", 1000), ("Bob", 2000), ("Bob", 2500), ("Ana", 3000)]);

        let mut all = note(1000, lines);
        all.add(Line { at: 2700, who: Snowflake(3), name: "Zoé".into(), what: What::Joined });
        let text = written(&[&all], Lang::French);
        assert!(text.contains(") : Oui. Très bien.\n\n*Zoé "), "{text}");
        assert!(text.starts_with("# Lounge\n\n") && text.matches("**Ana**").count() == 2, "{text}");
    }

    #[test]
    fn notes_are_kept_until_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("notes"));
        assert!(store.all().is_empty());
        let (first, mut second) = (note(1000, vec![said(1200, 1, "Ana", "Salut")]), note(2000, vec![]));
        assert!(store.save(&first).unwrap() > 50);
        store.save(&second).unwrap();
        second.ended = Some(5000);
        store.save(&second).unwrap();
        fs::write(dir.path().join("notes/other.json"), "no note").unwrap();
        assert_eq!(store.all(), [second, first.clone()]);
        store.delete(2000).unwrap();
        assert_eq!(store.all(), [first]);
    }
}
