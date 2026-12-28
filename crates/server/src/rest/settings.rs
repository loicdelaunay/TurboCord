//! Preferences: notifications, and what clients keep on the server.

use super::{In, P};
use crate::{
    app::{App, Tx},
    auth::Login,
    error::{Error, Result},
    hub::Audience,
    id::{iso, now_ms, parse_iso},
    store::{self, RowExt, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::State,
    routing::{get, patch},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use rusqlite::Connection;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};
use std::{collections::HashMap, sync::Arc};
use turbocord_model::{double_option, *};

const MAX_OVERRIDES: usize = 2000;
const MAX_PREFERENCES: usize = 64 << 10;
/// The row of `settings_proto` holding [`preferences`], in JSON.
const PREFERENCES: u8 = 0;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/users/@me/guilds/{id}/settings", patch(edit_notifications))
        .route("/users/@me/guilds/settings", patch(edit_all_notifications))
        .route("/users/@me/settings", get(read_preferences).patch(edit_preferences))
        .route("/users/@me/settings-proto/{kind}", get(read_proto).patch(edit_proto))
}

// ---- Notifications --------------------------------------------------------

/// Kept as JSON, one document per guild.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    guild_id: Option<Snowflake>,
    level: NotificationLevel,
    suppress_everyone: bool,
    suppress_roles: bool,
    #[serde(flatten)]
    mute: Mute,
    channels: Vec<StoredChannel>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct StoredChannel {
    id: Snowflake,
    level: NotificationLevel,
    #[serde(flatten)]
    mute: Mute,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Mute {
    muted: bool,
    /// Milliseconds since the Unix epoch; without an end when absent.
    until: Option<u64>,
    /// What the user chose, in seconds.
    window: Option<i64>,
}

impl Mute {
    /// Whether it still applies, and until when.
    fn now(&self) -> bool {
        self.muted && self.until.is_none_or(|t| t > now_ms())
    }

    fn apply(&mut self, muted: Option<bool>, config: Option<Option<MuteEnd>>) {
        self.muted = muted.unwrap_or(self.muted);
        if let Some(config) = config {
            self.window = config.as_ref().and_then(|c| c.selected_time_window);
            self.until = config.and_then(|c| parse_iso(&c.end_time?));
        }
    }
}

impl Stored {
    fn shown(&self) -> GuildNotificationSettings {
        // Older versions of this server did not keep what the user chose.
        let end = |m: &Mute| {
            let until = m.until.filter(|_| m.now())?;
            Some(MuteEnd { end_time: Some(iso(until)), selected_time_window: m.window })
        };
        let channel = |c: &StoredChannel| ChannelNotificationSettings {
            channel_id: c.id,
            message_notifications: c.level,
            muted: c.mute.now(),
            mute_config: end(&c.mute),
        };
        GuildNotificationSettings {
            guild_id: self.guild_id,
            muted: self.mute.now(),
            mute_config: end(&self.mute),
            message_notifications: self.level,
            suppress_everyone: self.suppress_everyone,
            suppress_roles: self.suppress_roles,
            channel_overrides: self.channels.iter().map(channel).collect(),
        }
    }
}

fn stored(conn: &Connection, user: Snowflake) -> anyhow::Result<Vec<Stored>> {
    let all: Vec<String> =
        conn.all("SELECT settings FROM notification_settings WHERE user_id = ?", [user.db()], |r| r.get(0))?;
    Ok(all.iter().filter_map(|s| serde_json::from_str(s).ok()).collect())
}

pub fn notifications(conn: &Connection, user: Snowflake) -> anyhow::Result<Vec<GuildNotificationSettings>> {
    Ok(stored(conn, user)?.iter().map(Stored::shown).collect())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Edit {
    muted: Option<bool>,
    #[serde(deserialize_with = "double_option")]
    mute_config: Option<Option<MuteEnd>>,
    message_notifications: Option<NotificationLevel>,
    suppress_everyone: Option<bool>,
    suppress_roles: Option<bool>,
    #[serde(deserialize_with = "overrides")]
    channel_overrides: Vec<EditChannel>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EditChannel {
    channel_id: Snowflake,
    muted: Option<bool>,
    #[serde(deserialize_with = "double_option")]
    mute_config: Option<Option<MuteEnd>>,
    message_notifications: Option<NotificationLevel>,
}

/// Either a list, or a map by channel.
fn overrides<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<EditChannel>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Shape {
        List(Vec<EditChannel>),
        Map(HashMap<Snowflake, EditChannel>),
    }
    Ok(match Option::deserialize(d)? {
        None => Vec::new(),
        Some(Shape::List(list)) => list,
        Some(Shape::Map(map)) => map.into_iter().map(|(channel_id, e)| EditChannel { channel_id, ..e }).collect(),
    })
}

/// `guild` is absent for direct messages.
fn apply(tx: &mut Tx, me: Snowflake, guild: Option<Snowflake>, e: Edit) -> Result<GuildNotificationSettings> {
    if let Some(id) = guild {
        tx.guild_of(me, id)?;
    }
    let known = stored(tx, me)?.into_iter().find(|s| s.guild_id == guild);
    let mut s = known.unwrap_or(Stored { guild_id: guild, ..Default::default() });
    s.mute.apply(e.muted, e.mute_config);
    s.level = e.message_notifications.unwrap_or(s.level);
    s.suppress_everyone = e.suppress_everyone.unwrap_or(s.suppress_everyone);
    s.suppress_roles = e.suppress_roles.unwrap_or(s.suppress_roles);
    for e in e.channel_overrides {
        let i = s.channels.iter().position(|c| c.id == e.channel_id).unwrap_or_else(|| {
            s.channels.push(StoredChannel { id: e.channel_id, ..Default::default() });
            s.channels.len() - 1
        });
        let channel = &mut s.channels[i];
        channel.mute.apply(e.muted, e.mute_config);
        channel.level = e.message_notifications.unwrap_or(channel.level);
    }
    // An override that overrides nothing need not be kept.
    s.channels.retain(|c| c.mute.now() || c.level != NotificationLevel::Inherit);
    if s.channels.len() > MAX_OVERRIDES {
        return Err(Error::INVALID_FORM);
    }
    tx.run(
        "INSERT INTO notification_settings (user_id, guild_id, settings) VALUES (?, ?, ?)
         ON CONFLICT DO UPDATE SET settings = excluded.settings",
        (me.db(), guild.unwrap_or_default().db(), serde_json::to_string(&s)?),
    )?;
    let shown = s.shown();
    tx.emit(Audience::user(me), "USER_GUILD_SETTINGS_UPDATE", &shown)?;
    Ok(shown)
}

fn guild_key(key: &str) -> Result<Option<Snowflake>> {
    match key {
        "@me" | "0" | "null" => Ok(None),
        id => id.parse().map(Some).map_err(|_| Error::UNKNOWN_GUILD),
    }
}

async fn edit_notifications(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<String>,
    In(e): In<Edit>,
) -> Result<Json<GuildNotificationSettings>> {
    let guild = guild_key(&id)?;
    app.write(move |tx| apply(tx, me.user, guild, e).map(Json)).await
}

#[derive(Deserialize)]
struct EditAll {
    guilds: HashMap<String, Edit>,
}

async fn edit_all_notifications(
    State(app): State<Arc<App>>,
    me: Login,
    In(e): In<EditAll>,
) -> Result<Json<Vec<GuildNotificationSettings>>> {
    app.write(move |tx| {
        let edit = |(key, e): (String, Edit)| apply(tx, me.user, guild_key(&key)?, e);
        e.guilds.into_iter().map(edit).collect::<Result<_>>().map(Json)
    })
    .await
}

// ---- Preferences ----------------------------------------------------------

fn load(conn: &Connection, user: Snowflake, kind: u8) -> anyhow::Result<Vec<u8>> {
    let sql = "SELECT data FROM settings_proto WHERE user_id = ? AND kind = ?";
    Ok(conn.one(sql, (user.db(), kind), |r| r.get(0))?.unwrap_or_default())
}

fn save(conn: &Connection, user: Snowflake, kind: u8, data: &[u8]) -> Result<()> {
    conn.run(
        "INSERT INTO settings_proto (user_id, kind, data) VALUES (?, ?, ?)
         ON CONFLICT DO UPDATE SET data = excluded.data",
        (user.db(), kind, data),
    )?;
    Ok(())
}

/// Status, guild folders, language...: whatever clients put there.
pub fn preferences(conn: &Connection, user: Snowflake) -> anyhow::Result<Map<String, Value>> {
    Ok(serde_json::from_slice(&load(conn, user, PREFERENCES)?).unwrap_or_default())
}

/// The part of the preferences that this server applies itself.
fn privacy(conn: &Connection, user: Snowflake) -> Result<UserSettings> {
    let mut all = preferences(conn, user)?;
    // One unreadable field must not turn the protection off for the others.
    let kept = ["restricted_guilds", "default_guilds_restricted", "friend_source_flags"];
    let kept = kept.into_iter().filter_map(|key| Some((key.to_owned(), all.remove(key)?)));
    Ok(serde_json::from_value(Value::Object(kept.collect())).unwrap_or_default())
}

/// Whether `from` may start a conversation with `to`: a friend, or a member of a
/// guild from where `to` accepts messages.
pub fn accepts_messages(conn: &Connection, from: Snowflake, to: Snowflake) -> Result<bool> {
    if store::relationship(conn, to, from)?.is_some_and(|r| r.kind == RelationshipKind::Friend) {
        return Ok(true);
    }
    let restricted = privacy(conn, to)?.restricted_guilds;
    let shared = conn.all(
        "SELECT a.guild_id FROM members a JOIN members b USING (guild_id) WHERE a.user_id = ? AND b.user_id = ?",
        [from.db(), to.db()],
        |r| r.id(0),
    )?;
    // Without a guild in common, they met in a group: nothing was said against it.
    Ok(shared.is_empty() || shared.iter().any(|g| !restricted.contains(g)))
}

/// Whether `from` may ask `to` to be a friend.
pub fn accepts_requests(conn: &Connection, from: Snowflake, to: Snowflake) -> Result<bool> {
    let sources = privacy(conn, to)?.friend_source_flags.unwrap_or_default();
    if sources.all || sources.mutual_guilds && store::share_a_guild(conn, from, to)? {
        return Ok(true);
    }
    let friends = "SELECT 1 FROM relationships a JOIN relationships b USING (other_id)
                   WHERE a.user_id = ? AND b.user_id = ? AND a.kind = 1 AND b.kind = 1";
    Ok(sources.mutual_friends && conn.exists(friends, [from.db(), to.db()])?)
}

/// Someone who wants no messages from new guilds joined one.
pub fn restrict_joined(tx: &mut Tx, user: Snowflake, guild: Snowflake) -> Result<()> {
    let mut known = privacy(tx, user)?;
    if !known.default_guilds_restricted || known.restricted_guilds.contains(&guild) {
        return Ok(());
    }
    known.restricted_guilds.push(guild);
    let change = Map::from_iter([("restricted_guilds".to_owned(), json!(known.restricted_guilds))]);
    change_preferences(tx, user, change).map(|_| ())
}

fn change_preferences(tx: &mut Tx, user: Snowflake, changes: Map<String, Value>) -> Result<Map<String, Value>> {
    let mut all = preferences(tx, user)?;
    all.extend(changes.clone());
    let data = serde_json::to_vec(&all)?;
    if data.len() > MAX_PREFERENCES {
        return Err(Error::TOO_LARGE);
    }
    save(tx, user, PREFERENCES, &data)?;
    tx.emit(Audience::user(user), "USER_SETTINGS_UPDATE", &changes)?;
    Ok(all)
}

async fn read_preferences(State(app): State<Arc<App>>, me: Login) -> Result<Json<Map<String, Value>>> {
    app.read(move |cx| Ok(Json(preferences(cx, me.user)?))).await
}

async fn edit_preferences(
    State(app): State<Arc<App>>,
    me: Login,
    In(changes): In<Map<String, Value>>,
) -> Result<Json<Map<String, Value>>> {
    app.write(move |tx| change_preferences(tx, me.user, changes).map(Json)).await
}

/// The preferences of official clients, opaque here.
pub fn proto(conn: &Connection, user: Snowflake, kind: u8) -> anyhow::Result<String> {
    Ok(BASE64_STANDARD.encode(load(conn, user, kind)?))
}

fn check_kind(kind: u8) -> Result<()> {
    if (1..=3).contains(&kind) { Ok(()) } else { Err(Error::NOT_FOUND) }
}

async fn read_proto(State(app): State<Arc<App>>, me: Login, P(kind): P<u8>) -> Result<Json<Value>> {
    check_kind(kind)?;
    app.read(move |cx| Ok(Json(json!({"settings": proto(cx, me.user, kind)?})))).await
}

#[derive(Deserialize)]
struct EditProto {
    settings: String,
}

/// Stored as sent. Merging partial updates would need the schema: clients are
/// expected to send everything.
async fn edit_proto(
    State(app): State<Arc<App>>,
    me: Login,
    P(kind): P<u8>,
    In(e): In<EditProto>,
) -> Result<Json<Value>> {
    check_kind(kind)?;
    let invalid = |_| Error::field("settings", "INVALID", "Must be base64.");
    let data = BASE64_STANDARD.decode(&e.settings).map_err(invalid)?;
    app.write(move |tx| {
        save(tx, me.user, kind, &data)?;
        let settings = json!({"type": kind, "proto": e.settings});
        let event = json!({"settings": settings, "partial": false, "updated_at": iso(now_ms())});
        tx.emit(Audience::user(me.user), "USER_SETTINGS_PROTO_UPDATE", &event)?;
        Ok(Json(json!({"settings": e.settings, "out_of_date": false})))
    })
    .await
}
