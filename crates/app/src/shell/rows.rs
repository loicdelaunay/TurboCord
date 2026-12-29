//! The rows of a virtual list, followed by their identity.

use gpui_kit::ListState;
use std::{collections::HashMap, hash::Hash, ops::Range};

/// Keeps a [`ListState`] in line with a list of keys, so that adding or removing
/// rows never moves what the user is looking at.
pub struct Rows<K> {
    pub list: ListState,
    keys: Vec<K>,
}

impl<K: Clone + Eq + Hash> Rows<K> {
    /// `list` must be empty.
    pub fn new(list: ListState) -> Self {
        Self { list, keys: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn position(&self, key: &K) -> Option<usize> {
        self.keys.iter().position(|k| k == key)
    }

    /// Forgets everything, scroll included.
    pub fn reset(&mut self, keys: Vec<K>) {
        self.list.reset(keys.len());
        self.keys = keys;
    }

    /// Goes to `keys`; rows present before and after are kept, with their height.
    pub fn update(&mut self, keys: Vec<K>) {
        for (old, count) in changes(&self.keys, &keys).into_iter().rev() {
            self.list.splice(old, count);
        }
        self.keys = keys;
    }
}

/// What to replace in `old` to get `new`, in order: a range of `old`, and how many
/// rows come instead. Keys present in both must be in the same order.
fn changes<K: Eq + Hash>(old: &[K], new: &[K]) -> Vec<(Range<usize>, usize)> {
    let places: HashMap<&K, usize> = new.iter().enumerate().map(|(i, k)| (k, i)).collect();
    let mut found = Vec::new();
    let (mut start, mut next) = (0, 0);
    let mut add = |range: Range<usize>, count: usize| {
        if !range.is_empty() || count > 0 {
            found.push((range, count));
        }
    };
    for (i, key) in old.iter().enumerate() {
        // A row that went backwards is removed, then added again.
        if let Some(place) = places.get(key).copied().filter(|p| *p >= next) {
            add(start..i, place - next);
            (start, next) = (i + 1, place + 1);
        }
    }
    add(start..old.len(), new.len() - next);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{ListAlignment, ListOffset, px};

    #[test]
    fn what_is_being_read_does_not_move() {
        let mut rows = Rows::new(ListState::new(0, ListAlignment::Bottom, px(0.0)));
        rows.update((10..20).collect());
        rows.list.scroll_to(ListOffset { item_ix: 4, offset_in_item: px(7.0) });
        // A page of older rows comes in front, the newest leave.
        rows.update((3..17).collect());
        let top = rows.list.logical_scroll_top();
        assert_eq!((rows.position(&14), top.item_ix, top.offset_in_item), (Some(11), 11, px(7.0)));
        assert_eq!((rows.len(), rows.list.item_count()), (14, 14));
        rows.reset(vec![1]);
        assert_eq!(rows.list.logical_scroll_top().item_ix, 1, "held at the end");
    }

    /// Applies the changes to a copy of `old`, keeping what is not replaced.
    fn apply(old: &str, new: &str) -> (String, usize) {
        let (old, new): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
        let changes = changes(&old, &new);
        let touched = changes.iter().map(|(range, count)| range.len() + count).sum();
        let (mut out, mut from) = (Vec::<char>::new(), 0);
        for (range, count) in changes {
            out.extend(&old[from..range.start]);
            let at = out.len();
            out.extend(&new[at..at + count]);
            from = range.end;
        }
        out.extend(&old[from..]);
        (out.into_iter().collect(), touched)
    }

    #[test]
    fn only_what_changed_is_replaced() {
        for (old, new, touched) in [
            ("abc", "abc", 0),
            ("", "abc", 3),
            ("abc", "", 3),
            ("abc", "abcd", 1),
            ("abc", "xyabc", 2),
            ("abcdef", "abdef", 1),
            // Older messages came in front while the newest left the window.
            ("cdefgh", "abcdef", 4),
            ("abc", "axc", 2),
            ("abc", "xyz", 6),
            ("ab", "ba", 2),
        ] {
            let (result, count) = apply(old, new);
            assert_eq!(result, new, "{old} -> {new}");
            assert_eq!(count, touched, "{old} -> {new}");
        }
    }
}
