//! From the messages in memory to the rows of the list.

use crate::format;
use jiff::civil::Date;
use std::sync::Arc;
use turbocord_core::{
    Snowflake, clock,
    state::{Item, Window},
};
use turbocord_model::{Message, MessageFlags, MessageKind};

/// What identifies a row, whatever happens to its message.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum RowKey {
    /// Above the oldest message: the start of the channel, once reached.
    Start,
    Message(Snowflake),
    /// Ours, known by its nonce until the server gives it an identifier.
    Unsent(String),
}

#[derive(Clone, Debug)]
pub struct Row {
    pub key: RowKey,
    pub item: Arc<Item>,
    /// In Unix milliseconds.
    pub at: u64,
    /// Continues the message above: no avatar nor name.
    pub grouped: bool,
    /// The first of its day.
    pub day: Option<Date>,
    /// Below the "new messages" line.
    pub unread: bool,
    /// Written by someone blocked or ignored: folded.
    pub folded: bool,
    /// The message of a call, with a button below.
    pub button: bool,
}

impl Row {
    /// Whether it must be measured again.
    pub fn differs(&self, other: &Self) -> bool {
        !Arc::ptr_eq(&self.item, &other.item)
            || (self.grouped, self.day, self.unread, self.folded, self.button)
                != (other.grouped, other.day, other.unread, other.folded, other.button)
    }
}

/// Messages of the same person this close to each other are drawn together.
const TOGETHER: u64 = 7 * 60 * 1000;

/// The server's word on when it was written, its identifier otherwise.
pub fn written_at(message: &Message) -> u64 {
    clock::parse_iso(&message.timestamp).unwrap_or_else(|| message.id.timestamp_ms())
}

fn starts_group(message: &Message) -> bool {
    message.kind != MessageKind::Default || !message.message_snapshots.is_empty()
}

fn same_author(a: &Message, b: &Message) -> bool {
    // A webhook can speak under several names.
    a.author.id == b.author.id && a.webhook_id == b.webhook_id && a.author.username == b.author.username
}

pub fn rows(window: &Window, blocked: impl Fn(Snowflake) -> bool) -> Vec<Row> {
    rows_of(window.iter(), window.divider, window.has_older, blocked)
}

fn rows_of<'a>(
    items: impl Iterator<Item = &'a Arc<Item>>,
    divider: Option<Snowflake>,
    has_older: bool,
    blocked: impl Fn(Snowflake) -> bool,
) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    // What was missed may start before the oldest message in memory.
    let mut read_seen = !has_older;
    let mut unread_drawn = false;
    for item in items {
        let message = &item.message;
        let at = written_at(message);
        let key = match (&message.nonce, item.is_pending()) {
            (Some(nonce), true) => RowKey::Unsent(nonce.clone()),
            _ => RowKey::Message(message.id),
        };
        let day = format::local(at).date();
        let new = divider.is_some_and(|d| message.id > d) && !item.is_pending();
        let unread = new && read_seen && !unread_drawn;
        unread_drawn |= new;
        read_seen |= !new;
        let folded = blocked(message.author.id);
        let above = rows.last();
        let new_day = above.is_none_or(|a| format::local(a.at).date() != day);
        let grouped = above.is_some_and(|a| {
            let former = &a.item.message;
            !new_day
                && !unread
                && !folded
                && !a.folded
                && !starts_group(message)
                && matches!(former.kind, MessageKind::Default | MessageKind::Reply)
                && same_author(former, message)
                && former.flags.contains(MessageFlags::EPHEMERAL) == message.flags.contains(MessageFlags::EPHEMERAL)
                && at.saturating_sub(a.at) < TOGETHER
        });
        rows.push(Row {
            key,
            item: item.clone(),
            at,
            grouped,
            day: new_day.then_some(day),
            unread,
            folded,
            button: false,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_core::state::Delivery;

    const MINUTE: u64 = 60_000;
    /// Noon, so that a few minutes never change the day.
    const NOON: u64 = 1_780_000_000_000 / 86_400_000 * 86_400_000 + 12 * 3_600_000;

    fn message(minutes: u64, author: u64, kind: MessageKind) -> Item {
        let at = NOON + minutes * MINUTE;
        let mut message = Message { id: Snowflake::from_timestamp_ms(at), kind, ..Default::default() };
        message.id.0 += author;
        message.author.id = Snowflake(author);
        message.timestamp = clock::to_iso(at);
        Item { message, ..Default::default() }
    }

    /// A row for each message, without going through a core.
    fn build(items: Vec<Item>, divider: Option<Snowflake>, has_older: bool) -> Vec<Row> {
        let items: Vec<_> = items.into_iter().map(Arc::new).collect();
        rows_of(items.iter(), divider, has_older, |id| id == Snowflake(9))
    }

    #[test]
    fn close_messages_of_one_person_are_grouped() {
        let default = MessageKind::Default;
        let rows = build(
            vec![
                message(0, 1, default),
                message(1, 1, default),
                message(9, 1, default),
                message(10, 2, default),
                message(11, 2, MessageKind::Reply),
                message(12, 2, default),
                message(13, 2, MessageKind::UserJoin),
                message(14, 2, default),
                message(15, 9, default),
                message(16, 9, default),
                message(24 * 60, 9, default),
            ],
            None,
            false,
        );
        let grouped: Vec<_> = rows.iter().map(|r| r.grouped).collect();
        assert_eq!(grouped, [false, true, false, false, false, true, false, false, false, false, false]);
        assert!(rows[8].folded && !rows[7].folded);
        let days: Vec<_> = rows.iter().map(|r| r.day.is_some()).collect();
        assert_eq!(days.iter().filter(|d| **d).count(), 2, "two days");
        assert!(days[0] && days[10]);
    }

    #[test]
    fn the_unread_line_is_drawn_once_and_only_when_it_is_known() {
        let default = MessageKind::Default;
        let items = || vec![message(0, 1, default), message(1, 1, default), message(2, 1, default)];
        let divider = Some(items()[0].message.id);
        let unread = |rows: &[Row]| rows.iter().map(|r| r.unread).collect::<Vec<_>>();
        let rows = build(items(), divider, true);
        assert_eq!(unread(&rows), [false, true, false]);
        assert!(!rows[1].grouped, "the line separates");
        // Everything in memory is new, and there is more above: the line is further up.
        assert_eq!(unread(&build(items(), Some(Snowflake(1)), true)), [false; 3]);
        assert_eq!(unread(&build(items(), Some(Snowflake(1)), false)), [true, false, false]);
    }

    #[test]
    fn unsent_messages_are_known_by_their_nonce() {
        let mut item = message(0, 1, MessageKind::Default);
        item.message.nonce = Some("abc".into());
        let id = item.message.id;
        assert_eq!(build(vec![item.clone()], None, false)[0].key, RowKey::Message(id));
        item.delivery = Delivery::Sending(Default::default());
        assert_eq!(build(vec![item], None, false)[0].key, RowKey::Unsent("abc".into()));
    }
}
