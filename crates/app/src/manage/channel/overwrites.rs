//! The permissions of a channel as they are being changed.

use turbocord_core::Snowflake;
use turbocord_model::{Channel, Overwrite, OverwriteKind, Permissions};

const VIEW: Permissions = Permissions::VIEW_CHANNEL;

/// Whether a permission is given, taken away, or left to the guild.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Deny,
    Inherit,
    Allow,
}

/// Every overwrite of a channel, by role and by member.
#[derive(Clone, Debug, Default)]
pub struct Access(Vec<Overwrite>);

/// Those that say nothing count as absent.
fn is_empty(o: &Overwrite) -> bool {
    (o.allow | o.deny).is_empty()
}

impl Access {
    pub fn of(channel: &Channel) -> Self {
        Self(channel.permission_overwrites.clone())
    }

    pub fn all(&self) -> &[Overwrite] {
        &self.0
    }

    pub fn get(&self, target: Snowflake) -> Option<&Overwrite> {
        self.0.iter().find(|o| o.id == target)
    }

    pub fn add(&mut self, target: Snowflake, kind: OverwriteKind) -> &mut Overwrite {
        let index = self.0.iter().position(|o| o.id == target).unwrap_or_else(|| {
            self.0.push(Overwrite { id: target, kind, ..Default::default() });
            self.0.len() - 1
        });
        &mut self.0[index]
    }

    pub fn remove(&mut self, target: Snowflake) {
        self.0.retain(|o| o.id != target);
    }

    pub fn state(&self, target: Snowflake, bit: Permissions) -> State {
        match self.get(target) {
            Some(o) if o.deny.contains(bit) => State::Deny,
            Some(o) if o.allow.contains(bit) => State::Allow,
            _ => State::Inherit,
        }
    }

    pub fn set(&mut self, target: Snowflake, kind: OverwriteKind, bit: Permissions, state: State) {
        let overwrite = self.add(target, kind);
        overwrite.allow.set(bit, state == State::Allow);
        overwrite.deny.set(bit, state == State::Deny);
    }

    /// Hidden from whoever was not chosen.
    pub fn is_private(&self, everyone: Snowflake) -> bool {
        self.state(everyone, VIEW) == State::Deny
    }

    /// `keep` is given access: ourselves, when nothing else gives it to us.
    pub fn set_private(&mut self, everyone: Snowflake, private: bool, keep: Option<Snowflake>) {
        let state = if private { State::Deny } else { State::Inherit };
        self.set(everyone, OverwriteKind::Role, VIEW, state);
        if let Some(me) = keep.filter(|_| private) {
            self.set(me, OverwriteKind::Member, VIEW, State::Allow);
        }
    }

    /// What to send to go from `before` to this: what to write, what to delete.
    pub fn changes_from(&self, before: &Self) -> (Vec<Overwrite>, Vec<Snowflake>) {
        let write = self.0.iter().filter(|o| match before.get(o.id) {
            Some(old) => (old.allow, old.deny) != (o.allow, o.deny),
            None => !is_empty(o),
        });
        let gone = before.0.iter().filter(|o| self.get(o.id).is_none());
        (write.copied().collect(), gone.map(|o| o.id).collect())
    }

    /// Whether both have the same effects.
    pub fn same(&self, other: &Self) -> bool {
        let within = |a: &Self, b: &Self| {
            a.0.iter()
                .filter(|o| !is_empty(o))
                .all(|o| b.get(o.id).is_some_and(|other| (other.allow, other.deny) == (o.allow, o.deny)))
        };
        within(self, other) && within(other, self)
    }
}

/// For a new private channel: only `chosen` see it, with ourselves.
pub fn private_overwrites(
    everyone: Snowflake,
    me: Option<Snowflake>,
    chosen: &[(Snowflake, OverwriteKind)],
) -> Vec<Overwrite> {
    let mut access = Access::default();
    access.set_private(everyone, true, me);
    for (target, kind) in chosen {
        access.set(*target, *kind, VIEW, State::Allow);
    }
    access.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERYONE: Snowflake = Snowflake(1);
    const CREW: Snowflake = Snowflake(2);
    const ME: Snowflake = Snowflake(9);
    const SEND: Permissions = Permissions::SEND_MESSAGES;

    #[test]
    fn a_permission_has_three_states() {
        let mut access = Access::default();
        assert_eq!(access.state(CREW, SEND), State::Inherit);
        access.set(CREW, OverwriteKind::Role, SEND, State::Allow);
        access.set(CREW, OverwriteKind::Role, VIEW, State::Deny);
        assert_eq!((access.state(CREW, SEND), access.state(CREW, VIEW)), (State::Allow, State::Deny));
        access.set(CREW, OverwriteKind::Role, SEND, State::Deny);
        let overwrite = access.get(CREW).unwrap();
        assert_eq!((overwrite.allow, overwrite.deny), (Permissions::empty(), SEND | VIEW));
    }

    #[test]
    fn only_differences_are_sent() {
        let mut before = Access::default();
        before.set(EVERYONE, OverwriteKind::Role, VIEW, State::Deny);
        before.set(CREW, OverwriteKind::Role, VIEW, State::Allow);
        let mut after = before.clone();
        assert!(after.same(&before));
        after.remove(CREW);
        after.add(ME, OverwriteKind::Member);
        assert_eq!(after.changes_from(&before), (vec![], vec![CREW]), "nothing said of the new one");
        after.set_private(EVERYONE, false, None);
        let (write, _) = after.changes_from(&before);
        assert_eq!((write.len(), write[0].id, is_empty(&write[0])), (1, EVERYONE, true));
        // One that says nothing is like none at all.
        assert!(after.same(&Access::default()));
    }

    #[test]
    fn a_private_channel_stays_open_to_who_makes_it() {
        let made = private_overwrites(EVERYONE, Some(ME), &[(CREW, OverwriteKind::Role)]);
        let access = Access(made);
        assert!(access.is_private(EVERYONE));
        assert_eq!((access.state(ME, VIEW), access.state(CREW, VIEW)), (State::Allow, State::Allow));
    }
}
