//! Moving channels and categories in the sidebar.

use turbocord_core::{Snowflake, client::ChannelPosition};
use turbocord_model::{Channel, ChannelKind};

/// What a dragged channel is dropped on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    /// Next to another channel, or another category.
    Beside { id: Snowflake, after: bool },
    /// First of a category.
    Into(Snowflake),
}

/// Channels that are spoken in come after the others of their category.
fn group(kind: ChannelKind) -> u8 {
    match kind {
        ChannelKind::Category => 0,
        kind if kind.is_voice() => 2,
        _ => 1,
    }
}

/// The new positions after moving a channel, and nothing when it would not move.
/// `lock` tells whether a channel takes the permissions of its new category.
pub fn drop_on(channels: &[Channel], moved: Snowflake, target: Target, lock: bool) -> Vec<ChannelPosition> {
    let find = |id: Snowflake| channels.iter().find(|c| c.id == id);
    let Some(channel) = find(moved) else { return Vec::new() };
    let category = channel.kind == ChannelKind::Category;
    let (parent, beside) = match target {
        Target::Into(id) if !category && id != moved => (Some(id), None),
        Target::Beside { id, after } if id != moved => {
            let Some(other) = find(id) else { return Vec::new() };
            // A category goes next to the category of the channel it is dropped on.
            let other = match other.parent_id.filter(|_| category).and_then(find) {
                Some(parent) => parent,
                None => other,
            };
            if other.id == moved || category != (other.kind == ChannelKind::Category) {
                return Vec::new();
            }
            (other.parent_id, Some((other.id, after)))
        }
        _ => return Vec::new(),
    };
    // Those it will be among, in the order of the screen.
    let mut siblings: Vec<&Channel> = channels
        .iter()
        .filter(|c| c.id != moved && (c.kind == ChannelKind::Category) == category)
        .filter(|c| category || c.parent_id == parent)
        .collect();
    siblings.sort_by_key(|c| (group(c.kind), c.position, c.id));
    let index = match beside {
        Some((id, after)) => {
            siblings.iter().position(|c| c.id == id).map_or(siblings.len(), |i| i + usize::from(after))
        }
        None => 0,
    };
    siblings.insert(index, channel);
    let changes = channel.parent_id != parent;
    let new = siblings.iter().enumerate().filter_map(|(position, c)| {
        let position = position as i32;
        let is_moved = c.id == moved;
        if c.position == position && !(is_moved && changes) {
            return None;
        }
        Some(ChannelPosition {
            id: c.id,
            position,
            parent_id: (is_moved && changes).then_some(parent),
            lock_permissions: is_moved && changes && lock && parent.is_some(),
        })
    });
    new.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(id: u64, kind: ChannelKind, parent: Option<u64>, position: i32) -> Channel {
        Channel { id: Snowflake(id), kind, parent_id: parent.map(Snowflake), position, ..Default::default() }
    }

    fn guild() -> Vec<Channel> {
        use ChannelKind::{Category, Text, Voice};
        vec![
            channel(1, Category, None, 0),
            channel(2, Category, None, 1),
            channel(10, Text, Some(1), 0),
            channel(11, Text, Some(1), 1),
            channel(12, Voice, Some(1), 2),
            channel(20, Text, Some(2), 0),
        ]
    }

    fn moved(id: u64, target: Target) -> Vec<(u64, i32, Option<Option<u64>>)> {
        let new = drop_on(&guild(), Snowflake(id), target, true);
        new.into_iter().map(|p| (p.id.0, p.position, p.parent_id.map(|p| p.map(|p| p.0)))).collect()
    }

    fn beside(id: u64, after: bool) -> Target {
        Target::Beside { id: Snowflake(id), after }
    }

    #[test]
    fn channels_move_within_their_category() {
        assert_eq!(moved(11, beside(10, false)), [(11, 0, None), (10, 1, None)]);
        assert_eq!(moved(10, beside(11, false)), [], "where it already is");
        assert_eq!(moved(10, beside(10, true)), []);
    }

    #[test]
    fn channels_go_to_another_category() {
        assert_eq!(moved(10, beside(20, true)), [(10, 1, Some(Some(2)))]);
        assert_eq!(moved(10, Target::Into(Snowflake(2))), [(10, 0, Some(Some(2))), (20, 1, None)]);
        let new = drop_on(&guild(), Snowflake(10), Target::Into(Snowflake(2)), true);
        assert_eq!(new.iter().map(|p| p.lock_permissions).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn categories_only_mix_with_categories() {
        assert_eq!(moved(2, beside(1, false)), [(2, 0, None), (1, 1, None)]);
        assert_eq!(moved(1, beside(20, true)), [(2, 0, None), (1, 1, None)], "after the category of that channel");
        assert_eq!(moved(1, beside(10, false)), [], "one of its own");
        assert_eq!(moved(10, beside(1, true)), []);
        assert_eq!(moved(1, Target::Into(Snowflake(2))), []);
    }
}
