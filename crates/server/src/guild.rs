//! What must be known of a guild to decide who may see and do what.

use crate::{
    id::now_ms,
    store::{self, RowExt, Sql, ToDb},
};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashMap;
use turbocord_model::*;

/// An immutable snapshot, replaced as a whole after each change.
pub struct GuildState {
    pub id: Snowflake,
    pub owner: Snowflake,
    pub system_channel: Option<Snowflake>,
    pub roles: Vec<Role>,
    /// Without threads. Counters and last messages date from the snapshot.
    pub channels: HashMap<Snowflake, Channel>,
    pub members: HashMap<Snowflake, MemberState>,
}

pub struct MemberState {
    pub roles: Box<[Snowflake]>,
    timeout_until: u64,
    /// Decided by a moderator, in any voice channel.
    pub mute: bool,
    pub deaf: bool,
    /// In lower case, to sort the member list.
    pub sort_name: Box<str>,
}

/// What remains to a member who was timed out.
const TIMED_OUT: Permissions = Permissions::VIEW_CHANNEL.union(Permissions::READ_MESSAGE_HISTORY);

impl GuildState {
    pub fn load(conn: &Connection, id: Snowflake) -> Result<Option<Self>> {
        let Some((owner, system_channel)) =
            conn.one("SELECT owner_id, system_channel_id FROM guilds WHERE id = ?", [id.db()], |r| {
                Ok((r.id(0)?, r.opt_id(1)?))
            })?
        else {
            return Ok(None);
        };
        let mut roles: HashMap<Snowflake, Vec<Snowflake>> = HashMap::new();
        for (user, role) in
            conn.all("SELECT user_id, role_id FROM member_roles WHERE guild_id = ?", [id.db()], |r| {
                Ok((r.id(0)?, r.id(1)?))
            })?
        {
            roles.entry(user).or_default().push(role);
        }
        let members = conn.all(
            "SELECT m.user_id, coalesce(m.nick, u.global_name, u.username), coalesce(m.timeout_until, 0), m.mute, m.deaf
             FROM members m JOIN users u ON u.id = m.user_id WHERE m.guild_id = ?",
            [id.db()],
            |r| {
                let name = r.get::<_, String>(1)?.to_lowercase();
                Ok((r.id(0)?, name, r.uint(2)?, r.get(3)?, r.get(4)?))
            },
        )?;
        let members = members
            .into_iter()
            .map(|(user, name, timeout_until, mute, deaf)| {
                let roles = roles.remove(&user).unwrap_or_default().into();
                (user, MemberState { roles, timeout_until, mute, deaf, sort_name: name.into() })
            })
            .collect();
        Ok(Some(Self {
            id,
            owner,
            system_channel,
            roles: store::roles(conn, id)?,
            channels: store::guild_channels(conn, id)?.into_iter().map(|c| (c.id, c)).collect(),
            members,
        }))
    }

    /// Guild-wide; empty for someone who is not a member.
    pub fn permissions(&self, user: Snowflake) -> Permissions {
        let Some(m) = self.members.get(&user) else { return Permissions::empty() };
        let perms = Permissions::in_guild(self.id, Some(self.owner), &self.roles, user, &m.roles);
        if m.timeout_until > now_ms() && !perms.contains(Permissions::ADMINISTRATOR) {
            perms & TIMED_OUT
        } else {
            perms
        }
    }

    /// For what asks for no permission that a timeout takes away.
    pub fn is_timed_out(&self, user: Snowflake) -> bool {
        let Some(m) = self.members.get(&user) else { return false };
        let perms = || Permissions::in_guild(self.id, Some(self.owner), &self.roles, user, &m.roles);
        m.timeout_until > now_ms() && !perms().contains(Permissions::ADMINISTRATOR)
    }

    /// Empty when the channel is hidden or does not exist. A thread follows its parent.
    pub fn channel_permissions(&self, user: Snowflake, channel: Snowflake) -> Permissions {
        let (Some(m), Some(c)) = (self.members.get(&user), self.channels.get(&channel)) else {
            return Permissions::empty();
        };
        let base = Permissions::in_guild(self.id, Some(self.owner), &self.roles, user, &m.roles);
        let perms = base.in_channel(self.id, c, user, &m.roles);
        if m.timeout_until > now_ms() && !base.contains(Permissions::ADMINISTRATOR) { perms & TIMED_OUT } else { perms }
    }

    /// A category also shows when one of its channels does.
    pub fn can_see(&self, user: Snowflake, channel: Snowflake) -> bool {
        let sees = |id| self.channel_permissions(user, id).contains(Permissions::VIEW_CHANNEL);
        sees(channel)
            || self.channels.get(&channel).is_some_and(|c| c.kind == ChannelKind::Category)
                && self.channels.values().any(|c| c.parent_id == Some(channel) && sees(c.id))
    }

    /// Position of the highest role. One only acts upon those strictly below.
    pub fn rank(&self, user: Snowflake) -> i32 {
        if user == self.owner {
            return i32::MAX;
        }
        let Some(m) = self.members.get(&user) else { return -1 };
        self.roles.iter().filter(|r| m.roles.contains(&r.id)).map(|r| r.position).max().unwrap_or(0)
    }

    /// The identifier shared by the channels whose member lists are the same,
    /// computed as Discord does so that clients can match it to a channel.
    pub fn list_id(&self, channel: Snowflake) -> String {
        const VIEW: Permissions = Permissions::VIEW_CHANNEL;
        let overwrites = self.channels.get(&channel).map_or(&[][..], |c| &c.permission_overwrites);
        let open = self.roles.iter().any(|r| r.id == self.id && r.permissions.contains(VIEW));
        if open && !overwrites.iter().any(|o| o.deny.contains(VIEW)) {
            return "everyone".into();
        }
        let mut parts: Vec<String> = overwrites
            .iter()
            .filter_map(|o| match (o.allow.contains(VIEW), o.deny.contains(VIEW)) {
                (true, _) => Some(format!("allow:{}", o.id)),
                (_, true) => Some(format!("deny:{}", o.id)),
                _ => None,
            })
            .collect();
        parts.sort_unstable();
        murmur3(parts.join(",").as_bytes()).to_string()
    }
}

/// MurmurHash3, 32 bits, seed 0.
fn murmur3(data: &[u8]) -> u32 {
    let mix = |k: u32| k.wrapping_mul(0xcc9e2d51).rotate_left(15).wrapping_mul(0x1b873593);
    let mut h = 0u32;
    let (words, tail) = data.as_chunks::<4>();
    for word in words {
        h = (h ^ mix(u32::from_le_bytes(*word))).rotate_left(13).wrapping_mul(5).wrapping_add(0xe6546b64);
    }
    let tail = tail.iter().rev().fold(0u32, |k, b| k << 8 | u32::from(*b));
    h ^= mix(tail) ^ data.len() as u32;
    h = (h ^ h >> 16).wrapping_mul(0x85ebca6b);
    h = (h ^ h >> 13).wrapping_mul(0xc2b2ae35);
    h ^ h >> 16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn murmur3_reference_vectors() {
        for (input, hash) in
            [("", 0), ("test", 0xba6bd213), ("Hello, world!", 0xc0363e43), ("aaa", 0xb4d05fb7), ("ab", 0x9bbfd75f)]
        {
            assert_eq!(murmur3(input.as_bytes()), hash, "{input}");
        }
    }
}
