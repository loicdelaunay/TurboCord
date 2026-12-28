//! Tabs, each with the history of a browser's.

use crate::Key;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const MAX_HISTORY: usize = 50;
const MAX_CLOSED: usize = 25;
const MAX_TABS: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabId(pub u64);

/// What a tab shows.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Location {
    /// Friends and private conversations.
    #[default]
    Friends,
    /// A channel, thread, forum or private conversation.
    Channel(Key),
    /// A guild without any channel to show.
    Guild(Key),
    /// A page of the settings, named by the interface.
    Settings(String),
    /// Any other page of the interface: plugins, search results, instances.
    Page(String),
}

impl Location {
    pub fn channel(&self) -> Option<Key> {
        if let Self::Channel(key) = self { Some(*key) } else { None }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Tab {
    pub id: TabId,
    pub location: Location,
    /// Last known name of the location, for the time before its instance answers.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    back: Vec<Location>,
    #[serde(default)]
    forward: Vec<Location>,
}

impl Tab {
    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }
    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

/// Never empty. Pinned tabs come first.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(from = "Raw")]
pub struct Tabs {
    list: Vec<Tab>,
    active: usize,
    closed: VecDeque<Tab>,
    #[serde(skip_serializing)]
    next: u64,
}

#[derive(Deserialize)]
struct Raw {
    list: Vec<Tab>,
    active: usize,
    #[serde(default)]
    closed: VecDeque<Tab>,
}

impl From<Raw> for Tabs {
    fn from(raw: Raw) -> Self {
        if raw.list.is_empty() {
            return Self::default();
        }
        // Rebuilt rather than trusted: identifiers must be unique.
        let Raw { mut list, active, closed } = raw;
        let active = active.min(list.len() - 1);
        list.iter_mut().zip(0..).for_each(|(tab, id)| tab.id = TabId(id));
        let current = list[active].id;
        list.sort_by_key(|t| !t.pinned);
        let active = list.iter().position(|t| t.id == current).unwrap_or(0);
        let next = list.len() as u64;
        Self { list, active, closed, next }
    }
}

impl Default for Tabs {
    fn default() -> Self {
        let mut tabs = Self { list: Vec::new(), active: 0, closed: VecDeque::new(), next: 0 };
        let first = tabs.make(Location::Friends);
        tabs.list.push(first);
        tabs
    }
}

impl Tabs {
    fn make(&mut self, location: Location) -> Tab {
        let id = TabId(self.next);
        self.next += 1;
        Tab { id, location, title: String::new(), pinned: false, back: Vec::new(), forward: Vec::new() }
    }

    pub fn list(&self) -> &[Tab] {
        &self.list
    }

    pub fn active(&self) -> &Tab {
        &self.list[self.active]
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.list.iter().find(|t| t.id == id)
    }

    pub fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    fn index(&self, id: TabId) -> Option<usize> {
        self.list.iter().position(|t| t.id == id)
    }

    fn pinned(&self) -> usize {
        self.list.iter().take_while(|t| t.pinned).count()
    }

    fn insert(&mut self, at: usize, tab: Tab, activate: bool) -> TabId {
        let id = tab.id;
        let at = if tab.pinned { at.min(self.pinned()) } else { at.clamp(self.pinned(), self.list.len()) };
        self.list.insert(at, tab);
        if activate {
            self.active = at;
        } else if at <= self.active {
            self.active += 1;
        }
        if self.list.len() > MAX_TABS
            && let Some(oldest) = (0..self.list.len()).find(|i| *i != self.active && *i != at)
        {
            self.close(self.list[oldest].id);
        }
        id
    }

    /// Opens a tab next to the current one.
    pub fn open(&mut self, location: Location, activate: bool) -> TabId {
        let tab = self.make(location);
        self.insert(self.active + 1, tab, activate)
    }

    /// Goes somewhere else in the current tab.
    pub fn navigate(&mut self, location: Location) {
        let tab = &mut self.list[self.active];
        if tab.location == location {
            return;
        }
        let former = std::mem::replace(&mut tab.location, location);
        tab.back.push(former);
        let excess = tab.back.len().saturating_sub(MAX_HISTORY);
        tab.back.drain(..excess);
        tab.forward.clear();
        tab.title.clear();
    }

    pub fn back(&mut self) {
        let tab = &mut self.list[self.active];
        if let Some(location) = tab.back.pop() {
            tab.forward.push(std::mem::replace(&mut tab.location, location));
            tab.title.clear();
        }
    }

    pub fn forward(&mut self) {
        let tab = &mut self.list[self.active];
        if let Some(location) = tab.forward.pop() {
            tab.back.push(std::mem::replace(&mut tab.location, location));
            tab.title.clear();
        }
    }

    pub fn activate(&mut self, id: TabId) {
        if let Some(index) = self.index(id) {
            self.active = index;
        }
    }

    /// `offset` tabs further, wrapping around.
    pub fn cycle(&mut self, offset: isize) {
        self.active = (self.active as isize + offset).rem_euclid(self.list.len() as isize) as usize;
    }

    /// The last tab gives way to a new one.
    pub fn close(&mut self, id: TabId) {
        let Some(index) = self.index(id) else { return };
        if self.list.len() == 1 {
            let fresh = self.make(Location::Friends);
            self.list.push(fresh);
        }
        let tab = self.list.remove(index);
        if self.active > index || self.active == self.list.len() {
            self.active -= 1;
        }
        self.closed.push_back(tab);
        if self.closed.len() > MAX_CLOSED {
            self.closed.pop_front();
        }
    }

    /// Pinned tabs stay.
    pub fn close_others(&mut self, id: TabId) {
        let others: Vec<_> = self.list.iter().filter(|t| t.id != id && !t.pinned).map(|t| t.id).collect();
        self.activate(id);
        others.into_iter().for_each(|id| self.close(id));
    }

    /// Brings back the last closed tab, with its history.
    pub fn reopen(&mut self) -> Option<TabId> {
        let mut tab = self.closed.pop_back()?;
        tab.id = TabId(self.next);
        self.next += 1;
        Some(self.insert(self.active + 1, tab, true))
    }

    pub fn duplicate(&mut self, id: TabId) -> Option<TabId> {
        let index = self.index(id)?;
        let mut tab = self.list[index].clone();
        tab.id = TabId(self.next);
        tab.pinned = false;
        self.next += 1;
        Some(self.insert(index + 1, tab, true))
    }

    /// Moves a tab among those that are pinned, or not, as it is.
    pub fn reorder(&mut self, id: TabId, to: usize) {
        let Some(from) = self.index(id) else { return };
        let current = self.active().id;
        let tab = self.list.remove(from);
        let pinned = self.pinned();
        let to = if tab.pinned { to.min(pinned) } else { to.clamp(pinned, self.list.len()) };
        self.list.insert(to, tab);
        self.activate(current);
    }

    pub fn set_pinned(&mut self, id: TabId, pinned: bool) {
        let Some(index) = self.index(id) else { return };
        let current = self.active().id;
        let mut tab = self.list.remove(index);
        tab.pinned = pinned;
        let at = self.pinned();
        self.list.insert(at, tab);
        self.activate(current);
    }

    pub(crate) fn set_title(&mut self, id: TabId, title: String) -> bool {
        let Some(tab) = self.list.iter_mut().find(|t| t.id == id) else { return false };
        let changed = tab.title != title;
        tab.title = title;
        changed
    }

    /// Forgets every place that `gone` designates, tabs included.
    pub(crate) fn forget(&mut self, gone: impl Fn(&Location) -> bool) {
        for tab in self.list.iter_mut().chain(&mut self.closed) {
            tab.back.retain(|l| !gone(l));
            tab.forward.retain(|l| !gone(l));
        }
        self.closed.retain(|t| !gone(&t.location));
        let lost: Vec<_> = self.list.iter().filter(|t| gone(&t.location)).map(|t| t.id).collect();
        for id in lost {
            self.close(id);
            self.closed.pop_back();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InstanceId, Snowflake};

    fn at(n: u64) -> Location {
        Location::Channel(Key::new(InstanceId((n % 2) as u16), Snowflake(n)))
    }

    fn shown(tabs: &Tabs) -> Vec<Location> {
        tabs.list().iter().map(|t| t.location.clone()).collect()
    }

    #[test]
    fn history_follows_a_browser() {
        let mut tabs = Tabs::default();
        tabs.navigate(at(1));
        tabs.navigate(at(1));
        tabs.navigate(at(2));
        tabs.back();
        assert_eq!(tabs.active().location, at(1));
        assert!(tabs.active().can_go_forward());
        tabs.forward();
        assert_eq!(tabs.active().location, at(2));
        tabs.back();
        tabs.navigate(at(3));
        assert!(!tabs.active().can_go_forward());
        tabs.back();
        tabs.back();
        tabs.back();
        assert_eq!(tabs.active().location, Location::Friends);
        for n in 0..200 {
            tabs.navigate(at(n));
        }
        assert_eq!(tabs.active().back.len(), MAX_HISTORY);
    }

    #[test]
    fn closing_reopening_and_the_last_tab() {
        let mut tabs = Tabs::default();
        let a = tabs.open(at(1), true);
        let b = tabs.open(at(2), false);
        assert_eq!(tabs.active().id, a);
        tabs.navigate(at(3));
        tabs.close(a);
        assert_eq!(tabs.active().id, b);
        let again = tabs.reopen().unwrap();
        assert_eq!((tabs.active().id, &tabs.active().location), (again, &at(3)));
        tabs.back();
        assert_eq!(tabs.active().location, at(1), "with its history");
        tabs.close_others(again);
        assert_eq!(tabs.list().len(), 1);
        tabs.close(again);
        assert_eq!(shown(&tabs), [Location::Friends]);
    }

    #[test]
    fn pinned_tabs_stay_first() {
        let mut tabs = Tabs::default();
        let (a, b) = (tabs.open(at(1), true), tabs.open(at(2), true));
        tabs.set_pinned(b, true);
        assert_eq!(shown(&tabs), [at(2), Location::Friends, at(1)]);
        assert_eq!(tabs.active().id, b);
        tabs.reorder(a, 0);
        assert_eq!(shown(&tabs), [at(2), at(1), Location::Friends]);
        tabs.open(at(4), false);
        assert_eq!(shown(&tabs)[1], at(4));
        tabs.close_others(a);
        assert_eq!(shown(&tabs), [at(2), at(1)]);
        let copy = tabs.duplicate(b).unwrap();
        assert!(!tabs.get(copy).unwrap().pinned);
        tabs.cycle(1);
        assert_eq!(tabs.active().id, a);
        tabs.cycle(-2);
        assert_eq!(tabs.active().id, b);
    }

    #[test]
    fn saved_tabs_are_repaired() {
        let mut tabs = Tabs::default();
        tabs.open(at(1), true);
        let json = serde_json::to_string(&tabs).unwrap();
        assert_eq!(serde_json::from_str::<Tabs>(&json).unwrap(), tabs);
        let broken: Tabs = serde_json::from_str(r#"{"list":[],"active":7}"#).unwrap();
        assert_eq!(shown(&broken), [Location::Friends]);
    }

    #[test]
    fn a_removed_instance_leaves_no_tab() {
        let mut tabs = Tabs::default();
        tabs.navigate(at(1));
        tabs.navigate(at(2));
        tabs.open(at(3), true);
        tabs.forget(|l| l.channel().is_some_and(|k| k.instance == InstanceId(1)));
        assert_eq!(shown(&tabs), [at(2)]);
        tabs.back();
        assert_eq!(tabs.active().location, Location::Friends);
        assert!(!tabs.can_reopen());
    }
}
