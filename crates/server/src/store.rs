//! Reads rows into the types of the protocol.

use crate::{
    id::{iso, now_ms},
    voice::states::BITRATE,
};
use anyhow::Result;
use rusqlite::{Connection, Params, Row, types::FromSql};
use serde::de::DeserializeOwned;
use turbocord_model::*;

/// SQLite integers are signed; every bit pattern survives the trip.
pub trait ToDb {
    fn db(self) -> i64;
}
impl ToDb for Snowflake {
    fn db(self) -> i64 {
        self.0 as i64
    }
}
impl ToDb for Permissions {
    fn db(self) -> i64 {
        self.bits() as i64
    }
}
impl ToDb for u64 {
    fn db(self) -> i64 {
        self as i64
    }
}

pub trait RowExt {
    fn id(&self, i: usize) -> rusqlite::Result<Snowflake>;
    fn opt_id(&self, i: usize) -> rusqlite::Result<Option<Snowflake>>;
    fn date(&self, i: usize) -> rusqlite::Result<Option<String>>;
    fn uint(&self, i: usize) -> rusqlite::Result<u64>;
    /// A column written by this server as JSON; anything unreadable counts as absent.
    fn json<T: DeserializeOwned>(&self, i: usize) -> rusqlite::Result<Option<T>>;
}

impl RowExt for Row<'_> {
    fn id(&self, i: usize) -> rusqlite::Result<Snowflake> {
        self.uint(i).map(Snowflake)
    }
    fn opt_id(&self, i: usize) -> rusqlite::Result<Option<Snowflake>> {
        Ok(self.get::<_, Option<i64>>(i)?.map(|v| Snowflake(v as u64)))
    }
    fn date(&self, i: usize) -> rusqlite::Result<Option<String>> {
        Ok(self.get::<_, Option<i64>>(i)?.map(|v| iso(v as u64)))
    }
    fn uint(&self, i: usize) -> rusqlite::Result<u64> {
        self.get::<_, i64>(i).map(|v| v as u64)
    }
    fn json<T: DeserializeOwned>(&self, i: usize) -> rusqlite::Result<Option<T>> {
        Ok(self.get_ref(i)?.as_str_or_null()?.and_then(|s| serde_json::from_str(s).ok()))
    }
}

/// Every statement goes through the prepared statement cache.
pub trait Sql {
    fn one<T>(
        &self,
        sql: &str,
        params: impl Params,
        f: impl FnMut(&Row) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Option<T>>;
    fn all<T>(
        &self,
        sql: &str,
        params: impl Params,
        f: impl FnMut(&Row) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Vec<T>>;
    fn run(&self, sql: &str, params: impl Params) -> rusqlite::Result<usize>;
    fn value<T: FromSql>(&self, sql: &str, params: impl Params) -> rusqlite::Result<T>;
    fn exists(&self, sql: &str, params: impl Params) -> rusqlite::Result<bool>;
}

impl Sql for Connection {
    fn one<T>(
        &self,
        sql: &str,
        params: impl Params,
        mut f: impl FnMut(&Row) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Option<T>> {
        self.prepare_cached(sql)?.query(params)?.next()?.map(&mut f).transpose()
    }
    fn all<T>(
        &self,
        sql: &str,
        params: impl Params,
        f: impl FnMut(&Row) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Vec<T>> {
        self.prepare_cached(sql)?.query_map(params, f)?.collect()
    }
    fn run(&self, sql: &str, params: impl Params) -> rusqlite::Result<usize> {
        self.prepare_cached(sql)?.execute(params)
    }
    fn value<T: FromSql>(&self, sql: &str, params: impl Params) -> rusqlite::Result<T> {
        self.prepare_cached(sql)?.query_row(params, |r| r.get(0))
    }
    fn exists(&self, sql: &str, params: impl Params) -> rusqlite::Result<bool> {
        self.prepare_cached(sql)?.exists(params)
    }
}

// ---- Users ----------------------------------------------------------------

const USER: &str = "u.id, u.username, u.global_name, u.avatar, u.banner, u.accent_color, u.bio, u.pronouns";

/// `first` is where the [`USER`] columns begin.
fn user_row(r: &Row, first: usize) -> rusqlite::Result<User> {
    Ok(User {
        id: r.id(first)?,
        username: r.get(first + 1)?,
        discriminator: Some("0".into()),
        global_name: r.get(first + 2)?,
        avatar: r.get(first + 3)?,
        banner: r.get(first + 4)?,
        accent_color: r.get(first + 5)?,
        ..Default::default()
    })
}

pub fn user(conn: &Connection, id: Snowflake) -> Result<Option<User>> {
    Ok(conn.one(&format!("SELECT {USER} FROM users u WHERE id = ?"), [id.db()], |r| user_row(r, 0))?)
}

/// With the fields shown on a profile, and the address for the account itself.
pub fn full_user(conn: &Connection, id: Snowflake, own: bool) -> Result<Option<User>> {
    Ok(conn.one(
        &format!("SELECT {USER}, u.email, u.totp IS NOT NULL, u.admin FROM users u WHERE id = ?"),
        [id.db()],
        |r| {
            Ok(User {
                bio: r.get(6)?,
                pronouns: r.get(7)?,
                email: if own { r.get(8)? } else { None },
                premium_type: own.then_some(0),
                mfa_enabled: if own { Some(r.get(9)?) } else { None },
                admin: if own { Some(r.get(10)?) } else { None },
                ..user_row(r, 0)?
            })
        },
    )?)
}

pub fn users(conn: &Connection, ids: &[Snowflake]) -> Result<Vec<User>> {
    ids.iter().filter_map(|id| user(conn, *id).transpose()).collect()
}

// ---- Guilds ---------------------------------------------------------------

/// Without its channels, members and threads.
pub fn guild(conn: &Connection, id: Snowflake) -> Result<Option<Guild>> {
    let sql = "SELECT name, icon, banner, description, owner_id, system_channel_id, rules_channel_id,
                      (SELECT count(*) FROM members WHERE guild_id = g.id), notifications, verification, listed
               FROM guilds g WHERE id = ?";
    let Some(mut guild) = conn.one(sql, [id.db()], |r| {
        Ok(Guild {
            id,
            name: r.get(0)?,
            icon: r.get(1)?,
            banner: r.get(2)?,
            description: r.get(3)?,
            owner_id: r.opt_id(4)?,
            system_channel_id: r.opt_id(5)?,
            rules_channel_id: r.opt_id(6)?,
            member_count: r.uint(7)?,
            default_message_notifications: Some(NotificationLevel::from_code(r.get(8)?)),
            verification_level: Some(r.get(9)?),
            features: if r.get(10)? { vec![LISTED.into()] } else { Vec::new() },
            ..Default::default()
        })
    })?
    else {
        return Ok(None);
    };
    guild.roles = roles(conn, id)?;
    guild.emojis = emojis(conn, id)?;
    guild.stickers = stickers(conn, id)?;
    Ok(Some(guild))
}

/// The feature of the guilds shown in the directory of the server.
pub const LISTED: &str = "DISCOVERABLE";

pub fn roles(conn: &Connection, guild: Snowflake) -> Result<Vec<Role>> {
    Ok(conn.all(
        "SELECT id, name, color, hoist, position, permissions, mentionable, icon, unicode_emoji FROM roles
         WHERE guild_id = ? ORDER BY position, id DESC",
        [guild.db()],
        |r| {
            Ok(Role {
                id: r.id(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                hoist: r.get(3)?,
                position: r.get(4)?,
                permissions: Permissions::from_bits_retain(r.uint(5)?),
                mentionable: r.get(6)?,
                icon: r.get(7)?,
                unicode_emoji: r.get(8)?,
                ..Default::default()
            })
        },
    )?)
}

pub fn emojis(conn: &Connection, guild: Snowflake) -> Result<Vec<Emoji>> {
    Ok(conn.all("SELECT id, name, animated FROM emojis WHERE guild_id = ? ORDER BY id", [guild.db()], |r| {
        Ok(Emoji {
            id: r.opt_id(0)?,
            name: r.get(1)?,
            animated: r.get(2)?,
            available: Some(true),
            ..Default::default()
        })
    })?)
}

pub fn stickers(conn: &Connection, guild: Snowflake) -> Result<Vec<Sticker>> {
    let sql = "SELECT id, name, description, tags, format FROM stickers WHERE guild_id = ? ORDER BY id";
    Ok(conn.all(sql, [guild.db()], |r| {
        Ok(Sticker {
            id: r.id(0)?,
            name: r.get(1)?,
            description: r.get(2)?,
            tags: r.get(3)?,
            format_type: StickerFormat::from_code(r.get(4)?),
            available: Some(true),
        })
    })?)
}

pub fn member(conn: &Connection, guild: Snowflake, user: Snowflake) -> Result<Option<Member>> {
    Ok(members(conn, "m.guild_id = ?1 AND m.user_id = ?2", [guild.db(), user.db()])?.pop())
}

/// `filter` is a condition on `m` (membership) and `u` (user).
pub fn members(conn: &Connection, filter: &str, params: impl Params) -> Result<Vec<Member>> {
    let sql = format!(
        "SELECT {USER}, m.nick, m.joined_at, m.timeout_until,
                (SELECT json_group_array(CAST(role_id AS TEXT)) FROM member_roles
                 WHERE guild_id = m.guild_id AND user_id = m.user_id), m.avatar
         FROM members m JOIN users u ON u.id = m.user_id WHERE {filter}"
    );
    Ok(conn.all(&sql, params, |r| {
        Ok(Member {
            user: Some(user_row(r, 0)?),
            nick: r.get(8)?,
            joined_at: r.date(9)?,
            communication_disabled_until: r.date(10)?,
            roles: r.json(11)?.unwrap_or_default(),
            avatar: r.get(12)?,
            ..Default::default()
        })
    })?)
}

// ---- Channels -------------------------------------------------------------

/// `filter` is a condition on `c`. Conversations come without their recipients.
pub fn channels(conn: &Connection, filter: &str, params: impl Params) -> Result<Vec<Channel>> {
    let sql = format!(
        "SELECT c.id, c.guild_id, c.kind, c.name, c.topic, c.parent_id, c.position, c.nsfw, c.slowmode,
                c.last_message_id, c.icon, c.owner_id, c.message_count, c.available_tags, c.applied_tags,
                c.archived, c.locked, c.archive_after, c.archive_changed,
                CASE WHEN c.kind IN (10, 11, 12) THEN (SELECT count(*) FROM thread_members WHERE channel_id = c.id)
                     ELSE 0 END,
                (SELECT json_group_array(json_object('id', CAST(target_id AS TEXT), 'type', kind,
                        'allow', CAST(allow AS TEXT), 'deny', CAST(deny AS TEXT)))
                 FROM overwrites WHERE channel_id = c.id),
                c.thread_archive_after, c.thread_slowmode, c.sort_order, c.layout, c.default_reaction, c.flags,
                c.bitrate, c.user_limit
         FROM channels c WHERE {filter}"
    );
    Ok(conn.all(&sql, params, |r| {
        let kind = ChannelKind::from_code(r.get(2)?);
        let mut channel = Channel {
            id: r.id(0)?,
            guild_id: r.opt_id(1)?,
            kind,
            name: r.get(3)?,
            topic: r.get(4)?,
            parent_id: r.opt_id(5)?,
            position: r.get(6)?,
            nsfw: r.get(7)?,
            rate_limit_per_user: r.get(8)?,
            last_message_id: r.opt_id(9)?,
            icon: r.get(10)?,
            owner_id: r.opt_id(11)?,
            message_count: r.get(12)?,
            available_tags: r.json(13)?.unwrap_or_default(),
            applied_tags: r.json(14)?.unwrap_or_default(),
            member_count: r.get(19)?,
            permission_overwrites: r.json(20)?.unwrap_or_default(),
            default_auto_archive_duration: r.get(21)?,
            default_thread_rate_limit_per_user: r.get(22)?,
            default_sort_order: r.get(23)?,
            default_forum_layout: r.get(24)?,
            default_reaction_emoji: r.json(25)?,
            flags: ChannelFlags::from_bits_retain(r.uint(26)?),
            bitrate: if kind.is_voice() { r.get::<_, Option<u32>>(27)?.or(Some(BITRATE)) } else { None },
            user_limit: if kind.is_voice() { Some(r.get(28)?) } else { None },
            ..Default::default()
        };
        if kind.is_thread() {
            channel.thread_metadata = Some(thread_metadata(
                r.get(15)?,
                r.get(16)?,
                r.get::<_, Option<u32>>(17)?.unwrap_or(DEFAULT_ARCHIVE_MINUTES),
                r.get::<_, Option<i64>>(18)?.unwrap_or(0) as u64,
                channel.last_message_id.unwrap_or(channel.id),
            ));
        }
        Ok(channel)
    })?)
}

pub const DEFAULT_ARCHIVE_MINUTES: u32 = 4320;

/// A quiet thread becomes archived by the mere passing of time: computing it
/// here spares a timer.
fn thread_metadata(archived: bool, locked: bool, minutes: u32, changed: u64, last: Snowflake) -> ThreadMetadata {
    let expires = last.timestamp_ms().max(changed) + u64::from(minutes) * 60_000;
    let expired = !archived && expires < now_ms();
    ThreadMetadata {
        archived: archived || expired,
        auto_archive_duration: minutes,
        archive_timestamp: Some(iso(if expired { expires } else { changed })),
        locked,
    }
}

pub fn channel(conn: &Connection, id: Snowflake) -> Result<Option<Channel>> {
    Ok(channels(conn, "c.id = ?", [id.db()])?.pop())
}

/// Channels of a guild, without its threads.
pub fn guild_channels(conn: &Connection, guild: Snowflake) -> Result<Vec<Channel>> {
    channels(conn, "c.guild_id = ? AND c.kind NOT IN (10, 11, 12) ORDER BY c.position, c.id", [guild.db()])
}

pub fn recipients(conn: &Connection, channel: Snowflake) -> Result<Vec<Snowflake>> {
    Ok(conn.all("SELECT user_id FROM recipients WHERE channel_id = ?", [channel.db()], |r| r.id(0))?)
}

pub fn nicks(conn: &Connection, channel: Snowflake) -> Result<Vec<ChannelNick>> {
    let sql = "SELECT user_id, nick FROM recipients WHERE channel_id = ? AND nick IS NOT NULL";
    Ok(conn.all(sql, [channel.db()], |r| Ok(ChannelNick { id: r.id(0)?, nick: r.get(1)? }))?)
}

pub fn thread_members(conn: &Connection, thread: Snowflake) -> Result<Vec<Snowflake>> {
    Ok(conn.all("SELECT user_id FROM thread_members WHERE channel_id = ?", [thread.db()], |r| r.id(0))?)
}

// ---- Relations ------------------------------------------------------------

pub fn relationships(conn: &Connection, user: Snowflake) -> Result<Vec<Relationship>> {
    let sql = format!(
        "SELECT {USER}, r.kind, r.nickname, r.since, r.ignored FROM relationships r JOIN users u ON u.id = r.other_id
         WHERE r.user_id = ?"
    );
    Ok(conn.all(&sql, [user.db()], relationship_row)?)
}

pub fn relationship(conn: &Connection, user: Snowflake, other: Snowflake) -> Result<Option<Relationship>> {
    let sql = format!(
        "SELECT {USER}, r.kind, r.nickname, r.since, r.ignored FROM relationships r JOIN users u ON u.id = r.other_id
         WHERE r.user_id = ? AND r.other_id = ?"
    );
    Ok(conn.one(&sql, [user.db(), other.db()], relationship_row)?)
}

fn relationship_row(r: &Row) -> rusqlite::Result<Relationship> {
    let user = user_row(r, 0)?;
    Ok(Relationship {
        id: user.id,
        kind: RelationshipKind::from_code(r.get(8)?),
        nickname: r.get(9)?,
        since: r.date(10)?,
        user_ignored: r.get(11)?,
        user: Some(user),
    })
}

pub fn friends(conn: &Connection, user: Snowflake) -> Result<Vec<Snowflake>> {
    Ok(conn.all("SELECT other_id FROM relationships WHERE user_id = ? AND kind = 1", [user.db()], |r| r.id(0))?)
}

/// Whether an account was deleted, its messages being all that is left.
pub fn is_deleted(conn: &Connection, user: Snowflake) -> Result<bool> {
    Ok(conn.exists("SELECT 1 FROM users WHERE id = ? AND state = 2", [user.db()])?)
}

/// Whether either of them blocked the other.
pub fn blocked(conn: &Connection, a: Snowflake, b: Snowflake) -> Result<bool> {
    Ok(conn.exists(
        "SELECT 1 FROM relationships WHERE kind = 2 AND ((user_id = ?1 AND other_id = ?2) OR (user_id = ?2 AND other_id = ?1))",
        [a.db(), b.db()],
    )?)
}

/// The conversation of two people, whether they see it or closed it.
pub fn conversation_of(conn: &Connection, a: Snowflake, b: Snowflake) -> Result<Option<Snowflake>> {
    Ok(conn.one(
        "SELECT c.id FROM channels c JOIN recipients a ON a.channel_id = c.id JOIN recipients b ON b.channel_id = c.id
         WHERE c.kind = 1 AND a.user_id = ? AND b.user_id = ?",
        [a.db(), b.db()],
        |r| r.id(0),
    )?)
}

pub fn share_a_guild(conn: &Connection, a: Snowflake, b: Snowflake) -> Result<bool> {
    Ok(conn.exists(
        "SELECT 1 FROM members a JOIN members b USING (guild_id) WHERE a.user_id = ? AND b.user_id = ?",
        [a.db(), b.db()],
    )?)
}
