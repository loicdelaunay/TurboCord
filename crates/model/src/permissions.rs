//! Permission bits and the way Discord combines them.

use crate::{Channel, Member, OverwriteKind, Role, Snowflake};
use bitflags::bitflags;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

bitflags! {
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
    pub struct Permissions: u64 {
        const CREATE_INSTANT_INVITE = 1 << 0;
        const KICK_MEMBERS = 1 << 1;
        const BAN_MEMBERS = 1 << 2;
        const ADMINISTRATOR = 1 << 3;
        const MANAGE_CHANNELS = 1 << 4;
        const MANAGE_GUILD = 1 << 5;
        const ADD_REACTIONS = 1 << 6;
        const VIEW_AUDIT_LOG = 1 << 7;
        const PRIORITY_SPEAKER = 1 << 8;
        /// "Video": a camera as well as a screen. Watching only takes [`Self::CONNECT`]. There is
        /// no other bit for either, and everyone has it in a private call.
        const STREAM = 1 << 9;
        const VIEW_CHANNEL = 1 << 10;
        const SEND_MESSAGES = 1 << 11;
        const SEND_TTS_MESSAGES = 1 << 12;
        const MANAGE_MESSAGES = 1 << 13;
        const EMBED_LINKS = 1 << 14;
        const ATTACH_FILES = 1 << 15;
        const READ_MESSAGE_HISTORY = 1 << 16;
        const MENTION_EVERYONE = 1 << 17;
        const USE_EXTERNAL_EMOJIS = 1 << 18;
        const VIEW_GUILD_INSIGHTS = 1 << 19;
        const CONNECT = 1 << 20;
        const SPEAK = 1 << 21;
        const MUTE_MEMBERS = 1 << 22;
        const DEAFEN_MEMBERS = 1 << 23;
        const MOVE_MEMBERS = 1 << 24;
        const USE_VAD = 1 << 25;
        const CHANGE_NICKNAME = 1 << 26;
        const MANAGE_NICKNAMES = 1 << 27;
        const MANAGE_ROLES = 1 << 28;
        const MANAGE_WEBHOOKS = 1 << 29;
        const MANAGE_EXPRESSIONS = 1 << 30;
        const USE_APPLICATION_COMMANDS = 1 << 31;
        const REQUEST_TO_SPEAK = 1 << 32;
        const MANAGE_EVENTS = 1 << 33;
        const MANAGE_THREADS = 1 << 34;
        const CREATE_PUBLIC_THREADS = 1 << 35;
        const CREATE_PRIVATE_THREADS = 1 << 36;
        const USE_EXTERNAL_STICKERS = 1 << 37;
        const SEND_MESSAGES_IN_THREADS = 1 << 38;
        const USE_EMBEDDED_ACTIVITIES = 1 << 39;
        const MODERATE_MEMBERS = 1 << 40;
        const USE_SOUNDBOARD = 1 << 42;
        const CREATE_EXPRESSIONS = 1 << 43;
        const CREATE_EVENTS = 1 << 44;
        const USE_EXTERNAL_SOUNDS = 1 << 45;
        const SEND_VOICE_MESSAGES = 1 << 46;
        const SET_VOICE_CHANNEL_STATUS = 1 << 48;
        const SEND_POLLS = 1 << 49;
        const USE_EXTERNAL_APPS = 1 << 50;
        const PIN_MESSAGES = 1 << 51;
        const BYPASS_SLOWMODE = 1 << 52;
        /// Bits this version does not name survive a round trip.
        const _ = !0;
    }
}

impl Permissions {
    /// What `@everyone` gets in a new guild on the self-hosted server.
    pub const DEFAULT_EVERYONE: Self = Self::CREATE_INSTANT_INVITE
        .union(Self::ADD_REACTIONS)
        .union(Self::VIEW_CHANNEL)
        .union(Self::SEND_MESSAGES)
        .union(Self::EMBED_LINKS)
        .union(Self::ATTACH_FILES)
        .union(Self::READ_MESSAGE_HISTORY)
        .union(Self::USE_EXTERNAL_EMOJIS)
        .union(Self::CONNECT)
        .union(Self::SPEAK)
        .union(Self::STREAM)
        .union(Self::USE_VAD)
        .union(Self::CHANGE_NICKNAME)
        .union(Self::USE_APPLICATION_COMMANDS)
        .union(Self::CREATE_PUBLIC_THREADS)
        .union(Self::SEND_MESSAGES_IN_THREADS)
        .union(Self::SEND_VOICE_MESSAGES)
        .union(Self::SET_VOICE_CHANNEL_STATUS)
        .union(Self::SEND_POLLS);

    /// Guild-wide permissions of a member, before any channel overwrite.
    pub fn in_guild(
        guild_id: Snowflake,
        owner_id: Option<Snowflake>,
        roles: &[Role],
        user_id: Snowflake,
        member_roles: &[Snowflake],
    ) -> Self {
        if owner_id == Some(user_id) {
            return Self::all();
        }
        // The `@everyone` role shares the guild's identifier.
        let base = roles
            .iter()
            .filter(|r| r.id == guild_id || member_roles.contains(&r.id))
            .fold(Self::empty(), |acc, r| acc | r.permissions);
        if base.contains(Self::ADMINISTRATOR) { Self::all() } else { base }
    }

    /// Applies a channel's overwrites, in Discord's order: `@everyone`, then
    /// all roles together, then the member.
    ///
    /// A thread has no overwrites of its own: pass its parent.
    pub fn in_channel(
        self,
        guild_id: Snowflake,
        channel: &Channel,
        user_id: Snowflake,
        member_roles: &[Snowflake],
    ) -> Self {
        if self.contains(Self::ADMINISTRATOR) {
            return Self::all();
        }
        let mut perms = self;
        let (mut role_allow, mut role_deny) = (Self::empty(), Self::empty());
        let mut own = None;
        for o in &channel.permission_overwrites {
            match o.kind {
                OverwriteKind::Role if o.id == guild_id => perms = (perms - o.deny) | o.allow,
                OverwriteKind::Role if member_roles.contains(&o.id) => {
                    role_allow |= o.allow;
                    role_deny |= o.deny;
                }
                OverwriteKind::Member if o.id == user_id => own = Some((o.allow, o.deny)),
                _ => {}
            }
        }
        perms = (perms - role_deny) | role_allow;
        if let Some((allow, deny)) = own {
            perms = (perms - deny) | allow;
        }
        // Without access to the channel nothing else applies there.
        if !perms.contains(Self::VIEW_CHANNEL) {
            return Self::empty();
        }
        perms
    }

    /// Convenience for callers holding a full [`Member`].
    pub fn of_member(
        guild_id: Snowflake,
        owner_id: Option<Snowflake>,
        roles: &[Role],
        member: &Member,
        user_id: Snowflake,
    ) -> Self {
        Self::in_guild(guild_id, owner_id, roles, user_id, &member.roles)
    }
}

impl Serialize for Permissions {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.bits())
    }
}

impl<'de> Deserialize<'de> for Permissions {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Same wire format as a snowflake: a decimal string or a number.
        Snowflake::deserialize(d)
            .map(|s| Self::from_bits_retain(s.0))
            .map_err(|_| de::Error::custom("invalid permission bits"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Overwrite;

    const GUILD: Snowflake = Snowflake(1);
    const MOD: Snowflake = Snowflake(2);
    const USER: Snowflake = Snowflake(9);

    fn role(id: Snowflake, permissions: Permissions) -> Role {
        Role { id, permissions, ..Default::default() }
    }

    fn channel(overwrites: Vec<Overwrite>) -> Channel {
        Channel { permission_overwrites: overwrites, ..Default::default() }
    }

    #[test]
    fn owner_and_administrator_bypass_everything() {
        let deny = channel(vec![Overwrite {
            id: GUILD,
            kind: OverwriteKind::Role,
            allow: Permissions::empty(),
            deny: Permissions::all(),
        }]);
        let owner = Permissions::in_guild(GUILD, Some(USER), &[], USER, &[]);
        assert_eq!(owner.in_channel(GUILD, &deny, USER, &[]), Permissions::all());
        let admin = Permissions::in_guild(GUILD, None, &[role(MOD, Permissions::ADMINISTRATOR)], USER, &[MOD]);
        assert_eq!(admin.in_channel(GUILD, &deny, USER, &[MOD]), Permissions::all());
    }

    #[test]
    fn overwrites_apply_everyone_then_roles_then_member() {
        let base = Permissions::VIEW_CHANNEL | Permissions::SEND_MESSAGES;
        let everyone_deny = Overwrite {
            id: GUILD,
            kind: OverwriteKind::Role,
            allow: Permissions::empty(),
            deny: Permissions::SEND_MESSAGES,
        };
        let role_allow = Overwrite {
            id: MOD,
            kind: OverwriteKind::Role,
            allow: Permissions::SEND_MESSAGES,
            deny: Permissions::empty(),
        };
        let member_deny = Overwrite {
            id: USER,
            kind: OverwriteKind::Member,
            allow: Permissions::empty(),
            deny: Permissions::SEND_MESSAGES,
        };
        // The order in which a server lists overwrites must not matter.
        let c = channel(vec![role_allow, everyone_deny]);
        assert!(!base.in_channel(GUILD, &c, USER, &[]).contains(Permissions::SEND_MESSAGES));
        assert!(base.in_channel(GUILD, &c, USER, &[MOD]).contains(Permissions::SEND_MESSAGES));
        let c = channel(vec![member_deny, role_allow, everyone_deny]);
        assert!(!base.in_channel(GUILD, &c, USER, &[MOD]).contains(Permissions::SEND_MESSAGES));
    }

    #[test]
    fn hidden_channel_grants_nothing() {
        let c = channel(vec![Overwrite {
            id: GUILD,
            kind: OverwriteKind::Role,
            allow: Permissions::empty(),
            deny: Permissions::VIEW_CHANNEL,
        }]);
        let base = Permissions::VIEW_CHANNEL | Permissions::SEND_MESSAGES;
        assert_eq!(base.in_channel(GUILD, &c, USER, &[]), Permissions::empty());
    }

    #[test]
    fn unknown_bits_survive() {
        let p: Permissions = serde_json::from_str("\"4611686018427387904\"").unwrap();
        assert_eq!(serde_json::to_string(&p).unwrap(), "\"4611686018427387904\"");
    }
}
