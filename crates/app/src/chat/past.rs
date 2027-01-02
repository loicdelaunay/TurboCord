//! The past of a message that was edited or deleted, as the settings say: below it, in its text, or
//! in a bubble.

use crate::{format, i18n::Lang, plugins::shown::former};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, State, markup, state::Item};
use turbocord_ui::{
    UiExt,
    base::tip_rich,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// Of words: beyond, comparing would take longer than a frame.
const LONGEST: usize = 600;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Same,
    Gone,
    New,
}

/// Words, and everything between them one by one.
fn words(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices() {
        if c.is_alphanumeric() {
            start.get_or_insert(at);
            continue;
        }
        if let Some(start) = start.take() {
            found.push(&text[start..at]);
        }
        found.push(&text[at..at + c.len_utf8()]);
    }
    found.extend(start.map(|start| &text[start..]));
    found
}

/// What goes from a text to another one. `None` when they are too long to compare.
pub fn compare(before: &str, after: &str) -> Option<Vec<(Part, String)>> {
    let (old, new) = (words(before), words(after));
    if old.len() > LONGEST || new.len() > LONGEST {
        return None;
    }
    // The longest common part of what is left of both, from each place.
    let wide = new.len() + 1;
    let mut common = vec![0u16; (old.len() + 1) * wide];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i * wide + j] = match old[i] == new[j] {
                true => common[(i + 1) * wide + j + 1] + 1,
                false => common[(i + 1) * wide + j].max(common[i * wide + j + 1]),
            };
        }
    }
    let mut parts: Vec<(Part, String)> = Vec::new();
    let mut push = |part: Part, word: &str| match parts.last_mut() {
        Some((last, text)) if *last == part => text.push_str(word),
        _ => parts.push((part, word.to_owned())),
    };
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            push(Part::Same, new[j]);
            (i, j) = (i + 1, j + 1);
        } else if j == new.len() || i < old.len() && common[(i + 1) * wide + j] >= common[i * wide + j + 1] {
            push(Part::Gone, old[i]);
            i += 1;
        } else {
            push(Part::New, new[j]);
            j += 1;
        }
    }
    Some(parts)
}

/// The text of a message with what was taken out of it struck, and what was added marked. From its
/// oldest text that we know.
pub fn inline(state: &State, channel: Key, item: &Item, edited: SharedString) -> Option<AnyElement> {
    let before = markup::plain(state, channel, &item.edits.first()?.content);
    let after = markup::plain(state, channel, &item.message.content);
    let parts = compare(&before, &after)?;
    let mut text = String::new();
    let mut marks = Vec::new();
    let mut former = Part::Same;
    for (part, words) in &parts {
        // What replaces a word does not touch it.
        if (std::mem::replace(&mut former, *part), *part) == (Part::Gone, Part::New) {
            text.push('\u{2009}');
        }
        let start = text.len();
        text.push_str(words);
        let style = match part {
            Part::Same => continue,
            Part::Gone => HighlightStyle {
                color: Some(color(ColorRole::ERROR).into()),
                strikethrough: Some(StrikethroughStyle { thickness: px(1.0), color: None }),
                ..Default::default()
            },
            Part::New => {
                HighlightStyle { background_color: Some(tint(ColorRole::SUCCESS, 0.25)), ..Default::default() }
            }
        };
        marks.push((start..text.len(), style));
    }
    let start = text.len();
    text.push(' ');
    text.push_str(&edited);
    let quiet = HighlightStyle { color: Some(color(ColorRole::ON_SURFACE_VARIANT).into()), ..Default::default() };
    marks.push((start..text.len(), quiet));
    let text = StyledText::new(text).with_highlights(marks);
    Some(div().debug_selector(|| "past-inline".into()).child(text).into_any_element())
}

/// Something of a message, with a bubble that tells its past: when it was deleted, and its former texts.
pub fn hover(what: AnyElement, deleted: Option<SharedString>, item: &Item, edits: bool, lang: Lang) -> AnyElement {
    let edits: Vec<_> = if edits { item.edits.clone() } else { Vec::new() };
    if deleted.is_none() && edits.is_empty() {
        return what;
    }
    let bubble = tip_rich(move |cx| {
        let gap = px(cx.ui().metrics().gap * 0.75);
        let deleted =
            deleted.clone().map(|text| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(text));
        let edits = edits.iter().map(|edit| former(&edit.content, Some(edit.until), lang));
        div().flex().flex_col().gap(gap).children(deleted).children(edits.collect::<Vec<_>>()).into_any_element()
    });
    div().id("past").debug_selector(|| "past".into()).tooltip(bubble).child(what).into_any_element()
}

/// When a message was deleted, in words.
pub fn deleted(at: u64, lang: Lang) -> SharedString {
    crate::i18n::chat::deleted_at(lang, format::clock(lang, &format::local(at))).into()
}

#[cfg(test)]
mod tests {
    use super::{LONGEST, Part::*, compare};

    #[test]
    fn what_changed_is_found_word_by_word() {
        let show = |before: &str, after: &str| {
            let parts = compare(before, after).unwrap();
            let show = parts.iter().map(|(part, text)| match part {
                Same => text.clone(),
                Gone => format!("[-{text}]"),
                New => format!("[+{text}]"),
            });
            show.collect::<String>()
        };
        assert_eq!(show("The meeting is at 3 pm.", "The meeting is at 5 pm."), "The meeting is at [-3][+5] pm.");
        assert_eq!(show("same", "same"), "same");
        assert_eq!(show("", "new"), "[+new]");
        assert_eq!(show("gone", ""), "[-gone]");
        assert_eq!(show("été à Paris", "été à Lyon, demain"), "été à [-Paris][+Lyon, demain]");
        // Whatever happens, both texts can be read again from it.
        for (before, after) in [("a b c d", "b d e"), ("x", "y"), ("aa bb", "bb aa"), ("🎉 ok", "ok 🎉!")] {
            let parts = compare(before, after).unwrap();
            let text =
                |without| parts.iter().filter(|(p, _)| *p != without).map(|(_, t)| t.as_str()).collect::<String>();
            assert_eq!((text(New).as_str(), text(Gone).as_str()), (before, after));
        }
        assert!(compare(&"a ".repeat(LONGEST), "a").is_none());
    }
}
