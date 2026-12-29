//! What finishes the word being written: people, channels, emoji, commands.

use super::slash::{self, BUILT_IN, Slash};
use crate::{
    i18n::{Translate, compose as t},
    images,
    lookup::{self, Kind},
    shared::AppExt,
};
use gpui_kit::{App, ScrollHandle, SharedString};
use std::ops::Range;
use turbocord_core::{
    Key,
    composer::{QueryKind, query_at},
};
use turbocord_model::Permissions;
use turbocord_ui::{
    composer::{Completion, CompletionIcon, CompletionItem},
    emoji,
    icons::Glyph,
};

/// What a suggestion does once chosen.
#[derive(Clone)]
pub enum Insert {
    /// Text, and what is sent in its place.
    Word(String, Option<String>),
    Command(Slash),
}

pub struct Suggestions {
    /// What is replaced, in bytes.
    pub range: Range<usize>,
    title: SharedString,
    pub items: Vec<CompletionItem>,
    inserts: Vec<Insert>,
    selected: usize,
    scroll: ScrollHandle,
    /// To ask the server for more people.
    pub people: Option<String>,
    /// The commands were not received yet.
    pub commands: bool,
}

const SHOWN: usize = 10;
const COMMANDS: usize = 50;

impl Suggestions {
    fn new(range: Range<usize>, title: SharedString) -> Self {
        Self {
            range,
            title,
            items: Vec::new(),
            inserts: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::new(),
            people: None,
            commands: false,
        }
    }

    fn push(&mut self, item: CompletionItem, insert: Insert) {
        self.items.push(item);
        self.inserts.push(insert);
    }

    pub fn move_by(&mut self, step: isize) {
        // Those that cannot be chosen come last.
        let count = self.items.iter().take_while(|i| !i.locked).count() as isize;
        if count > 0 {
            self.selected = (self.selected as isize + step).rem_euclid(count) as usize;
            Completion::reveal(&self.items, self.selected, &self.scroll);
        }
    }

    /// Stays on the same line when the list is made again.
    pub fn keep_selection(&mut self, former: &Self) {
        if former.range.start == self.range.start && former.items.get(former.selected).is_some() {
            let same = self.items.iter().position(|i| i.title == former.items[former.selected].title);
            self.selected = if former.selected == 0 { 0 } else { same.unwrap_or(0) };
            self.scroll = former.scroll.clone();
        }
    }

    pub fn chosen(&self, index: Option<usize>) -> Option<Insert> {
        let index = index.unwrap_or(self.selected);
        self.inserts.get(index).filter(|_| self.items.get(index).is_some_and(|i| !i.locked)).cloned()
    }

    pub fn view(&self) -> Completion {
        Completion::new(self.title.clone(), self.items.clone(), self.selected).track_scroll(&self.scroll)
    }
}

/// Looks at the text before the cursor. `None` when nothing starts there.
pub fn suggest(channel: Key, text: &str, cursor: usize, cx: &App) -> Option<Suggestions> {
    if let Some(typed) = text.strip_prefix('/').filter(|t| cursor > 0 && !t.contains('\n')) {
        return commands(channel, typed, text.len(), cx);
    }
    let query = query_at(text, cursor)?;
    let lang = cx.lang();
    let mut found = Suggestions::new(query.range.clone(), SharedString::default());
    match query.kind {
        QueryKind::Mention => {
            found.title = cx.t(t::PEOPLE);
            let silent = query.range.start == 0 && "silent".starts_with(&query.text.to_lowercase());
            cx.core().read(|s| {
                for c in s.complete(channel, &query, SHOWN) {
                    let known = match c.id {
                        Some(id) if c.wire.starts_with("<@&") => lookup::role(s, channel, id),
                        Some(id) => lookup::person(s, channel, id),
                        None => None,
                    };
                    let item = known.map(|k| k.item()).unwrap_or_else(|| {
                        let detail = if c.label == "@here" { t::HERE } else { t::EVERYONE };
                        let icon = CompletionIcon::Glyph(Glyph::Members);
                        CompletionItem::new(icon, c.label.clone(), Some(detail.get(lang).into()))
                    });
                    let label = c.label.clone();
                    found.push(item, Insert::Word(label, Some(c.wire).filter(|w| w.starts_with('<'))));
                }
            });
            if silent {
                let icon = CompletionIcon::Glyph(Glyph::BellOff);
                let item = CompletionItem::new(icon, "@silent", Some(cx.t(t::SILENT)));
                found.push(item, Insert::Word("@silent".into(), None));
            }
            // Large guilds are only known in part.
            found.people = Some(query.text).filter(|q| !q.is_empty() && found.items.len() < SHOWN);
        }
        QueryKind::Channel => {
            found.title = cx.t(t::CHANNELS);
            let channels = cx.core().read(|s| lookup::find(s, channel, &Kind::Channel(Vec::new()), &query.text, SHOWN));
            for c in channels {
                let label = format!("#{}", c.name);
                found.push(c.item(), Insert::Word(label, Some(c.wire)));
            }
        }
        QueryKind::Emoji => {
            found.title = t::emoji(lang, format!(":{}", query.text)).into();
            let mut locked = Vec::new();
            cx.core().read(|s| {
                for c in s.complete(channel, &query, SHOWN / 2) {
                    let Some(emoji) = &c.emoji else { continue };
                    // Letters in the right order are too little to come before the usual ones.
                    if !c.label.to_lowercase().contains(&query.text.to_lowercase()) {
                        continue;
                    }
                    let icon = emoji.id.map(|id| images::emoji(s, channel.instance, id, emoji.animated, 24.0));
                    let Some(icon) = icon else { continue };
                    let detail = match c.locked {
                        Some(why) => Some(crate::popups::emoji::reason(why, lang)),
                        None => c.detail.map(Into::into),
                    };
                    let mut item = CompletionItem::new(CompletionIcon::Image(icon), c.label.clone(), detail);
                    item.locked = c.locked.is_some();
                    let insert = Insert::Word(c.label, Some(c.wire));
                    if item.locked { locked.push((item, insert)) } else { found.push(item, insert) }
                }
            });
            let left = SHOWN - found.items.len() - locked.len();
            let tone = crate::interface::read(cx.core()).skin_tone;
            for emoji in emoji::search(&query.text, lang, left) {
                let glyph = emoji.with_tone(tone);
                let item = CompletionItem::new(
                    CompletionIcon::Emoji(glyph.clone().into()),
                    format!(":{}:", emoji.shortcode()),
                    Some(emoji.name(lang).into()),
                );
                found.push(item, Insert::Word(glyph, None));
            }
            locked.into_iter().for_each(|(item, insert)| found.push(item, insert));
        }
        QueryKind::Command => return None,
    }
    (!found.items.is_empty() || found.people.is_some()).then_some(found)
}

/// Commands by application, then what this one does by itself.
fn commands(channel: Key, typed: &str, end: usize, cx: &App) -> Option<Suggestions> {
    let lang = cx.lang();
    let mut found = Suggestions::new(0..end, cx.t(t::COMMANDS));
    let (allowed, guild) = cx.core().read(|s| {
        let can = s.permissions(channel);
        let named = can.contains(Permissions::CHANGE_NICKNAME) && s.guild_of(channel).is_some();
        (can.contains(Permissions::USE_APPLICATION_COMMANDS), named)
    });
    if allowed {
        let index = cx.core().known_commands(channel);
        found.commands = index.is_none();
        let mut former = None;
        let known = index.iter().flat_map(slash::all).filter(|s| slash::matches(&s.name, typed));
        for command in known.take(COMMANDS) {
            let id = command.command().application_id;
            let icon = CompletionIcon::Glyph(Glyph::Terminal);
            let detail = Some(command.description.clone()).filter(|d| !d.is_empty()).map(Into::into);
            let mut item = CompletionItem::new(icon, format!("/{}", command.name), detail);
            item.section = (former != Some(id)).then(|| command.application());
            former = Some(id);
            found.push(item, Insert::Command(command));
        }
    }
    let installed = crate::plugins::commands(cx).into_iter().filter(|(_, c)| slash::matches(&c.name, typed));
    let mut former = None;
    for (extension, command) in installed {
        let icon = CompletionIcon::Glyph(Glyph::Extension);
        let detail = command.description.get(crate::plugins::code(lang)).to_owned();
        let mut item = CompletionItem::new(icon, format!("/{}", command.name), Some(detail.into()));
        item.section = (former.as_ref() != Some(&extension)).then(|| extension.clone());
        former = Some(extension);
        found.push(item, Insert::Word(format!("/{}", command.name), None));
    }
    let own = BUILT_IN.iter().filter(|b| slash::matches(b.name, typed) && (guild || !b.guild_only));
    for (i, command) in own.enumerate() {
        let icon = CompletionIcon::Glyph(Glyph::Terminal);
        let mut item =
            CompletionItem::new(icon, format!("/{}", command.name), Some(command.description.get(lang).into()));
        item.section = (i == 0).then(|| "TurboCord".into());
        let text = if command.name == "silent" { "@silent".to_owned() } else { format!("/{}", command.name) };
        found.push(item, Insert::Word(text, None));
    }
    (!found.items.is_empty() || found.commands).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_locked_cannot_be_chosen() {
        let list = |locked: &[bool]| {
            let mut found = Suggestions::new(0..4, "Emoji".into());
            for (i, locked) in locked.iter().enumerate() {
                let name = format!(":{i}:");
                let mut item = CompletionItem::new(CompletionIcon::Glyph(Glyph::Emoji), name.clone(), None);
                item.locked = *locked;
                found.push(item, Insert::Word(name, None));
            }
            found
        };
        let word = |chosen: Option<Insert>| chosen.map(|i| if let Insert::Word(word, _) = i { word } else { panic!() });
        let mut found = list(&[false, false, true]);
        found.move_by(-1);
        assert_eq!(word(found.chosen(None)).as_deref(), Some(":1:"), "arrows go round the others");
        found.move_by(1);
        assert_eq!(word(found.chosen(None)).as_deref(), Some(":0:"));
        assert!(found.chosen(Some(2)).is_none());
        let mut nothing = list(&[true]);
        nothing.move_by(1);
        assert!(nothing.chosen(None).is_none(), "Enter then sends the message");
    }
}
