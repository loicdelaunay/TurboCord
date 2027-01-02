//! Tabs, each with the history of a browser's, in the panes that share the window.

use crate::{
    Key,
    panes::{Axis, Layout, MAX_PANES, PaneId, Part, Side, Split},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};

const MAX_HISTORY: usize = 50;
const MAX_CLOSED: usize = 25;
/// In all the panes together.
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
    /// The conversations that strangers started, see [`crate::State::message_requests`].
    const REQUESTS: &str = "message-requests";

    pub fn requests() -> Self {
        Self::Page(Self::REQUESTS.into())
    }

    pub fn is_requests(&self) -> bool {
        matches!(self, Self::Page(name) if name == Self::REQUESTS)
    }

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

/// A part of the window with tabs of its own. Never empty. Pinned tabs come first.
#[derive(Clone, PartialEq, Debug)]
pub struct Pane {
    pub id: PaneId,
    list: Vec<Tab>,
    active: usize,
}

impl Pane {
    pub fn list(&self) -> &[Tab] {
        &self.list
    }

    /// The tab on screen there.
    pub fn active(&self) -> &Tab {
        &self.list[self.active]
    }

    fn active_mut(&mut self) -> &mut Tab {
        &mut self.list[self.active]
    }

    fn index(&self, id: TabId) -> Option<usize> {
        self.list.iter().position(|t| t.id == id)
    }

    fn pinned(&self) -> usize {
        self.list.iter().take_while(|t| t.pinned).count()
    }

    /// As near from `at` as being pinned allows.
    fn insert(&mut self, at: usize, tab: Tab, activate: bool) {
        let at = if tab.pinned { at.min(self.pinned()) } else { at.clamp(self.pinned(), self.list.len()) };
        self.list.insert(at, tab);
        if activate {
            self.active = at;
        } else if at <= self.active {
            self.active += 1;
        }
    }

    /// May leave the pane empty, for the caller to deal with.
    fn remove(&mut self, index: usize) -> Tab {
        let tab = self.list.remove(index);
        if self.active > index || self.active == self.list.len() {
            self.active = self.active.saturating_sub(1);
        }
        tab
    }

    /// Changes the order of the tabs, the one on screen staying there.
    fn arrange(&mut self, f: impl FnOnce(&mut Self)) {
        let current = self.active().id;
        f(self);
        self.active = self.index(current).unwrap_or(0);
    }

    fn navigate(&mut self, location: Location) {
        let tab = self.active_mut();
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
}

/// Every tab, in one pane or several. One pane is active: it is the one that
/// methods are about when they name none.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(from = "Saved", into = "Saved")]
pub struct Tabs {
    /// Those of the layout, whatever the order. Never empty.
    panes: Vec<Pane>,
    layout: Layout,
    active: PaneId,
    /// With the pane where each one was, as long as we run.
    closed: VecDeque<(Option<PaneId>, Tab)>,
    next: u64,
    next_pane: u64,
}

impl Default for Tabs {
    fn default() -> Self {
        let first = PaneId(0);
        let layout = Layout::Pane(first);
        let mut tabs =
            Self { panes: Vec::new(), layout, active: first, closed: VecDeque::new(), next: 0, next_pane: 1 };
        let tab = tabs.make(Location::Friends);
        tabs.panes.push(Pane { id: first, list: vec![tab], active: 0 });
        tabs
    }
}

impl Tabs {
    fn number(&mut self) -> TabId {
        self.next += 1;
        TabId(self.next - 1)
    }

    fn make(&mut self, location: Location) -> Tab {
        let id = self.number();
        Tab { id, location, title: String::new(), pinned: false, back: Vec::new(), forward: Vec::new() }
    }

    fn copy(&mut self, id: TabId) -> Option<Tab> {
        let tab = self.get(id)?.clone();
        Some(Tab { id: self.number(), pinned: false, ..tab })
    }

    // ---- Looking ----

    /// How the panes share the window.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn panes(&self) -> &[Pane] {
        &self.panes
    }

    pub fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes.iter().find(|p| p.id == id)
    }

    fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|p| p.id == id)
    }

    /// The pane in use.
    pub fn active_pane(&self) -> &Pane {
        self.pane(self.active).unwrap_or(&self.panes[0])
    }

    fn current(&mut self) -> &mut Pane {
        let index = self.panes.iter().position(|p| p.id == self.active).unwrap_or(0);
        &mut self.panes[index]
    }

    /// The tabs of the active pane.
    pub fn list(&self) -> &[Tab] {
        self.active_pane().list()
    }

    /// The tab on screen in the active pane.
    pub fn active(&self) -> &Tab {
        self.active_pane().active()
    }

    /// Those of every pane.
    pub fn all(&self) -> impl Iterator<Item = &Tab> {
        self.panes.iter().flat_map(|p| &p.list)
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.all().find(|t| t.id == id)
    }

    /// The pane a tab is in.
    pub fn pane_of(&self, id: TabId) -> Option<PaneId> {
        self.panes.iter().find(|p| p.index(id).is_some()).map(|p| p.id)
    }

    pub fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    /// The pane after the active one, going round, when there are several.
    pub fn other_pane(&self, than: PaneId) -> Option<PaneId> {
        let order = self.layout.panes();
        let index = order.iter().position(|id| *id == than)?;
        Some(order[(index + 1) % order.len()]).filter(|id| *id != than)
    }

    // ---- Panes ----

    pub fn focus(&mut self, pane: PaneId) {
        if self.pane(pane).is_some() {
            self.active = pane;
        }
    }

    /// Goes to the pane on that side, if there is one.
    pub fn focus_toward(&mut self, side: Side) {
        if let Some(pane) = self.layout.neighbour(self.active, side) {
            self.active = pane;
        }
    }

    /// A new pane beside another. `None` when there are enough of them, or nothing
    /// to put it next to.
    fn add_pane(&mut self, beside: PaneId, side: Side, tab: Tab) -> Option<TabId> {
        if self.panes.len() >= MAX_PANES || self.pane(beside).is_none() {
            return None;
        }
        let (id, tab_id) = (PaneId(self.next_pane), tab.id);
        self.next_pane += 1;
        self.layout.insert(beside, side, id);
        self.panes.push(Pane { id, list: vec![tab], active: 0 });
        self.active = id;
        Some(tab_id)
    }

    /// The next pane takes its room, and its place if it was the active one.
    fn drop_pane(&mut self, pane: PaneId) {
        let heir = self.layout.remove(pane);
        self.panes.retain(|p| p.id != pane);
        if self.active == pane {
            self.active = heir.unwrap_or(self.panes[0].id);
        }
    }

    /// Closes every tab of a pane, and the pane itself. The last one stays.
    pub fn close_pane(&mut self, pane: PaneId) {
        if self.panes.len() < 2 {
            return;
        }
        let Some(mut gone) = self.panes.iter().position(|p| p.id == pane).map(|i| self.panes[i].clone()) else {
            return;
        };
        self.drop_pane(pane);
        // The one that was on screen is the first to come back.
        let shown = gone.remove(gone.active);
        for tab in gone.list.into_iter().chain([shown]) {
            self.keep_closed(pane, tab);
        }
    }

    /// Shares the room of a split otherwise. `path` leads to it from the top of the
    /// layout, by the index of each part; `sizes` are those of its parts, in any unit.
    pub fn resize(&mut self, path: &[usize], sizes: &[f32]) {
        self.layout.resize(path, sizes);
    }

    /// Makes both sides of a divider as large as each other, `index` being the
    /// part before it.
    pub fn equalize(&mut self, path: &[usize], index: usize) {
        self.layout.equalize(path, index);
    }

    /// Opens a place in a new pane, on that side of another.
    pub fn open_split(&mut self, beside: PaneId, side: Side, location: Location) -> Option<TabId> {
        let tab = self.make(location);
        self.add_pane(beside, side, tab)
    }

    /// Opens a place on the right of the active pane: in the pane that is there, or
    /// in a new one when `may_split`. Without either, in another pane, or else in a tab.
    pub fn open_beside(&mut self, location: Location, may_split: bool) -> TabId {
        let active = self.active;
        let there = self.layout.neighbour(active, Side::Right);
        if there.is_none()
            && may_split
            && let Some(tab) = self.open_split(active, Side::Right, location.clone())
        {
            return tab;
        }
        self.active = there.or_else(|| self.other_pane(active)).unwrap_or(active);
        self.open(location, true)
    }

    /// Moves a tab to a new pane, or copies it there. A tab that is alone cannot
    /// be moved next to itself.
    pub fn split_tab(&mut self, id: TabId, beside: PaneId, side: Side, copy: bool) -> Option<TabId> {
        if copy {
            let tab = self.copy(id)?;
            return self.add_pane(beside, side, tab);
        }
        let source = self.pane_of(id)?;
        let alone = self.pane(source)?.list.len() == 1;
        // A pane that goes leaves room for another.
        if alone && source == beside || !alone && self.panes.len() >= MAX_PANES || self.pane(beside).is_none() {
            return None;
        }
        let tab = self.take(id)?;
        self.add_pane(beside, side, tab)
    }

    /// Moves a tab to a pane, or copies it, before the tab that has this index there.
    pub fn move_tab(&mut self, id: TabId, to: PaneId, index: usize, copy: bool) -> Option<TabId> {
        let source = self.pane_of(id)?;
        self.pane(to)?;
        if !copy && source == to {
            let from = self.pane(source)?.index(id)?;
            // Taking the tab out shifts those that followed it.
            self.reorder(id, index - usize::from(from < index));
            self.activate(id);
            return Some(id);
        }
        let tab = if copy { self.copy(id)? } else { self.take(id)? };
        let id = tab.id;
        self.active = to;
        self.insert(index, tab, true);
        Some(id)
    }

    // ---- Tabs ----

    /// Takes a tab out; its pane goes with it when it was the last one there.
    /// `None` rather than leaving no pane at all.
    fn take(&mut self, id: TabId) -> Option<Tab> {
        let several = self.panes.len() > 1;
        let pane = self.panes.iter_mut().find(|p| p.index(id).is_some())?;
        if pane.list.len() == 1 && !several {
            return None;
        }
        let tab = pane.remove(pane.index(id)?);
        let empty = pane.list.is_empty().then_some(pane.id);
        if let Some(pane) = empty {
            self.drop_pane(pane);
        }
        Some(tab)
    }

    fn keep_closed(&mut self, pane: PaneId, tab: Tab) {
        self.closed.push_back((Some(pane), tab));
        if self.closed.len() > MAX_CLOSED {
            self.closed.pop_front();
        }
    }

    fn insert(&mut self, at: usize, tab: Tab, activate: bool) -> TabId {
        let id = tab.id;
        self.current().insert(at, tab, activate);
        if self.all().count() > MAX_TABS {
            let shown: HashSet<_> = self.panes.iter().map(|p| p.active().id).collect();
            let oldest = self.all().map(|t| t.id).find(|t| *t != id && !shown.contains(t));
            if let Some(oldest) = oldest {
                self.close(oldest);
            }
        }
        id
    }

    /// Opens a tab next to the current one.
    pub fn open(&mut self, location: Location, activate: bool) -> TabId {
        let tab = self.make(location);
        let next = self.active_pane().active + 1;
        self.insert(next, tab, activate)
    }

    /// Opens a tab in a pane, before the one that has this index, and shows it.
    pub fn open_in(&mut self, pane: PaneId, index: usize, location: Location) -> Option<TabId> {
        self.pane(pane)?;
        self.active = pane;
        let tab = self.make(location);
        Some(self.insert(index, tab, true))
    }

    /// Goes somewhere else in the current tab.
    pub fn navigate(&mut self, location: Location) {
        self.current().navigate(location);
    }

    /// Goes somewhere else in the current tab of a pane. The active one stays so:
    /// the answer of a server must not change where someone is typing. Nothing
    /// happens when the pane is gone.
    pub fn navigate_in(&mut self, pane: PaneId, location: Location) {
        if let Some(pane) = self.pane_mut(pane) {
            pane.navigate(location);
        }
    }

    pub fn back(&mut self) {
        let tab = self.current().active_mut();
        if let Some(location) = tab.back.pop() {
            tab.forward.push(std::mem::replace(&mut tab.location, location));
            tab.title.clear();
        }
    }

    pub fn forward(&mut self) {
        let tab = self.current().active_mut();
        if let Some(location) = tab.forward.pop() {
            tab.back.push(std::mem::replace(&mut tab.location, location));
            tab.title.clear();
        }
    }

    /// Shows a tab, in the pane where it is.
    pub fn activate(&mut self, id: TabId) {
        let found = self.panes.iter_mut().find_map(|p| p.index(id).map(|index| (p, index)));
        if let Some((pane, index)) = found {
            pane.active = index;
            self.active = pane.id;
        }
    }

    /// `offset` tabs further, wrapping around.
    pub fn cycle(&mut self, offset: isize) {
        let pane = self.current();
        pane.active = (pane.active as isize + offset).rem_euclid(pane.list.len() as isize) as usize;
    }

    /// The last tab of a pane closes it; the last of all gives way to a new one.
    pub fn close(&mut self, id: TabId) {
        let Some(pane) = self.pane_of(id) else { return };
        if self.panes.len() == 1 && self.panes[0].list.len() == 1 {
            let fresh = self.make(Location::Friends);
            self.panes[0].list.push(fresh);
        }
        if let Some(tab) = self.take(id) {
            self.keep_closed(pane, tab);
        }
    }

    /// Those of the same pane. Pinned tabs stay.
    pub fn close_others(&mut self, id: TabId) {
        let Some(pane) = self.pane_of(id).and_then(|p| self.pane(p)) else { return };
        let others: Vec<_> = pane.list.iter().filter(|t| t.id != id && !t.pinned).map(|t| t.id).collect();
        self.activate(id);
        others.into_iter().for_each(|id| self.close(id));
    }

    /// Brings back the last closed tab with its history, in its pane if that one is
    /// still there.
    pub fn reopen(&mut self) -> Option<TabId> {
        let (pane, mut tab) = self.closed.pop_back()?;
        tab.id = self.number();
        if let Some(pane) = pane {
            self.focus(pane);
        }
        let next = self.active_pane().active + 1;
        Some(self.insert(next, tab, true))
    }

    pub fn duplicate(&mut self, id: TabId) -> Option<TabId> {
        let pane = self.pane_of(id)?;
        let index = self.pane(pane)?.index(id)?;
        self.move_tab(id, pane, index + 1, true)
    }

    /// Moves a tab within its pane, among those that are pinned, or not, as it is.
    pub fn reorder(&mut self, id: TabId, to: usize) {
        let Some(pane) = self.pane_of(id).and_then(|p| self.pane_mut(p)) else { return };
        pane.arrange(|pane| {
            let Some(from) = pane.index(id) else { return };
            let tab = pane.list.remove(from);
            let pinned = pane.pinned();
            let to = if tab.pinned { to.min(pinned) } else { to.clamp(pinned, pane.list.len()) };
            pane.list.insert(to, tab);
        });
    }

    pub fn set_pinned(&mut self, id: TabId, pinned: bool) {
        let Some(pane) = self.pane_of(id).and_then(|p| self.pane_mut(p)) else { return };
        pane.arrange(|pane| {
            let Some(index) = pane.index(id) else { return };
            let tab = pane.list.remove(index);
            pane.list.insert(pane.pinned(), Tab { pinned, ..tab });
        });
    }

    pub(crate) fn set_title(&mut self, id: TabId, title: String) -> bool {
        let tab = self.panes.iter_mut().flat_map(|p| &mut p.list).find(|t| t.id == id);
        let Some(tab) = tab.filter(|t| t.title != title) else { return false };
        tab.title = title;
        true
    }

    /// Leaves a place wherever it is on screen, for the friends.
    pub(crate) fn leave(&mut self, gone: impl Fn(&Location) -> bool) {
        for pane in self.panes.iter_mut().filter(|p| gone(&p.active().location)) {
            pane.navigate(Location::Friends);
        }
    }

    /// Forgets every place that `gone` designates, tabs included.
    pub(crate) fn forget(&mut self, gone: impl Fn(&Location) -> bool) {
        let open = self.panes.iter_mut().flat_map(|p| &mut p.list);
        for tab in open.chain(self.closed.iter_mut().map(|(_, t)| t)) {
            tab.back.retain(|l| !gone(l));
            tab.forward.retain(|l| !gone(l));
        }
        self.closed.retain(|(_, t)| !gone(&t.location));
        let lost: Vec<_> = self.all().filter(|t| gone(&t.location)).map(|t| t.id).collect();
        for id in lost {
            if self.take(id).is_none() {
                // The very last one.
                let fresh = self.make(Location::Friends);
                self.panes[0].list = vec![fresh];
            }
        }
    }
}

// ---- Between two runs ----

/// As in `state.json`. The tabs are listed one after the other, so that a version
/// without panes, or a layout that cannot be read, shows them all in one pane.
#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    list: Vec<Tab>,
    active: usize,
    #[serde(default)]
    closed: VecDeque<Tab>,
    /// `{"tabs": [1, 2], "active": 2}` for a pane, `{"row": [{"share": 0.5, "place": …}, …]}`
    /// or `column` for a split.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    layout: Value,
}

impl From<Tabs> for Saved {
    fn from(tabs: Tabs) -> Self {
        fn write(tabs: &Tabs, place: &Layout) -> Value {
            let split = match place {
                Layout::Pane(id) => {
                    let pane = tabs.pane(*id);
                    let ids: Vec<_> = pane.into_iter().flat_map(|p| &p.list).map(|t| t.id).collect();
                    return json!({ "tabs": ids, "active": pane.map(|p| p.active().id) });
                }
                Layout::Split(split) => split,
            };
            let parts = split.parts.iter().map(|p| json!({ "share": p.share, "place": write(tabs, &p.place) }));
            let parts: Vec<_> = parts.collect();
            match split.axis {
                Axis::Row => json!({ "row": parts }),
                Axis::Column => json!({ "column": parts }),
            }
        }
        let layout = if tabs.panes.len() > 1 { write(&tabs, &tabs.layout) } else { Value::Null };
        let current = tabs.active().id;
        let list: Vec<_> = tabs.layout.panes().into_iter().filter_map(|p| tabs.pane(p)).flat_map(|p| &p.list).collect();
        let active = list.iter().position(|t| t.id == current).unwrap_or(0);
        let list = list.into_iter().cloned().collect();
        Self { list, active, closed: tabs.closed.into_iter().map(|(_, t)| t).collect(), layout }
    }
}

impl From<Saved> for Tabs {
    fn from(saved: Saved) -> Self {
        let Saved { mut list, active, closed, layout } = saved;
        if list.is_empty() {
            return Self::default();
        }
        // Rebuilt rather than trusted: identifiers must be unique, and every tab in a pane.
        let current = active.min(list.len() - 1);
        let next = list.len() as u64;
        let known: Vec<_> = list.iter().map(|t| t.id).collect();
        list.iter_mut().zip(0..).for_each(|(tab, id)| tab.id = TabId(id));
        let current = list[current].id;
        let mut left: Vec<_> = known.into_iter().zip(list).collect();
        let mut panes = Vec::new();
        let layout = read(&layout, &mut left, &mut panes).map(|mut layout| {
            layout.tidy();
            layout
        });
        let layout = layout.filter(|l| !l.panes().is_empty()).unwrap_or_else(|| {
            // One pane with everything.
            panes.push(Pane { id: PaneId(0), list: Vec::new(), active: 0 });
            Layout::Pane(PaneId(0))
        });
        let home = panes.iter().position(|p| p.index(current).is_some()).unwrap_or(0);
        panes[home].list.extend(left.into_iter().map(|(_, tab)| tab));
        for pane in &mut panes {
            pane.arrange(|p| p.list.sort_by_key(|t| !t.pinned));
        }
        let (next_pane, active) = (panes.len() as u64, panes[home].id);
        let closed = closed.into_iter().map(|tab| (None, tab)).collect();
        let mut tabs = Self { panes, layout, active, closed, next, next_pane };
        tabs.activate(current);
        tabs
    }
}

/// The part of a saved layout that makes sense, `left` being the tabs that have no
/// pane yet, under their former identifiers.
fn read(place: &Value, left: &mut Vec<(TabId, Tab)>, panes: &mut Vec<Pane>) -> Option<Layout> {
    for (name, axis) in [("row", Axis::Row), ("column", Axis::Column)] {
        if let Some(parts) = place[name].as_array() {
            let mut found = Vec::new();
            for part in parts {
                let share = part["share"].as_f64().unwrap_or_default() as f32;
                found.extend(read(&part["place"], left, panes).map(|place| Part { share, place }));
            }
            return (!found.is_empty()).then_some(Layout::Split(Split { axis, parts: found }));
        }
    }
    if panes.len() == MAX_PANES {
        return None;
    }
    let shown = place["active"].as_u64();
    let (mut list, mut active) = (Vec::new(), 0);
    for id in place["tabs"].as_array()?.iter().filter_map(Value::as_u64) {
        if let Some(index) = left.iter().position(|(known, _)| known.0 == id) {
            if shown == Some(id) {
                active = list.len();
            }
            list.push(left.remove(index).1);
        }
    }
    let id = PaneId(panes.len() as u64);
    (!list.is_empty()).then(|| {
        panes.push(Pane { id, list, active });
        Layout::Pane(id)
    })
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

    // ---- Panes ----

    /// The tabs of each pane from left to right and top to bottom, by the number
    /// of their channel: `1 [2] | *3 [4]*`, the active pane being between stars.
    fn draw(tabs: &Tabs) -> String {
        let pane = |id: PaneId| {
            let pane = tabs.pane(id).unwrap();
            let one = |t: &Tab| {
                let name = t.location.channel().map_or("-".into(), |k| k.id.to_string());
                if t.id == pane.active().id { format!("[{name}]") } else { name }
            };
            let list = pane.list().iter().map(one).collect::<Vec<_>>().join(" ");
            if tabs.active_pane().id == id && tabs.panes().len() > 1 { format!("*{list}*") } else { list }
        };
        assert_eq!(tabs.layout().panes().len(), tabs.panes().len());
        tabs.layout().panes().into_iter().map(pane).collect::<Vec<_>>().join(" | ")
    }

    /// `1 [2] | *3 [4]*`, with the panes and the tabs.
    fn two_panes() -> (Tabs, [PaneId; 2], [TabId; 4]) {
        let mut tabs = Tabs::default();
        tabs.navigate(at(1));
        let one = tabs.active().id;
        let two = tabs.open(at(2), true);
        let left = tabs.active_pane().id;
        let three = tabs.open_split(left, Side::Right, at(3)).unwrap();
        let four = tabs.open(at(4), true);
        let right = tabs.active_pane().id;
        assert_eq!(draw(&tabs), "1 [2] | *3 [4]*");
        (tabs, [left, right], [one, two, three, four])
    }

    #[test]
    fn each_pane_has_its_tabs() {
        let (mut tabs, [left, right], [one, two, three, four]) = two_panes();
        tabs.navigate(at(5));
        tabs.cycle(1);
        assert_eq!(draw(&tabs), "1 [2] | *[3] 5*");
        tabs.activate(one);
        assert_eq!(draw(&tabs), "*[1] 2* | [3] 5", "a tab is shown where it is");
        tabs.close_others(four);
        assert_eq!(draw(&tabs), "[1] 2 | *[5]*", "the others of the same pane");
        tabs.back();
        assert_eq!(draw(&tabs), "[1] 2 | *[4]*");
        assert_eq!((tabs.pane_of(two), tabs.pane_of(three)), (Some(left), None));
        assert_eq!((tabs.other_pane(left), tabs.other_pane(right)), (Some(right), Some(left)));
        assert_eq!(Tabs::default().other_pane(PaneId(0)), None);
        tabs.focus_toward(Side::Left);
        tabs.focus_toward(Side::Left);
        assert_eq!(tabs.active_pane().id, left);
        tabs.focus(PaneId(99));
        assert_eq!(tabs.active_pane().id, left);
        tabs.navigate_in(right, at(6));
        assert_eq!(draw(&tabs), "*[1] 2* | [6]", "whoever writes on the left goes on");
        tabs.navigate_in(PaneId(99), at(7));
        assert_eq!(draw(&tabs), "*[1] 2* | [6]");
    }

    #[test]
    fn a_pane_goes_with_its_last_tab_and_comes_back_elsewhere() {
        let (mut tabs, [left, right], [.., three, four]) = two_panes();
        tabs.close(three);
        tabs.focus(left);
        tabs.close(four);
        assert_eq!(draw(&tabs), "1 [2]");
        assert_eq!(tabs.layout(), &Layout::Pane(left));
        // Both were in a pane that is gone.
        tabs.reopen();
        tabs.reopen();
        assert_eq!(draw(&tabs), "1 2 4 [3]");
        tabs.reopen();

        let (mut tabs, [_, again], [one, ..]) = two_panes();
        assert_eq!(again, right);
        tabs.close(one);
        tabs.reopen();
        assert_eq!(draw(&tabs), "*2 [1]* | 3 [4]", "its pane is still there");
        tabs.close_pane(again);
        assert_eq!(draw(&tabs), "2 [1]");
        tabs.reopen();
        assert_eq!(draw(&tabs), "2 1 [4]", "first what was on screen");
        tabs.close_pane(tabs.active_pane().id);
        assert_eq!(draw(&tabs), "2 1 [4]", "the last pane stays");
    }

    #[test]
    fn tabs_move_from_a_pane_to_another() {
        let (mut tabs, [left, right], [one, two, three, four]) = two_panes();
        assert_eq!(tabs.move_tab(one, right, 1, false), Some(one));
        assert_eq!(draw(&tabs), "[2] | *3 [1] 4*");
        let copy = tabs.move_tab(four, left, 0, true).unwrap();
        assert_ne!(copy, four);
        assert_eq!(draw(&tabs), "*[4] 2* | 3 [1] 4");
        // Within a pane, the index is the one of what is on screen.
        tabs.move_tab(three, right, 3, false);
        assert_eq!(draw(&tabs), "[4] 2 | *1 4 [3]*");
        tabs.move_tab(three, right, 0, false);
        tabs.move_tab(three, right, 1, false);
        assert_eq!(draw(&tabs), "[4] 2 | *[3] 1 4*");
        // Emptied, a pane goes.
        tabs.close(copy);
        tabs.move_tab(two, right, 9, false);
        assert_eq!(draw(&tabs), "3 1 4 [2]");
        assert_eq!(tabs.move_tab(two, left, 0, false), None);
        assert!(!tabs.closed.iter().any(|(_, t)| t.id == two), "moving is not closing");
        // Pinned ones stay first, wherever they go.
        tabs.set_pinned(two, true);
        assert_eq!(draw(&tabs), "[2] 3 1 4");
        let pinned = tabs.split_tab(two, right, Side::Left, false).unwrap();
        tabs.move_tab(three, tabs.active_pane().id, 0, false);
        assert_eq!(draw(&tabs), "*2 [3]* | [1] 4");
        assert!(tabs.get(pinned).unwrap().pinned);
    }

    #[test]
    fn splitting_with_a_tab() {
        let (mut tabs, [left, right], [one, two, ..]) = two_panes();
        assert_eq!(tabs.split_tab(two, left, Side::Bottom, false), Some(two));
        assert_eq!(draw(&tabs), "[1] | *[2]* | 3 [4]");
        assert_eq!(tabs.layout().neighbour(left, Side::Bottom), tabs.pane_of(two));
        assert_eq!(tabs.split_tab(one, left, Side::Right, false), None, "alone, it is there already");
        let copy = tabs.split_tab(one, left, Side::Right, true).unwrap();
        assert_eq!(draw(&tabs), "[1] | *[1]* | [2] | 3 [4]");
        // Moving the only tab of a pane moves the pane.
        tabs.split_tab(copy, right, Side::Right, false).unwrap();
        assert_eq!(draw(&tabs), "[1] | [2] | 3 [4] | *[1]*");
        while tabs.panes().len() < MAX_PANES {
            tabs.open_split(right, Side::Top, at(9)).unwrap();
        }
        let before = tabs.clone();
        assert_eq!(tabs.open_split(right, Side::Top, at(9)), None);
        assert_eq!(tabs.split_tab(one, right, Side::Top, true), None);
        let crowded = tabs.pane(right).unwrap().list()[0].id;
        assert_eq!(tabs.split_tab(crowded, left, Side::Top, false), None);
        assert_eq!((tabs.layout(), tabs.panes()), (before.layout(), before.panes()));
        assert!(tabs.split_tab(one, right, Side::Top, false).is_some(), "as many panes as before");
        assert_eq!(tabs.panes().len(), MAX_PANES);
        assert_eq!(tabs.open_split(PaneId(99), Side::Top, at(1)), None);
    }

    #[test]
    fn opening_to_the_side() {
        let mut tabs = Tabs::default();
        tabs.navigate(at(1));
        tabs.open_beside(at(2), true);
        assert_eq!(draw(&tabs), "[1] | *[2]*");
        tabs.focus_toward(Side::Left);
        tabs.open_beside(at(3), true);
        assert_eq!(draw(&tabs), "[1] | *2 [3]*", "in the pane that is there");
        tabs.open_beside(at(4), false);
        assert_eq!(draw(&tabs), "*1 [4]* | 2 [3]", "no room on the right");
        let mut tabs = Tabs::default();
        tabs.open_beside(at(1), false);
        assert_eq!(draw(&tabs), "- [1]");
    }

    #[test]
    fn tabs_are_bounded_over_all_panes() {
        let (mut tabs, ..) = two_panes();
        for n in 0..300 {
            tabs.focus_toward(if n % 2 == 0 { Side::Left } else { Side::Right });
            tabs.open(at(n), n % 3 == 0);
        }
        assert_eq!((tabs.all().count(), tabs.panes().len()), (MAX_TABS, 2));
        assert_eq!(tabs.closed.len(), MAX_CLOSED);
    }

    #[test]
    fn an_account_removed_leaves_several_panes() {
        let gone = |l: &Location| l.channel().is_some_and(|k| k.instance == InstanceId(1));
        let (mut tabs, [left, right], [one, ..]) = two_panes();
        tabs.split_tab(one, right, Side::Bottom, false);
        tabs.open_split(left, Side::Top, at(7)).unwrap();
        assert_eq!(draw(&tabs), "*[7]* | [2] | 3 [4] | [1]");
        tabs.forget(gone);
        assert_eq!(draw(&tabs), "*[2]* | [4]");
        let (mut tabs, ..) = two_panes();
        tabs.forget(|_| true);
        assert_eq!((draw(&tabs), tabs.can_reopen()), ("[-]".into(), false));

        // A conversation that is closed, or a guild that is left.
        let (mut tabs, [left, _], _) = two_panes();
        tabs.move_tab(tabs.active().id, left, 0, true);
        tabs.leave(|l| *l == at(4));
        assert_eq!(draw(&tabs), "*[-] 1 2* | 3 [-]");
    }

    #[test]
    fn panes_come_back_after_a_restart() {
        let (mut tabs, [left, _], [_, two, ..]) = two_panes();
        tabs.split_tab(two, left, Side::Bottom, true);
        tabs.resize(&[], &[1.0, 3.0]);
        tabs.focus(left);
        tabs.close(tabs.list()[0].id);
        let json = serde_json::to_value(&tabs).unwrap();
        let mut back: Tabs = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(draw(&back), "*[2]* | [2] | 3 [4]");
        assert_eq!(serde_json::to_value(&back).unwrap()["layout"]["row"][0]["share"], 0.25);
        back.reopen();
        assert_eq!(draw(&back), "*2 [1]* | [2] | 3 [4]");

        // What a version without panes reads, and what it writes.
        assert_eq!((json["list"].as_array().unwrap().len(), json["active"].as_u64()), (4, Some(0)));
        let mut old = json.clone();
        old.as_object_mut().unwrap().remove("layout");
        assert_eq!(draw(&serde_json::from_value(old).unwrap()), "[2] 2 3 4");
        assert!(serde_json::to_value(Tabs::default()).unwrap().get("layout").is_none());
    }

    #[test]
    fn a_damaged_layout_loses_no_tab() {
        let (tabs, ..) = two_panes();
        let good = serde_json::to_value(&tabs).unwrap();
        let ids: Vec<_> = good["list"].as_array().unwrap().iter().map(|t| t["id"].as_u64().unwrap()).collect();
        let pane = |ids: &[u64]| json!({ "tabs": ids, "active": ids.first() });
        let part = |share: Value, place: Value| json!({ "share": share, "place": place });
        for (layout, expected) in [
            (json!("nonsense"), "1 2 3 [4]"),
            (json!({ "row": [] }), "1 2 3 [4]"),
            (json!({ "row": [part(json!(1), json!({ "column": [] })), part(json!(1), json!({}))] }), "1 2 3 [4]"),
            // A pane whose tabs are gone, one that lies about its size.
            (json!({ "row": [part(json!(-4), pane(&[ids[0], 77])), part(json!(1), pane(&[78]))] }), "1 2 3 [4]"),
            // Forgotten tabs go where the user was.
            (
                json!({ "column": [part(json!(1e300), pane(&[ids[0]])), part(json!("x"), pane(&[ids[3]]))] }),
                "[1] | *[4] 2 3*",
            ),
            // Twice the same tab.
            (json!({ "row": [part(json!(1), pane(&ids)), part(json!(1), pane(&ids))] }), "1 2 3 [4]"),
        ] {
            let mut damaged = good.clone();
            damaged["layout"] = layout.clone();
            let tabs: Tabs = serde_json::from_value(damaged).unwrap();
            assert_eq!(draw(&tabs), expected, "{layout}");
            let mut places = Vec::new();
            tabs.layout().panes().iter().for_each(|p| places.push(tabs.layout().neighbour(*p, Side::Left)));
        }
        // More panes than there can be.
        let mut many = Tabs::default();
        (0..9).for_each(|n| _ = many.open(at(n), true));
        let mut json = serde_json::to_value(&many).unwrap();
        let ids: Vec<_> = json["list"].as_array().unwrap().iter().map(|t| t["id"].as_u64().unwrap()).collect();
        let parts: Vec<_> = ids.iter().map(|id| part(json!(1), pane(&[*id]))).collect();
        json["layout"] = json!({ "row": parts });
        let tabs: Tabs = serde_json::from_value(json).unwrap();
        assert_eq!((tabs.panes().len(), tabs.all().count()), (MAX_PANES, 10));
    }
}
