//! The pictures the viewer goes through: a run of those of a conversation, which grows
//! at both ends as one gets there.

use crate::chat::{Medium, Origin, author, contents, written_at};
use gpui_kit::SharedString;
use std::{collections::VecDeque, rc::Rc};
use turbocord_core::{
    Key, Snowflake, State,
    client::{SearchQuery, SearchResults},
};
use turbocord_model::{Message, MessageKind};

#[derive(Clone, PartialEq, Debug)]
pub struct Shot {
    pub medium: Medium,
    /// A spoiler nobody asked to see yet.
    pub hidden: bool,
    /// Absent for a picture that is not in a message.
    pub sent: Option<Rc<Sent>>,
}

#[derive(PartialEq, Debug)]
pub struct Sent {
    pub message: Snowflake,
    pub author: SharedString,
    /// In Unix milliseconds.
    pub at: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Older,
    Newer,
}

/// What follows the last picture known on a side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    End,
    /// Nothing is known past this message.
    After(Snowflake),
}

#[derive(PartialEq, Eq, Debug)]
pub enum Step {
    Done,
    /// More has to be asked on that side first.
    Ask(Side),
    Nothing,
}

/// Oldest first.
pub struct Album {
    shots: VecDeque<Shot>,
    index: usize,
    older: Edge,
    newer: Edge,
}

/// Kept at once. Past that, the far end is forgotten, and asked again on the way back.
const MAX: usize = 500;
/// Pictures left on a side when more are asked, for the next step not to wait.
const AHEAD: usize = 2;

impl Album {
    /// These pictures and nothing else.
    pub fn alone(pictures: Vec<Medium>, index: usize) -> Self {
        let mut shots: VecDeque<_> = pictures.into_iter().map(|m| shot(m, None)).collect();
        if let Some(shot) = shots.get_mut(index) {
            shot.hidden = false;
        }
        Self { shots, index, older: Edge::End, newer: Edge::End }
    }

    /// Those of the conversation in memory, or of the message alone when it is not there.
    pub fn around(state: &State, origin: &Origin, pictures: Vec<Medium>, index: usize) -> Self {
        if let Some(mut album) = pictures.get(index).and_then(|opened| Self::in_memory(state, origin, opened)) {
            album.reveal();
            return album;
        }
        let edge = Edge::After(origin.message);
        let mut album = Self { older: edge, newer: edge, ..Self::alone(pictures, index) };
        let sent = Rc::new(Sent {
            message: origin.message,
            author: state.display_name(origin.channel, &origin.by).to_owned().into(),
            at: origin.message.timestamp_ms(),
        });
        album.shots.iter_mut().for_each(|s| s.sent = Some(sent.clone()));
        album
    }

    fn in_memory(state: &State, origin: &Origin, opened: &Medium) -> Option<Self> {
        let window = state.messages(origin.channel)?;
        window.get(origin.message)?;
        let shots: VecDeque<_> = window.iter().flat_map(|i| shots(state, origin.channel, &i.message)).collect();
        let index = shots.iter().position(|s| s.is(origin.message) && s.medium == *opened)?;
        let edge = |more: bool, last: Option<Snowflake>| last.filter(|_| more).map_or(Edge::End, Edge::After);
        let (older, newer) = (edge(window.has_older, window.oldest()), edge(!window.is_live(), window.newest()));
        Some(Self { shots, index, older, newer })
    }

    pub fn current(&self) -> Option<&Shot> {
        self.shots.get(self.index)
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn len(&self) -> usize {
        self.shots.len()
    }

    pub fn get(&self, index: usize) -> Option<&Shot> {
        self.shots.get(index)
    }

    /// Of the current one, whose neighbours are kept ready.
    pub fn neighbours(&self) -> impl Iterator<Item = (usize, &Shot)> {
        let around = [self.index.checked_sub(1), Some(self.index + 1)];
        around.into_iter().flatten().filter_map(|i| Some((i, self.shots.get(i)?)))
    }

    pub fn reveal(&mut self) {
        if let Some(shot) = self.shots.get_mut(self.index) {
            shot.hidden = false;
        }
    }

    pub fn go(&mut self, index: usize) {
        self.index = index.min(self.shots.len().saturating_sub(1));
    }

    /// What there is on a side: `false` once it is the last one.
    pub fn has(&self, side: Side) -> bool {
        self.left(side) > 0 || self.edge(side) != Edge::End
    }

    /// Pictures known on a side of the current one.
    fn left(&self, side: Side) -> usize {
        match side {
            Side::Older => self.index,
            Side::Newer => self.shots.len().saturating_sub(self.index + 1),
        }
    }

    pub fn edge(&self, side: Side) -> Edge {
        match side {
            Side::Older => self.older,
            Side::Newer => self.newer,
        }
    }

    pub fn step(&mut self, side: Side) -> Step {
        match (self.left(side), self.edge(side)) {
            (0, Edge::End) => return Step::Nothing,
            (0, Edge::After(_)) => return Step::Ask(side),
            _ => {}
        }
        match side {
            Side::Older => self.index -= 1,
            Side::Newer => self.index += 1,
        }
        Step::Done
    }

    /// Whether one is getting close to what is not known yet.
    pub fn nears(&self, side: Side) -> bool {
        self.left(side) < AHEAD && self.edge(side) != Edge::End
    }

    /// From the most recent picture, the first: older ones that arrive change nothing.
    /// The last value says that there may be more.
    pub fn place(&self) -> (usize, usize, bool) {
        let more = self.older != Edge::End || self.newer != Edge::End;
        (self.shots.len() - self.index.min(self.shots.len()), self.shots.len(), more)
    }

    /// What was found past an end.
    pub fn add(&mut self, side: Side, found: Vec<Shot>, edge: Edge) {
        match side {
            Side::Older => {
                self.index += found.len();
                found.into_iter().rev().for_each(|s| self.shots.push_front(s));
                self.older = edge;
            }
            Side::Newer => {
                self.shots.extend(found);
                self.newer = edge;
            }
        }
        self.trim(side);
    }

    /// The pictures of a message stay or go together: what is asked again starts at a message.
    fn trim(&mut self, grown: Side) {
        while self.shots.len() > MAX {
            let far = if grown == Side::Older { self.shots.back() } else { self.shots.front() };
            let Some(message) = far.and_then(|s| s.sent.as_ref()).map(|s| s.message) else { return };
            let gone = self.shots.iter().filter(|s| s.is(message)).count();
            if self.shots.len() == gone || self.current().is_some_and(|s| s.is(message)) {
                return;
            }
            self.shots.retain(|s| !s.is(message));
            let outermost = |s: Option<&Shot>| s.and_then(|s| Some(Edge::After(s.sent.as_ref()?.message)));
            if grown == Side::Older {
                self.newer = outermost(self.shots.back()).unwrap_or(self.newer);
            } else {
                self.index -= gone;
                self.older = outermost(self.shots.front()).unwrap_or(self.older);
            }
        }
    }

    /// Adds what arrived since the end of the conversation was reached.
    pub fn catch_up(&mut self, state: &State, channel: Key) {
        let Some(window) = state.messages(channel).filter(|w| w.is_live() && self.newer == Edge::End) else { return };
        let last = self.shots.back().and_then(|s| s.sent.as_ref()).map(|s| s.message);
        let new = window.iter().filter(|i| Some(i.message.id) > last && !i.is_pending());
        let found = new.flat_map(|i| shots(state, channel, &i.message)).collect();
        self.add(Side::Newer, found, Edge::End);
    }
}

impl Shot {
    fn is(&self, message: Snowflake) -> bool {
        self.sent.as_ref().is_some_and(|s| s.message == message)
    }
}

fn shot(medium: Medium, sent: Option<Rc<Sent>>) -> Shot {
    Shot { hidden: medium.item.spoiler, medium, sent }
}

/// The pictures of a message, none for someone blocked or ignored.
fn shots(state: &State, channel: Key, message: &Message) -> Vec<Shot> {
    let Some(instance) = state.instance(channel.instance).filter(|i| !i.is_silenced(message.author.id)) else {
        return Vec::new();
    };
    let empty = message.attachments.is_empty() && message.embeds.is_empty() && message.components.is_empty();
    // Most messages: their text need not be read.
    if empty && message.message_snapshots.is_empty() && message.kind != MessageKind::ThreadStarterMessage {
        return Vec::new();
    }
    let (content, forwarded) = contents(instance, message, &state.settings.chat);
    let pictures: Vec<_> = std::iter::once(content).chain(forwarded).flat_map(|c| c.pictures()).collect();
    if pictures.is_empty() {
        return Vec::new();
    }
    let sent = sent(state, channel, message);
    pictures.into_iter().map(|m| shot(m, Some(sent.clone()))).collect()
}

fn sent(state: &State, channel: Key, message: &Message) -> Rc<Sent> {
    let author = author(state, channel, message, 0.0).name;
    Rc::new(Sent { message: message.id, author, at: written_at(message) })
}

/// The messages with pictures that follow an end of the album.
pub fn query(state: &State, channel: Key, side: Side, last: Snowflake) -> SearchQuery {
    let older = side == Side::Older;
    SearchQuery {
        channels: vec![channel.id],
        has: vec!["image".into()],
        before: older.then_some(last),
        after: (!older).then_some(last),
        oldest_first: !older,
        // Whoever looks at this conversation already agreed to see it.
        include_nsfw: state.channel(channel).is_some_and(|c| c.nsfw),
        ..SearchQuery::default()
    }
}

/// What such a search gives, and where the next one starts.
pub fn page(state: &State, channel: Key, side: Side, last: Snowflake, found: SearchResults) -> (Vec<Shot>, Edge) {
    let total = found.total as usize;
    let answered = found.messages.len();
    // A server may ignore a filter: nothing comes twice, nor from another conversation.
    let past = |id: Snowflake| if side == Side::Older { id < last } else { id > last };
    let mut messages = found.messages;
    messages.retain(|m| m.channel_id == channel.id && past(m.id));
    messages.sort_unstable_by_key(|m| m.id);
    let outermost = if side == Side::Older { messages.first() } else { messages.last() };
    let edge = match outermost {
        Some(m) if total > answered => Edge::After(m.id),
        _ => Edge::End,
    };
    (messages.iter().flat_map(|m| shots(state, channel, m)).collect(), edge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_ui::content::MediaItem;

    /// A picture in each of these messages.
    fn sent(messages: impl IntoIterator<Item = u64>) -> Vec<Shot> {
        let one = |id: u64| {
            let url = format!("https://c.org/{id}.png");
            let medium = Medium {
                item: MediaItem { spoiler: id.is_multiple_of(5), ..MediaItem::new(url.clone(), None) },
                full: url.clone().into(),
                sharp: url.clone().into(),
                url: url.into(),
                name: "a.png".into(),
            };
            shot(medium, Some(Rc::new(Sent { message: Snowflake(id), author: "Omar".into(), at: id })))
        };
        messages.into_iter().map(one).collect()
    }

    fn album(messages: impl IntoIterator<Item = u64>, older: Edge, newer: Edge) -> Album {
        Album { shots: sent(messages).into(), index: 0, older, newer }
    }

    fn here(album: &Album) -> u64 {
        album.current().unwrap().sent.as_ref().unwrap().message.0
    }

    #[test]
    fn older_pictures_are_asked_when_one_gets_there() {
        let mut album = album([50, 60], Edge::After(Snowflake(40)), Edge::End);
        album.go(1);
        assert_eq!((album.place(), album.step(Side::Newer)), ((1, 2, true), Step::Nothing));
        assert_eq!((album.step(Side::Older), here(&album)), (Step::Done, 50));
        assert!(album.nears(Side::Older) && album.has(Side::Older) && !album.nears(Side::Newer));
        assert_eq!(album.step(Side::Older), Step::Ask(Side::Older));
        // What arrives changes neither the picture shown nor its number.
        album.add(Side::Older, sent([20, 30]), Edge::End);
        assert_eq!((here(&album), album.place()), (50, (2, 4, false)));
        assert_eq!((album.step(Side::Older), here(&album)), (Step::Done, 30));
        assert_eq!((album.step(Side::Older), album.step(Side::Older)), (Step::Done, Step::Nothing));
        assert!(!album.has(Side::Older));
    }

    #[test]
    fn the_far_end_is_forgotten_and_can_be_asked_again() {
        let count = MAX as u64;
        let mut album = album(count..count * 2, Edge::After(Snowflake(count)), Edge::End);
        album.add(Side::Older, sent(count - 25..count), Edge::After(Snowflake(count - 25)));
        assert_eq!((album.len(), here(&album)), (MAX, count));
        assert_eq!(album.edge(Side::Newer), Edge::After(Snowflake(count * 2 - 26)), "the last one kept");
        album.go(MAX - 1);
        album.add(Side::Newer, sent(count * 2 - 25..count * 2), Edge::End);
        assert_eq!((album.len(), here(&album)), (MAX, count * 2 - 26));
        assert_eq!(album.edge(Side::Older), Edge::After(Snowflake(count)));
    }

    #[test]
    fn a_spoiler_stays_hidden_until_it_is_asked_for() {
        let shots = sent([4, 5, 10]);
        let mut alone = Album::alone(shots.into_iter().map(|s| s.medium).collect(), 1);
        assert!(!alone.current().unwrap().hidden, "it was opened from the message, where it was shown");
        alone.go(2);
        assert!(alone.current().unwrap().hidden);
        alone.reveal();
        assert!(!alone.current().unwrap().hidden);
    }
}
