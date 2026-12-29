//! Going from one place to another.

use crate::{keys::*, shared::AppExt};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    Key, Location, Snowflake, State,
    state::{RailItem, RowKind},
};

/// Shows a place in the current tab.
pub fn go(location: Location, cx: &App) {
    cx.core().go(location);
}

pub fn open_in_new_tab(location: Location, activate: bool, cx: &App) {
    cx.core().tabs(|t| t.open(location, activate));
}

/// Goes where a click leads, or opens a tab behind with Control or Command.
pub fn follow_click(location: Location, event: &ClickEvent, cx: &App) {
    if event.modifiers().secondary(cx) {
        open_in_new_tab(location, false, cx);
    } else {
        go(location, cx);
    }
}

/// Goes to a message, wherever it is, and shows which one it is.
pub fn jump(channel: Key, message: Snowflake, cx: &mut App) {
    let list = super::shell(cx).map(|shell| shell.active(cx).read(cx).messages().clone());
    if let Some(list) = list {
        list.update(cx, |list, cx| list.jump(channel, message, cx));
    }
}

/// Every guild, in the order of the rail, folders included.
fn guilds(state: &State) -> Vec<Key> {
    fn add(items: &[RailItem], found: &mut Vec<Key>) {
        for item in items {
            match item {
                RailItem::Guild { key, available: true, .. } => found.push(*key),
                RailItem::Guild { .. } => {}
                RailItem::Folder { guilds, .. } => add(guilds, found),
            }
        }
    }
    let mut found = Vec::new();
    state.rail().iter().for_each(|section| add(&section.items, &mut found));
    found
}

/// The neighbour of `current` in a list, going round.
fn neighbour<T: Copy + PartialEq>(list: &[T], current: Option<T>, step: isize) -> Option<T> {
    let count = list.len() as isize;
    let from = current.and_then(|c| list.iter().position(|x| *x == c));
    let index = match from {
        Some(i) => (i as isize + step).rem_euclid(count),
        None if step > 0 => 0,
        None => count - 1,
    };
    list.get(usize::try_from(index).ok()?).copied()
}

/// The private conversations count as one more guild, the first.
fn next_guild(step: isize, cx: &App) {
    let next = cx.core().read(|s| {
        let all: Vec<_> = std::iter::once(None).chain(guilds(s).into_iter().map(Some)).collect();
        neighbour(&all, Some(s.shown_guild()), step)
    });
    match next {
        Some(Some(guild)) => cx.core().go_to_guild(guild),
        Some(None) => go(Location::Friends, cx),
        None => {}
    }
}

fn next_channel(step: isize, unread: bool, cx: &App) {
    let next = cx.core().read(|s| {
        let current = s.tabs().active().location.channel();
        let wanted = |key: Key, waits: bool| !unread || waits || Some(key) == current;
        let list: Vec<_> = match s.shown_guild() {
            Some(guild) => s
                .channel_rows(guild, false)
                .into_iter()
                .filter(|r| !matches!(r.kind, RowKind::Category { .. }))
                .filter(|r| s.channel(r.key).is_some_and(|c| !c.kind.is_voice()))
                .filter(|r| wanted(r.key, r.badge.mentions > 0 || r.badge.unread && !r.muted))
                .map(|r| r.key)
                .collect(),
            None => s
                .conversations(None)
                .into_iter()
                .filter(|c| wanted(c.key, c.badge.unread && !c.muted))
                .map(|c| c.key)
                .collect(),
        };
        neighbour(&list, current, step).filter(|next| Some(*next) != current)
    });
    if let Some(channel) = next {
        go(Location::Channel(channel), cx);
    }
}

impl super::Shell {
    /// Those that change what is behind do nothing while a page or a dialog hides it.
    pub(super) fn tabs_shortcuts(&self, content: Div, cx: &mut Context<Self>) -> Div {
        use NavigationDirection::{Back, Forward};
        content
            .on_action(self.here(cx, |_, _: &NewTab, _, cx| open_in_new_tab(Location::Friends, true, cx)))
            .on_action(self.here(cx, |_, _: &CloseTab, _, cx| cx.core().tabs(|t| t.close(t.active().id))))
            .on_action(self.here(cx, |_, _: &ReopenTab, _, cx| _ = cx.core().tabs(|t| t.reopen())))
            .on_action(self.here(cx, |_, _: &NextTab, _, cx| cx.core().tabs(|t| t.cycle(1))))
            .on_action(self.here(cx, |_, _: &PreviousTab, _, cx| cx.core().tabs(|t| t.cycle(-1))))
            .on_action(self.here(cx, |_, _: &GoBack, _, cx| cx.core().tabs(|t| t.back())))
            .on_action(self.here(cx, |_, _: &GoForward, _, cx| cx.core().tabs(|t| t.forward())))
            .on_action(self.here(cx, |_, _: &PreviousChannel, _, cx| next_channel(-1, false, cx)))
            .on_action(self.here(cx, |_, _: &NextChannel, _, cx| next_channel(1, false, cx)))
            .on_action(self.here(cx, |_, _: &PreviousUnread, _, cx| next_channel(-1, true, cx)))
            .on_action(self.here(cx, |_, _: &NextUnread, _, cx| next_channel(1, true, cx)))
            .on_action(self.here(cx, |_, _: &PreviousGuild, _, cx| next_guild(-1, cx)))
            .on_action(self.here(cx, |_, _: &NextGuild, _, cx| next_guild(1, cx)))
            .on_action(self.here(cx, |_, _: &MarkGuildRead, _, cx| crate::menus::guild::mark_shown_read(cx)))
            .on_action(|_: &ZoomIn, _, cx| zoom(Some(10), cx))
            .on_action(|_: &ZoomOut, _, cx| zoom(Some(-10), cx))
            .on_action(|_: &ZoomReset, _, cx| zoom(None, cx))
            .on_mouse_down(
                MouseButton::Navigate(Back),
                self.here(cx, |_, _: &MouseDownEvent, _, cx| cx.core().tabs(|t| t.back())),
            )
            .on_mouse_down(
                MouseButton::Navigate(Forward),
                self.here(cx, |_, _: &MouseDownEvent, _, cx| cx.core().tabs(|t| t.forward())),
            )
    }
}

fn zoom(step: Option<i32>, cx: &App) {
    cx.core().update_settings(|s| {
        s.zoom = step.map_or(100, |step| (i32::from(s.zoom) + step).clamp(50, 200) as u16);
    });
}

#[cfg(test)]
mod tests {
    use super::neighbour;

    #[test]
    fn lists_go_round() {
        let list = [1, 2, 3];
        assert_eq!(neighbour(&list, Some(3), 1), Some(1));
        assert_eq!(neighbour(&list, Some(1), -1), Some(3));
        assert_eq!(neighbour(&list, None, 1), Some(1));
        assert_eq!(neighbour(&list, None, -1), Some(3));
        assert_eq!(neighbour(&list, Some(9), -1), Some(3));
        assert_eq!(neighbour::<u8>(&[], Some(1), 1), None);
        assert_eq!(neighbour::<u8>(&[], None, -1), None);
    }
}
