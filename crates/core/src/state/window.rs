//! The part of a channel's messages that is in memory: always one contiguous
//! run, so that nothing is ever silently missing between two messages.

use crate::{InstanceId, Key};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use turbocord_client::Page;
use turbocord_model::{Message, MessageFlags, MessagePatch, Snowflake};

/// Messages held per channel.
pub const MAX_MESSAGES: usize = 300;
/// Messages asked at a time.
pub const PAGE: usize = 50;
const MAX_EDITS: usize = 20;

/// A former text of a message.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Edit {
    pub content: String,
    /// When it was replaced, in Unix milliseconds.
    pub until: u64,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Delivery {
    #[default]
    Sent,
    Sending(Transfer),
    Failed(SendFailure),
}

/// Progress of the files of a message, updated without locking the state.
#[derive(Clone, Debug, Default)]
pub struct Transfer(Arc<[AtomicU64; 2]>);

impl PartialEq for Transfer {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl Transfer {
    /// Bytes sent, and their total: 0 without files.
    pub fn get(&self) -> (u64, u64) {
        (self.0[0].load(Ordering::Relaxed), self.0[1].load(Ordering::Relaxed))
    }

    /// Tells whether it moved enough to be worth drawing.
    pub(crate) fn set(&self, sent: u64, total: u64) -> bool {
        let percent = |sent: u64| (sent * 100).checked_div(total).unwrap_or(0);
        self.0[1].store(total, Ordering::Relaxed);
        percent(self.0[0].swap(sent, Ordering::Relaxed)) != percent(sent)
    }
}

/// Why a message did not leave. It can be sent again.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SendFailure {
    Network,
    /// Writing, or attaching files, is not allowed there.
    Forbidden,
    /// The guild makes newcomers wait, or wants an address or a number checked first.
    NotVerified,
    /// This person does not accept private messages from us.
    PrivateMessagesRefused,
    /// Slow mode. In milliseconds.
    TooSoon {
        wait: u64,
    },
    /// The server wants the message to be written from the official client.
    Captcha,
    TooLarge,
    /// A file could not be read.
    File,
    LoggedOut,
    /// Explained by the server, in the language of the account.
    Refused {
        code: u32,
        message: String,
    },
}

/// A message on screen. Shared: as long as someone holds a clone of the `Arc`,
/// a change makes a new one, so comparing pointers tells whether to draw again.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Item {
    pub message: Message,
    /// Kept although it was deleted, at this time.
    pub deleted_at: Option<u64>,
    /// Oldest first.
    pub edits: Vec<Edit>,
    pub delivery: Delivery,
}

impl Item {
    pub fn new(message: Message) -> Arc<Self> {
        Arc::new(Self { message, ..Self::default() })
    }

    pub fn is_pending(&self) -> bool {
        self.delivery != Delivery::Sent
    }

    pub(crate) fn edit(&mut self, patch: MessagePatch, keep: bool, now: u64) {
        if keep && patch.content.as_ref().is_some_and(|c| *c != self.message.content) {
            self.edits.push(Edit { content: std::mem::take(&mut self.message.content), until: now });
            let excess = self.edits.len().saturating_sub(MAX_EDITS);
            self.edits.drain(..excess);
        }
        patch.apply(&mut self.message);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoadFailure {
    Network,
    Forbidden,
    LoggedOut,
    Refused,
}

/// Which side is being loaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Loading {
    pub older: bool,
    pub newer: bool,
    /// The whole window, on opening or jumping.
    pub all: bool,
}

#[derive(Debug, Default)]
pub struct Window {
    /// Sorted by identifier.
    items: VecDeque<Arc<Item>>,
    /// Ours, not acknowledged by the server yet. Always shown last.
    pending: Vec<Arc<Item>>,
    pub has_older: bool,
    /// Whether the window stops before the end of the channel.
    pub has_newer: bool,
    pub loading: Loading,
    pub failure: Option<LoadFailure>,
    /// What was asked when it failed, to ask for it again.
    pub(crate) failed: Option<Page>,
    /// Loaded at least once.
    pub ready: bool,
    /// The last message read when the channel was opened, below which to draw
    /// the "new messages" line.
    pub divider: Option<Snowflake>,
    /// The message to scroll to, after a jump.
    pub target: Option<Snowflake>,
    /// Something may have been missed since the last load.
    pub(super) stale: bool,
    /// The end of the run without a hole, when messages received later may not
    /// follow it. Zero when nothing is known to be in place.
    joined: Option<Snowflake>,
    /// The last message a page of history held.
    listed: Option<Snowflake>,
    /// Something was missed during the load under way: its answer may be older.
    interrupted: bool,
    /// Last message of the channel when it was last found to be ahead.
    pub(super) checked: Option<Snowflake>,
    /// Answers for a former window are ignored.
    pub(crate) epoch: u32,
    /// For evicting the least recently shown window.
    pub(super) used: u64,
    /// Deletions received during a load, which the answer may not know of.
    deleted: Vec<Snowflake>,
}

impl Window {
    /// Oldest first, our unsent messages last.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Arc<Item>> + Clone {
        self.items.iter().chain(&self.pending)
    }

    pub fn len(&self) -> usize {
        self.items.len() + self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Oldest first.
    pub fn item(&self, index: usize) -> Option<&Arc<Item>> {
        self.items.get(index).or_else(|| self.pending.get(index.checked_sub(self.items.len())?))
    }

    pub fn index_of(&self, id: Snowflake) -> Option<usize> {
        self.items.binary_search_by_key(&id, |i| i.message.id).ok()
    }

    pub fn get(&self, id: Snowflake) -> Option<&Arc<Item>> {
        self.index_of(id).map(|i| &self.items[i]).or_else(|| self.pending.iter().find(|i| i.message.id == id))
    }

    pub fn oldest(&self) -> Option<Snowflake> {
        self.items.front().map(|i| i.message.id)
    }

    /// The newest message the server knows of. Those only visible here are dated by
    /// the clock of this computer: they would hide that something was missed.
    pub fn newest(&self) -> Option<Snowflake> {
        let known = |i: &&Arc<Item>| !i.message.flags.contains(MessageFlags::EPHEMERAL);
        self.items.iter().rfind(known).map(|i| i.message.id)
    }

    /// The end of what is in memory, whoever knows of it.
    pub(crate) fn end_id(&self) -> Option<Snowflake> {
        self.items.back().map(|i| i.message.id)
    }

    /// Follows the channel as messages arrive.
    pub fn is_live(&self) -> bool {
        self.ready && !self.has_newer
    }

    /// Messages may have been missed after the last one: those received from now
    /// on do not follow it, until the window is loaded again.
    ///
    /// Ours at the end, `me` being us, may not follow the others either: they come with
    /// the answer to sending them, before the events of what precedes them.
    pub(super) fn lose_track(&mut self, me: Snowflake) {
        self.stale = true;
        self.interrupted = self.loading.all;
        let sure = |i: &&Arc<Item>| {
            let m = &i.message;
            (m.author.id != me || Some(m.id) <= self.listed) && !m.flags.contains(MessageFlags::EPHEMERAL)
        };
        let end = self.items.iter().rfind(sure).map(|i| i.message.id).unwrap_or_default();
        self.joined.get_or_insert(end);
    }

    fn mark_joined(&mut self) {
        let newest = self.newest().unwrap_or_default();
        self.joined.get_or_insert(newest);
    }

    /// The window stops before the end of the channel from now on. What follows
    /// a hole leaves with the rest: it all comes back by scrolling.
    pub(super) fn stop_short(&mut self) {
        self.has_newer = true;
        if let Some(joined) = self.joined.take() {
            self.items.retain(|i| i.message.id <= joined);
        }
    }

    /// Whether the channel went further than what was received, `last` being its
    /// last message.
    pub(super) fn is_behind(&self, last: Option<Snowflake>) -> bool {
        !self.has_newer && last > self.newest() && last > self.checked
    }

    pub(super) fn is_unsent(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn get_mut(&mut self, id: Snowflake) -> Option<&mut Item> {
        let index = self.index_of(id)?;
        Some(Arc::make_mut(&mut self.items[index]))
    }

    fn insert(&mut self, item: Arc<Item>) -> bool {
        match self.items.binary_search_by_key(&item.message.id, |i| i.message.id) {
            Ok(_) => false,
            Err(at) => {
                self.items.insert(at, item);
                true
            }
        }
    }

    /// Adds a message just written. `anchored` when the user reads something
    /// older, which must not leave the window.
    pub(super) fn push(&mut self, item: Arc<Item>, anchored: bool) -> bool {
        if let Some(nonce) = &item.message.nonce {
            self.pending.retain(|p| p.message.nonce.as_ref() != Some(nonce));
        }
        if self.has_newer && !self.loading.all {
            return false;
        }
        if self.index_of(item.message.id).is_some() {
            return false;
        }
        if self.has_older && self.oldest().is_some_and(|oldest| item.message.id < oldest) {
            // The gateway was behind the answer that filled the window.
            return false;
        }
        if anchored && self.items.len() >= MAX_MESSAGES {
            self.stop_short();
            // Ours may be there already: they come before the events of what precedes them.
            self.items.retain(|i| i.message.id < item.message.id);
            if self.loading.all {
                // The answer under way may not know of this one, which the next ones follow.
                self.interrupted = true;
                self.mark_joined();
            }
            return false;
        }
        let added = self.insert(item);
        self.trim_oldest();
        added
    }

    fn trim_oldest(&mut self) {
        while self.items.len() > MAX_MESSAGES {
            self.items.pop_front();
            self.has_older = true;
            if self.loading.older {
                self.abandon();
            }
        }
    }

    /// Ignores the answers under way: they follow a message that just left.
    fn abandon(&mut self) {
        self.epoch += 1;
        self.loading.older = false;
        self.loading.newer = false;
    }

    /// Starts loading; `None` when it is already under way or pointless.
    pub(crate) fn begin(&mut self, page: Page) -> Option<u32> {
        let whole = matches!(page, Page::Latest | Page::Around(_));
        if self.loading.all && !whole {
            return None;
        }
        let slot = match page {
            // From the ends as they are now: the window may have moved since they were read.
            Page::Before(id) if !self.has_older || self.oldest() != Some(id) => return None,
            Page::After(id) if !self.has_newer || self.newest() != Some(id) => return None,
            Page::Before(_) => &mut self.loading.older,
            Page::After(_) => &mut self.loading.newer,
            Page::Latest | Page::Around(_) => &mut self.loading.all,
        };
        let jump = matches!(page, Page::Around(_));
        // A new jump replaces the one under way.
        if *slot && !jump {
            return None;
        }
        *slot = true;
        if whole {
            self.loading.older = false;
            self.loading.newer = false;
            self.epoch += 1;
            self.interrupted = false;
            if self.has_newer {
                // Messages arriving meanwhile are kept for the answer, far from these.
                self.mark_joined();
            }
        }
        self.failure = None;
        self.failed = None;
        Some(self.epoch)
    }

    pub(super) fn fail(&mut self, page: Page, failure: LoadFailure) {
        self.end(page);
        self.failure = Some(failure);
        self.failed = Some(page);
        if self.has_newer {
            self.stop_short();
        }
    }

    /// What to ask for again after a failure.
    pub(crate) fn to_retry(&self) -> Page {
        match self.failed {
            Some(Page::Before(_)) => self.oldest().map_or(Page::Latest, Page::Before),
            Some(Page::After(_)) => self.newest().map_or(Page::Latest, Page::After),
            page => page.unwrap_or(Page::Latest),
        }
    }

    fn end(&mut self, page: Page) {
        match page {
            Page::Before(_) => self.loading.older = false,
            Page::After(_) => self.loading.newer = false,
            _ => self.loading = Loading::default(),
        }
    }

    /// Adds an answer of the server, `page` being what was asked. Returns the
    /// messages it no longer has, although they were here.
    pub(super) fn merge(&mut self, page: Page, messages: Vec<Message>) -> Vec<Snowflake> {
        self.end(page);
        // What was there when the server answered, deleted since or not: it tells how far
        // the page goes.
        let count = messages.len();
        let (first, last) = (messages.iter().map(|m| m.id).min(), messages.iter().map(|m| m.id).max());
        let around = |target| {
            let older = messages.iter().filter(|m| m.id < target).count();
            let newer = messages.iter().filter(|m| m.id > target).count();
            (older >= PAGE / 2 - 1, newer >= PAGE / 2 - 1)
        };
        let (more_older, more_newer) = if let Page::Around(target) = page { around(target) } else { (false, false) };
        self.listed = self.listed.max(last);
        let deleted = std::mem::take(&mut self.deleted);
        let mut incoming: Vec<_> = messages.into_iter().filter(|m| !deleted.contains(&m.id)).collect();
        incoming.sort_by_key(|m| m.id);
        let mut missing = Vec::new();
        let joined = match page {
            Page::Latest | Page::Around(_) => self.joined.take(),
            Page::Before(_) | Page::After(_) => None,
        };
        let interrupted = std::mem::take(&mut self.interrupted);
        match page {
            Page::Latest => {
                self.stale = interrupted;
                let full = count >= PAGE;
                let known_end = joined.or_else(|| self.newest());
                let overlaps = self.ready && !self.has_newer && (!full || (first.is_some() && first <= known_end));
                if overlaps {
                    // Within what the server just listed, it is right about what exists.
                    let known: Vec<_> = incoming.iter().map(|m| m.id).collect();
                    // When it lists nothing, what came since the load began is not concerned.
                    let last = last.or(joined);
                    let listed =
                        |id: Snowflake| (!full || first.is_some_and(|f| id >= f)) && last.is_none_or(|last| id <= last);
                    let known_there =
                        |i: &Item| i.deleted_at.is_none() && !i.message.flags.contains(MessageFlags::EPHEMERAL);
                    let gone = |i: &&Arc<Item>| known_there(i) && listed(i.message.id);
                    let ids = self.items.iter().filter(gone).map(|i| i.message.id);
                    missing.extend(ids.filter(|id| known.binary_search(id).is_err()));
                } else {
                    self.keep_after(last);
                    self.has_older = full;
                    self.target = None;
                }
                self.has_newer = false;
                if !full {
                    self.has_older = false;
                }
                self.joined = interrupted.then(|| last.max(joined).unwrap_or_default());
            }
            Page::Around(target) => {
                self.stale = false;
                (self.has_older, self.has_newer) = (more_older, more_newer);
                if self.has_newer {
                    self.items.clear();
                } else {
                    self.keep_after(last);
                    self.stale = interrupted;
                    self.joined = interrupted.then(|| last.unwrap_or_default());
                }
                self.target = Some(target);
            }
            Page::Before(_) => self.has_older = count >= PAGE,
            Page::After(_) => self.has_newer = count >= PAGE,
        }
        self.ready = true;
        for message in incoming {
            match self.get_mut(message.id) {
                // The former texts and the mark of deletion are only known here.
                Some(item) => item.message = message,
                None => _ = self.insert(Item::new(message)),
            }
        }
        if matches!(page, Page::Before(_)) {
            if self.items.len() > MAX_MESSAGES {
                self.items.truncate(MAX_MESSAGES);
                self.stop_short();
                if self.loading.newer {
                    self.abandon();
                }
            }
        } else {
            self.trim_oldest();
        }
        missing
    }

    /// Ends a load in a channel whose history may not be read: what arrived live
    /// is all there will be, and nothing says that it was deleted.
    pub(super) fn without_history(&mut self) {
        self.loading = Loading::default();
        self.ready = true;
        self.has_older = false;
        self.has_newer = false;
        self.stale = false;
        self.interrupted = false;
        self.joined = None;
        self.deleted.clear();
    }

    /// Messages received while waiting for an answer follow what it contains.
    fn keep_after(&mut self, last: Option<Snowflake>) {
        self.items.retain(|i| i.message.id > last.unwrap_or_default());
    }

    pub(super) fn remove(&mut self, id: Snowflake) -> bool {
        if self.loading != Loading::default() {
            self.deleted.push(id);
        }
        let Some(index) = self.index_of(id) else { return false };
        if self.newest() == Some(id) {
            // Still the last one of the channel as far as it is told, and we had it.
            self.checked = self.checked.max(Some(id));
        }
        self.items.remove(index).is_some()
    }

    /// Puts deleted messages back where they were, if that is within the window.
    pub(super) fn restore(&mut self, ghosts: impl Iterator<Item = Arc<Item>>) {
        for ghost in ghosts {
            let id = ghost.message.id;
            let after = !self.has_older || self.oldest().is_some_and(|oldest| id > oldest);
            let before = !self.has_newer || self.end_id().is_some_and(|end| id < end);
            if after && before {
                match self.index_of(id) {
                    Some(index) => self.items[index] = ghost,
                    None => _ = self.insert(ghost),
                }
            }
        }
    }

    // ---- Unsent messages ----

    pub(super) fn add_pending(&mut self, item: Item) {
        self.pending.push(Arc::new(item));
    }

    pub(super) fn set_delivery(&mut self, nonce: &str, delivery: Delivery) -> bool {
        let Some(item) = self.pending.iter_mut().find(|i| i.message.nonce.as_deref() == Some(nonce)) else {
            return false;
        };
        Arc::make_mut(item).delivery = delivery;
        true
    }

    pub(super) fn drop_pending(&mut self, nonce: &str) -> bool {
        let before = self.pending.len();
        self.pending.retain(|i| i.message.nonce.as_deref() != Some(nonce));
        self.pending.len() != before
    }
}

/// Deleted messages kept on screen, for every channel, up to a number of them.
#[derive(Debug, Default)]
pub(super) struct Ghosts {
    channels: HashMap<Key, BTreeMap<Snowflake, Arc<Item>>>,
    /// Oldest deletion first.
    order: VecDeque<(Key, Snowflake)>,
}

impl Ghosts {
    /// Returns the one that had to leave to make room, when there were `most` already.
    pub fn add(&mut self, channel: Key, item: Arc<Item>, most: usize) -> Option<(Key, Snowflake)> {
        let id = item.message.id;
        if self.channels.entry(channel).or_default().insert(id, item).is_none() {
            self.order.push_back((channel, id));
        }
        let evicted = (self.order.len() > most.max(1)).then(|| self.order.front().copied()).flatten()?;
        self.remove(evicted.0, evicted.1);
        Some(evicted)
    }

    pub fn remove(&mut self, channel: Key, id: Snowflake) -> bool {
        let Some(list) = self.channels.get_mut(&channel) else { return false };
        let found = list.remove(&id).is_some();
        if list.is_empty() {
            self.channels.remove(&channel);
        }
        if found {
            self.order.retain(|o| *o != (channel, id));
        }
        found
    }

    pub fn all(&self) -> impl Iterator<Item = (Key, Snowflake)> {
        self.order.iter().copied()
    }

    pub fn of(&self, channel: Key) -> impl Iterator<Item = Arc<Item>> {
        self.channels.get(&channel).into_iter().flat_map(|list| list.values().cloned())
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn forget_instance(&mut self, instance: InstanceId) {
        self.channels.retain(|k, _| k.instance != instance);
        self.order.retain(|(k, _)| k.instance != instance);
    }
}

/// The last messages received anywhere, so that a deletion in a channel that is
/// not open can still be told about.
#[derive(Debug, Default)]
pub(super) struct Recent {
    order: VecDeque<(Key, Arc<Item>)>,
}

pub const MAX_RECENT: usize = 1000;

impl Recent {
    pub fn add(&mut self, channel: Key, item: Arc<Item>) {
        if self.order.len() == MAX_RECENT {
            self.order.pop_front();
        }
        self.order.push_back((channel, item));
    }

    pub fn forget_edits(&mut self) {
        for (_, item) in self.order.iter_mut().filter(|(_, item)| !item.edits.is_empty()) {
            Arc::make_mut(item).edits.clear();
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (Key, &Arc<Item>)> {
        self.order.iter().map(|(channel, item)| (*channel, item))
    }

    fn index(&self, channel: Key, id: Snowflake) -> Option<usize> {
        self.order.iter().rposition(|(k, i)| *k == channel && i.message.id == id)
    }

    pub fn get(&self, channel: Key, id: Snowflake) -> Option<&Arc<Item>> {
        self.index(channel, id).map(|i| &self.order[i].1)
    }

    pub fn get_mut(&mut self, channel: Key, id: Snowflake) -> Option<&mut Item> {
        self.index(channel, id).map(|i| Arc::make_mut(&mut self.order[i].1))
    }

    pub fn remove(&mut self, channel: Key, id: Snowflake) {
        if let Some(index) = self.index(channel, id) {
            self.order.remove(index);
        }
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn forget_instance(&mut self, instance: InstanceId) {
        self.order.retain(|(k, _)| k.instance != instance);
    }
}
