//! What a pane leaves for the next one that shows the same conversation: tabs move
//! from one to another, and close.

use super::{rows::RowKey, uploads::Pending};
use gpui_kit::Pixels;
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
}

/// Shared by the panes of the window.
#[derive(Clone, Default)]
pub struct Desk(Rc<RefCell<Kept>>);

impl Desk {
    pub fn park(&self, channel: Key, reply: Option<Snowflake>, files: Vec<Pending>) {
        if reply.is_some() || !files.is_empty() {
            self.0.borrow_mut().parked.push(Parked { channel, reply, files });
        }
    }

    pub fn unpark(&self, channel: Key) -> Option<Parked> {
        let parked = &mut self.0.borrow_mut().parked;
        parked.iter().position(|p| p.channel == channel).map(|i| parked.remove(i))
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
}
