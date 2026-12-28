//! Preferences: notifications, and what clients keep on the server.

use super::{In, P};
use crate::{
    app::{App, Tx},
    auth::Login,
    error::{Error, Result},
    hub::Audience,
    id::{iso, now_ms, parse_iso},
    store::{Sql, ToDb},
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
}

impl Mute {
    /// Whether it still applies, and until when.
    fn now(&self) -> bool {
        self.muted && self.until.is_none_or(|t| t > now_ms())
    }

    fn apply(&mut self, muted: Option<bool>, config: Option<Option<MuteConfig>>) {
        self.muted = muted.unwrap_or(self.muted);
        if let Some(config) = config {
            self.until = config.and_then(|c| parse_iso(&c.end_time?));
        }
    }
}

impl Stored {
    fn shown(&self) -> GuildNotificationSettings {
        GuildNotificationSettings {
            guild_id: self.guild_id,
            muted: self.mute.now(),
            message_notifications: self.level,
            suppress_everyone: self.suppress_everyone,
            suppress_roles: self.suppress_roles,
            channel_overrides: self
                .channels
                .iter()
                .map(|c| ChannelNotificationSettings {
                    channel_id: c.id,
                    message_notifications: c.level,
                    muted: c.mute.now(),
                })
                .collect(),
        }
    }

    /// With the end of each mute, which the shared types do not have.
    fn payload(&self) -> Result<Value> {
        let end =
            |m: &Mute| m.until.filter(|_| m.now()).map(|t| json!({"end_time": iso(t), "selected_time_window": null}));
        let mut value = serde_json::to_value(self.shown())?;
        value["mute_config"] = json!(end(&self.mute));
        for (i, channel) in self.channels.iter().enumerate() {
            value["channel_overrides"][i]["mute_config"] = json!(end(&channel.mute));
        }
        Ok(value)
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
struct MuteConfig {
    end_time: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Edit {
    muted: Option<bool>,
    #[serde(deserialize_with = "double_option")]
    mute_config: Option<Option<MuteConfig>>,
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
    mute_config: Option<Option<MuteConfig>>,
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
fn apply(tx: &mut Tx, me: Snowflake, guild: Option<Snowflake>, e: Edit) -> Result<Value> {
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
    let payload = s.payload()?;
    tx.emit(Audience::user(me), "USER_GUILD_SETTINGS_UPDATE", &payload)?;
    Ok(payload)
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
) -> Result<Json<Value>> {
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
) -> Result<Json<Vec<Value>>> {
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

async fn read_preferences(State(app): State<Arc<App>>, me: Login) -> Result<Json<Map<String, Value>>> {
    app.read(move |cx| Ok(Json(preferences(cx, me.user)?))).await
}

async fn edit_preferences(
    State(app): State<Arc<App>>,
    me: Login,
    In(changes): In<Map<String, Value>>,
) -> Result<Json<Map<String, Value>>> {
    app.write(move |tx| {
        let mut all = preferences(tx, me.user)?;
        all.extend(changes.clone());
        let data = serde_json::to_vec(&all)?;
        if data.len() > MAX_PREFERENCES {
            return Err(Error::TOO_LARGE);
        }
        save(tx, me.user, PREFERENCES, &data)?;
        tx.emit(Audience::user(me.user), "USER_SETTINGS_UPDATE", &changes)?;
        Ok(Json(all))
    })
    .await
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
