//! Leaves deleted messages on screen, in memory only.

use std::collections::VecDeque;
use turbocord_plugin_sdk::*;

const MAX_VERSIONS: usize = 5;

struct Entry {
    message: Id,
    deleted_at: Option<u64>,
    /// Former texts with the time they were replaced, oldest first.
    versions: Vec<Label>,
}

/// Oldest first, never more than the `max-messages` setting.
#[derive(Default)]
struct DeletedMessages(VecDeque<Entry>);

impl Plugin for DeletedMessages {
    fn on_event(&mut self, event: Event) {
        match event {
            Event::MessageUpdate(edit) => self.remember_edit(edit),
            // It was removed all the same, by choice or for lack of time.
            Event::MessageDelete(removal) => {
                self.0.retain(|e| e.message != removal.message || e.deleted_at.is_some());
            }
            Event::SettingsChanged => {
                if !bool_setting("edit-history") {
                    self.0.retain_mut(|e| {
                        e.versions.clear();
                        e.deleted_at.is_some() || {
                            let _ = decorate(Target::Message(e.message), None);
                            false
                        }
                    });
                }
                self.trim();
                // The badge may be in the former language.
                for entry in &self.0 {
                    let _ = decorate(Target::Message(entry.message), Some(&entry.decoration()));
                }
            }
            _ => {}
        }
    }

    fn on_delete(&mut self, Deletion { message, deleted_at }: Deletion) -> DeleteDecision {
        let former = self.0.iter().position(|e| e.message == message.id).and_then(|i| self.0.remove(i));
        let author = &message.author;
        if author.me && bool_setting("ignore-own") || author.bot && bool_setting("ignore-bots") {
            return DeleteDecision::Remove;
        }
        let versions = former.map(|e| e.versions).unwrap_or_default();
        let entry = Entry { message: message.id, deleted_at: Some(deleted_at), versions };
        let decoration = entry.decoration();
        self.0.push_back(entry);
        self.trim();
        DeleteDecision::Keep(decoration)
    }
}

impl DeletedMessages {
    fn remember_edit(&mut self, MessageEdit { message, previous, edited_at }: MessageEdit) {
        let author = &message.author;
        // Servers also announce an update when a link preview was added.
        let Some(previous) = previous.filter(|p| *p != message.content && !p.is_empty()) else { return };
        if !bool_setting("edit-history")
            || author.me && bool_setting("ignore-own")
            || author.bot && bool_setting("ignore-bots")
        {
            return;
        }
        // Back of the queue: it is now among the most recent.
        let former = self.0.iter().position(|e| e.message == message.id).and_then(|i| self.0.remove(i));
        let mut entry = former.unwrap_or(Entry { message: message.id, deleted_at: None, versions: Vec::new() });
        if entry.versions.len() == MAX_VERSIONS {
            entry.versions.remove(0);
        }
        entry.versions.push(Label::at(previous, edited_at));
        let _ = decorate(Target::Message(entry.message), Some(&entry.decoration()));
        self.0.push_back(entry);
        self.trim();
    }

    fn trim(&mut self) {
        let max = number_setting("max-messages").max(1) as usize;
        let excess = self.0.len().saturating_sub(max);
        for entry in self.0.drain(..excess) {
            let _ = match entry.deleted_at {
                Some(_) => forget_message(entry.message),
                None => decorate(Target::Message(entry.message), None),
            };
        }
    }
}

impl Entry {
    fn decoration(&self) -> Decoration {
        Decoration {
            color: if self.deleted_at.is_some() { Color::Error } else { Color::Neutral },
            badge: self.deleted_at.map(|at| Label::at(tr("Supprimé à", "Deleted at"), at)),
            lines: self.versions.clone(),
            ..Decoration::default()
        }
    }
}

export_plugin!(DeletedMessages);
