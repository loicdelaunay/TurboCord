//! What a pane leaves for the next one that shows the same conversation: tabs move
//! from one to another, and close.

use super::{
    recorder::Recording,
    rows::RowKey,
    uploads::{MAX_FILES, Pending},
};
use gpui_kit::{Entity, Pixels};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use turbocord_core::{Key, PaneId, Snowflake};

/// Channels whose scroll is remembered.
const MAX_POSITIONS: usize = 20;

/// What was being prepared in a channel that is no longer on screen.
pub struct Parked {
    channel: Key,
    pub reply: Option<Snowflake>,
    pub files: Vec<Pending>,
}

#[derive(Default)]
struct Kept {
    parked: Vec<Parked>,
    /// The row on top and how far it is scrolled, by channel.
    positions: Vec<(Key, RowKey, Pixels)>,
    /// What is in the field of each pane. A channel has a single draft, and may be
    /// open twice.
    written: HashMap<PaneId, (Key, String)>,
    /// The panes in the order they were last used, scrolled ones included.
    used: Vec<PaneId>,
    leaving: HashMap<Key, Leaving>,
    /// Voice messages that were not sent yet.
    recordings: HashMap<Key, Entity<Recording>>,
}

/// A long text on its way, as several messages.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Leaving {
    /// The one being sent, from 1.
    pub place: usize,
    pub count: usize,
    pub stopped: bool,
}

/// Shared by the panes of the window.
#[derive(Clone, Default)]
pub struct Desk(Rc<RefCell<Kept>>);

impl Desk {
    pub fn park(&self, channel: Key, reply: Option<Snowflake>, files: Vec<Pending>) {
        let parked = &mut self.0.borrow_mut().parked;
        match parked.iter_mut().find(|p| p.channel == channel) {
            // Open twice: a second one would come up after the message, from nowhere.
            Some(former) => {
                former.reply = former.reply.or(reply);
                let room = MAX_FILES.saturating_sub(former.files.len());
                former.files.extend(files.into_iter().take(room));
            }
            None if reply.is_some() || !files.is_empty() => parked.push(Parked { channel, reply, files }),
            None => {}
        }
    }

    /// Changes a file that waits there, if it does.
    pub fn with_file<R>(&self, id: u64, f: impl FnOnce(&mut Pending) -> R) -> Option<R> {
        let parked = &mut self.0.borrow_mut().parked;
        parked.iter_mut().flat_map(|p| &mut p.files).find(|file| file.id == id).map(f)
    }

    pub fn unpark(&self, channel: Key) -> Option<Parked> {
        let parked = &mut self.0.borrow_mut().parked;
        parked.iter().position(|p| p.channel == channel).map(|i| parked.remove(i))
    }

    /// A voice message that waits to be sent, with its microphone closed.
    pub fn keep_recording(&self, channel: Key, recording: Entity<Recording>) {
        self.0.borrow_mut().recordings.insert(channel, recording);
    }

    pub fn take_recording(&self, channel: Key) -> Option<Entity<Recording>> {
        self.0.borrow_mut().recordings.remove(&channel)
    }

    pub fn scrolled(&self, channel: Key, row: RowKey, offset: Pixels) {
        let positions = &mut self.0.borrow_mut().positions;
        positions.retain(|(c, ..)| *c != channel);
        positions.push((channel, row, offset));
        let excess = positions.len().saturating_sub(MAX_POSITIONS);
        positions.drain(..excess);
    }

    pub fn position(&self, channel: Key) -> Option<(RowKey, Pixels)> {
        let positions = &mut self.0.borrow_mut().positions;
        let index = positions.iter().position(|(c, ..)| *c == channel)?;
        let (_, row, offset) = positions.remove(index);
        Some((row, offset))
    }

    /// The end of the channel is what comes back.
    pub fn forget_position(&self, channel: Key) {
        self.0.borrow_mut().positions.retain(|(c, ..)| *c != channel);
    }

    /// Takes note of a field, and returns the draft of the channel: this text, or
    /// what is still written in another pane.
    pub fn write(&self, pane: PaneId, channel: Key, text: String) -> String {
        let draft = if text.trim().is_empty() { self.elsewhere(pane, channel) } else { None };
        let draft = draft.unwrap_or_else(|| text.clone());
        self.0.borrow_mut().written.insert(pane, (channel, text));
        draft
    }

    /// The text of a pane for this channel, if it had it on screen.
    pub fn written(&self, pane: PaneId, channel: Key) -> Option<String> {
        self.0.borrow().written.get(&pane).filter(|(c, _)| *c == channel).map(|(_, text)| text.clone())
    }

    /// What another pane has in its field for this channel.
    pub fn elsewhere(&self, pane: PaneId, channel: Key) -> Option<String> {
        let kept = self.0.borrow();
        let mut others = kept.written.iter().filter(|(id, (c, _))| **id != pane && *c == channel);
        others.find(|(_, (_, text))| !text.trim().is_empty()).map(|(_, (_, text))| text.clone())
    }

    /// Nothing else is written there until all have left: they would be mixed.
    pub fn leaving(&self, channel: Key) -> Option<Leaving> {
        self.0.borrow().leaving.get(&channel).copied()
    }

    pub fn starts_leaving(&self, channel: Key, count: usize) {
        self.0.borrow_mut().leaving.insert(channel, Leaving { place: 1, count, stopped: false });
    }

    /// The next one is about to leave. Returns whether it may.
    pub fn leaves(&self, channel: Key, place: usize) -> bool {
        let kept = &mut *self.0.borrow_mut();
        kept.leaving.get_mut(&channel).is_none_or(|l| {
            l.place = place;
            !l.stopped
        })
    }

    pub fn stop_leaving(&self, channel: Key) {
        if let Some(leaving) = self.0.borrow_mut().leaving.get_mut(&channel) {
            leaving.stopped = true;
        }
    }

    pub fn has_left(&self, channel: Key) {
        self.0.borrow_mut().leaving.remove(&channel);
    }

    /// Someone goes to a pane, or scrolls in it.
    pub fn takes(&self, pane: PaneId) {
        let used = &mut self.0.borrow_mut().used;
        if used.last() != Some(&pane) {
            used.retain(|p| *p != pane);
            used.push(pane);
        }
    }

    /// Whether a pane is, of those that show the same thing, the last one used.
    pub fn leads(&self, pane: PaneId, all: &[PaneId]) -> bool {
        let used = &self.0.borrow().used;
        let place = |p: &PaneId| used.iter().position(|u| u == p);
        all.iter().max_by_key(|p| place(p)).is_none_or(|last| *last == pane)
    }

    /// Panes are gone, and accounts, with what was prepared for them.
    pub fn forget(&self, panes: &[PaneId], known: impl Fn(Key) -> bool) {
        let kept = &mut *self.0.borrow_mut();
        kept.used.retain(|p| panes.contains(p));
        kept.written.retain(|p, (c, _)| panes.contains(p) && known(*c));
        kept.parked.retain(|p| known(p.channel));
        kept.positions.retain(|(c, ..)| known(*c));
    }

    /// The field of a pane shows something else.
    pub fn leave(&self, pane: PaneId) {
        self.0.borrow_mut().written.remove(&pane);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_core::InstanceId;

    #[test]
    fn a_channel_open_twice_keeps_what_is_written_in_both() {
        let desk = Desk::default();
        let (left, right, general) = (PaneId(0), PaneId(1), Key::new(InstanceId(1), Snowflake(5)));
        assert_eq!(desk.write(left, general, "hello".into()), "hello");
        assert_eq!(desk.elsewhere(right, general).as_deref(), Some("hello"), "the draft is taken");
        assert_eq!(desk.write(right, general, "bye".into()), "bye");
        // One leaves: the other remains the draft.
        assert_eq!(desk.write(right, general, String::new()), "hello");
        assert_eq!(desk.write(left, general, " ".into()), " ");
        desk.write(right, general, "again".into());
        desk.leave(right);
        assert_eq!((desk.written(right, general), desk.elsewhere(left, general)), (None, None));
        assert_eq!(desk.written(left, Key::new(InstanceId(2), Snowflake(5))), None, "another server");
    }

    #[test]
    fn the_last_pane_used_leads() {
        let desk = Desk::default();
        let [one, two, three] = [PaneId(0), PaneId(1), PaneId(2)];
        assert!(desk.leads(one, &[one]));
        desk.takes(one);
        desk.takes(two);
        desk.takes(three);
        assert!(desk.leads(two, &[one, two]) && !desk.leads(one, &[one, two]));
        desk.takes(one);
        assert!(desk.leads(one, &[one, two]) && !desk.leads(two, &[one, two]));
        desk.forget(&[two, three], |_| true);
        assert!(desk.leads(two, &[one, two]));
    }

    #[test]
    fn nothing_remains_of_a_removed_account() {
        let desk = Desk::default();
        let pane = PaneId(0);
        let [gone, here] = [InstanceId(1), InstanceId(2)].map(|i| Key::new(i, Snowflake(5)));
        for channel in [gone, here] {
            desk.park(channel, Some(Snowflake(1)), Vec::new());
        }
        desk.write(pane, gone, "secret".into());
        desk.forget(&[pane], |c| c.instance == here.instance);
        assert!(desk.unpark(gone).is_none() && desk.unpark(here).is_some());
        assert_eq!(desk.written(pane, gone), None);
    }
}
