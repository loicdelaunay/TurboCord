//! The member list, which the server sorts and sends by parts.

use turbocord_model::{
    Channel, Permissions, Snowflake,
    gateway::{MemberListGroup, MemberListItem, MemberListOp},
};

#[derive(Clone, PartialEq, Debug)]
pub enum MemberRow {
    /// `id` is a role, `online` or `offline`.
    Group { id: String, count: u32 },
    /// Found in the members of the guild, and in the users and presences of the instance.
    Member(Snowflake),
}

/// The list of a channel. Channels seen by the same people share one.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct MemberList {
    pub id: String,
    pub member_count: u32,
    pub online_count: u32,
    pub groups: Vec<MemberListGroup>,
    /// By position on screen. `None` for what was not received yet.
    rows: Vec<Option<MemberRow>>,
}

/// Rows held at most; the official client does not go further either.
const MAX_ROWS: usize = 100_000;

impl MemberList {
    /// Total number of lines, headers included.
    pub fn len(&self) -> usize {
        self.groups.iter().map(|g| g.count as usize + 1).sum()
    }

    /// How many people a group has. Discord only says it beside the lines, not in them.
    pub fn count(&self, group: &str) -> u32 {
        self.groups.iter().find(|g| g.id == group).map_or(0, |g| g.count)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn row(&self, index: usize) -> Option<&MemberRow> {
        self.rows.get(index)?.as_ref()
    }

    pub(super) fn members(&self) -> impl Iterator<Item = Snowflake> {
        self.rows.iter().flatten().filter_map(|r| if let MemberRow::Member(id) = r { Some(*id) } else { None })
    }

    fn set(&mut self, index: usize, row: Option<MemberRow>) {
        if index >= MAX_ROWS {
            return;
        }
        if index >= self.rows.len() {
            self.rows.resize(index + 1, None);
        }
        self.rows[index] = row;
    }

    /// `learn` is given the members met, and returns who they are.
    pub(super) fn apply(&mut self, op: MemberListOp, learn: &mut dyn FnMut(MemberListItem) -> Option<MemberRow>) {
        match op {
            MemberListOp::Sync { range: [start, end], items } => {
                let end = (end as usize).min(start as usize + MAX_ROWS);
                let mut items = items.into_iter();
                for index in start as usize..=end {
                    match items.next() {
                        Some(item) => self.set(index, learn(item)),
                        // The list ends before the range does.
                        None => {
                            self.rows.truncate(index);
                            break;
                        }
                    }
                }
            }
            MemberListOp::Insert { index, item } => {
                let row = learn(item);
                let index = index as usize;
                if index < self.rows.len() {
                    self.rows.insert(index, row);
                    self.rows.truncate(MAX_ROWS);
                } else {
                    self.set(index, row);
                }
            }
            MemberListOp::Update { index, item } => {
                let row = learn(item);
                self.set(index as usize, row);
            }
            MemberListOp::Delete { index } => {
                if (index as usize) < self.rows.len() {
                    self.rows.remove(index as usize);
                }
            }
            MemberListOp::Invalidate { range: [start, end] } => {
                for row in self.rows.iter_mut().take(end as usize + 1).skip(start as usize) {
                    *row = None;
                }
            }
        }
    }
}

/// The ranges to subscribe to so that `[first, last]` is complete: whole
/// hundreds, always with the first one, three at most.
pub(crate) fn ranges(first: u32, last: u32) -> Vec<[u32; 2]> {
    let block = |n: u32| [n * 100, n * 100 + 99];
    let (first, last) = (first / 100, last.max(first) / 100);
    let mut blocks = vec![0];
    blocks.extend((first..=last).filter(|n| *n > 0).take(2));
    blocks.into_iter().map(block).collect()
}

/// The identifier Discord gives to the member list of a channel. Not
/// documented: found by the authors of ningen and discord.py-self.
pub(super) fn list_id(channel: &Channel, everyone: Permissions) -> String {
    let view = Permissions::VIEW_CHANNEL;
    let overwrites = &channel.permission_overwrites;
    if everyone.contains(view) && !overwrites.iter().any(|o| o.deny.contains(view)) {
        return "everyone".into();
    }
    let mut parts: Vec<_> = overwrites
        .iter()
        .filter_map(|o| {
            let verb = if o.allow.contains(view) {
                "allow"
            } else if o.deny.contains(view) {
                "deny"
            } else {
                return None;
            };
            Some(format!("{verb}:{}", o.id))
        })
        .collect();
    parts.sort_unstable();
    murmur3(parts.join(",").as_bytes()).to_string()
}

/// MurmurHash3, 32 bits, seed 0.
fn murmur3(data: &[u8]) -> u32 {
    let mix = |k: u32| k.wrapping_mul(0xcc9e_2d51).rotate_left(15).wrapping_mul(0x1b87_3593);
    let (blocks, tail) = data.as_chunks::<4>();
    let mut hash = blocks.iter().fold(0u32, |hash, block| {
        (hash ^ mix(u32::from_le_bytes(*block))).rotate_left(13).wrapping_mul(5).wrapping_add(0xe654_6b64)
    });
    let rest = tail.iter().rev().fold(0u32, |k, byte| k << 8 | u32::from(*byte));
    hash ^= mix(rest) ^ data.len() as u32;
    hash = (hash ^ hash >> 16).wrapping_mul(0x85eb_ca6b);
    hash = (hash ^ hash >> 13).wrapping_mul(0xc2b2_ae35);
    hash ^ hash >> 16
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_model::{Overwrite, OverwriteKind};

    #[test]
    fn murmur3_reference_values() {
        // From the reference implementation's published vectors.
        assert_eq!(murmur3(b""), 0);
        assert_eq!(murmur3(b"test"), 0xba6b_d213);
        assert_eq!(murmur3(b"Hello, world!"), 0xc036_3e43);
    }

    #[test]
    fn list_ids_depend_on_who_sees_the_channel() {
        let view = Permissions::VIEW_CHANNEL;
        let deny = Overwrite { id: Snowflake(1), kind: OverwriteKind::Role, allow: Permissions::empty(), deny: view };
        let open = Channel::default();
        let closed = Channel { permission_overwrites: vec![deny], ..Default::default() };
        assert_eq!(list_id(&open, view), "everyone");
        assert_eq!(list_id(&closed, view), murmur3(b"deny:1").to_string());
    }

    #[test]
    fn operations_move_rows() {
        let mut list = MemberList::default();
        let member = |id: u64| {
            MemberListItem::Member(Box::new(turbocord_model::gateway::MemberListEntry {
                member: turbocord_model::Member { user_id: Some(Snowflake(id)), ..Default::default() },
                presence: None,
            }))
        };
        let mut apply = |op| {
            list.apply(op, &mut |item| match item {
                MemberListItem::Group { id, count } => Some(MemberRow::Group { id, count }),
                MemberListItem::Member(m) => m.member.id().map(MemberRow::Member),
            });
            list.members().map(|s| s.0).collect::<Vec<_>>()
        };
        let group = MemberListItem::Group { id: "online".into(), count: 3 };
        let items = vec![group, member(1), member(2), member(3)];
        assert_eq!(apply(MemberListOp::Sync { range: [0, 99], items }), [1, 2, 3]);
        assert_eq!(apply(MemberListOp::Delete { index: 1 }), [2, 3]);
        assert_eq!(apply(MemberListOp::Insert { index: 1, item: member(9) }), [9, 2, 3]);
        assert_eq!(apply(MemberListOp::Update { index: 2, item: member(5) }), [9, 5, 3]);
        assert_eq!(apply(MemberListOp::Invalidate { range: [2, 99] }), [9]);
        assert_eq!(apply(MemberListOp::Delete { index: 4000 }), [9]);
        assert_eq!(apply(MemberListOp::Sync { range: [0, 99], items: vec![] }), [0u64; 0]);
    }

    #[test]
    fn subscribed_ranges_cover_the_screen() {
        assert_eq!(ranges(0, 30), [[0, 99]]);
        assert_eq!(ranges(90, 130), [[0, 99], [100, 199]]);
        assert_eq!(ranges(290, 310), [[0, 99], [200, 299], [300, 399]]);
    }
}
