//! Guilds themselves, and their emojis.

use super::{In, MAX_PICTURE_BODY, P, Q, audit, name, text};
use crate::{
    app::{App, Ctx, Tx},
    auth::Login,
    error::{Error, Result},
    hub::Audience,
    id::now_ms,
    limit,
    media::MAX_SIDE,
    store::{self, RowExt, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    routing::{get, patch, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::{audit as action, double_option, *};

/// Bytes. It is kept as it was sent; the others are made smaller.
const MAX_ANIMATED_EMOJI: usize = 256 << 10;
const MAX_EMOJIS: u32 = 250;

pub fn router() -> Router<Arc<App>> {
    let pictures = DefaultBodyLimit::max(MAX_PICTURE_BODY);
    Router::new()
        .route("/guilds", post(create).layer(pictures))
        .route("/guilds/{id}", get(read).patch(edit).delete(delete).layer(pictures))
        .route("/guilds/{id}/delete", post(delete))
        .route("/discoverable-guilds", get(directory))
        .route("/users/@me/guilds", get(mine))
        .route("/guilds/{id}/emojis", get(emojis).post(create_emoji).layer(pictures))
        .route("/guilds/{id}/emojis/{emoji}", patch(edit_emoji).delete(delete_emoji))
}

/// A guild without what must be filtered for each member.
fn reply(cx: &Ctx, id: Snowflake) -> Result<Json<Guild>> {
    store::guild(cx, id)?.map(Json).ok_or(Error::UNKNOWN_GUILD)
}

#[derive(Deserialize)]
struct NewGuild {
    name: String,
    #[serde(default)]
    icon: Option<String>,
}

async fn create(State(app): State<Arc<App>>, me: Login, In(new): In<NewGuild>) -> Result<(StatusCode, Json<Guild>)> {
    app.limits.check(limit::CREATE_GUILD, me.user)?;
    let name = name("name", &new.name, 100)?;
    let icon = app.read_picture_change("icon", Some(new.icon)).await?.flatten();
    app.write(move |tx| {
        let owned: u32 = tx.value("SELECT count(*) FROM guilds WHERE owner_id = ?", [me.user.db()])?;
        if owned >= tx.app.config.limits.guilds_per_user {
            return Err(Error::TOO_MANY_GUILDS);
        }
        let id = create_guild(tx, me.user, &name)?;
        if let Some(icon) = &icon {
            tx.set_picture("guilds", "icon", id, Some(icon))?;
        }
        let state = crate::guild::GuildState::load(tx, id)?.ok_or(Error::UNKNOWN_GUILD)?;
        tx.emit(Audience::user(me.user), "GUILD_CREATE", &guild_create(tx, &state, me.user)?)?;
        Ok((StatusCode::CREATED, reply(tx, id)?))
    })
    .await
}

/// The guild with its default role, and a first channel of each kind in a category of its own.
pub fn create_guild(tx: &mut Tx, owner: Snowflake, name: &str) -> Result<Snowflake> {
    let ids = &tx.app.ids;
    let (id, category, channel) = (ids.next(), ids.next(), ids.next());
    tx.run(
        "INSERT INTO guilds (id, name, owner_id, system_channel_id) VALUES (?, ?, ?, ?)",
        (id.db(), name, owner.db(), channel.db()),
    )?;
    tx.run(
        "INSERT INTO roles (id, guild_id, name, permissions) VALUES (?1, ?1, '@everyone', ?2)",
        [id.db(), Permissions::DEFAULT_EVERYONE.db()],
    )?;
    let insert = "INSERT INTO channels (id, guild_id, kind, name, parent_id) VALUES (?, ?, ?, ?, ?)";
    tx.run(insert, (category.db(), id.db(), ChannelKind::Category.code(), "Text", None::<i64>))?;
    tx.run(insert, (channel.db(), id.db(), ChannelKind::Text.code(), "general", category.db()))?;
    // Not `app.voice`: this also serves on the command line, where nothing listens.
    if tx.app.config.voice.enabled {
        let (category, voice) = (tx.app.ids.next(), tx.app.ids.next());
        tx.run(insert, (category.db(), id.db(), ChannelKind::Category.code(), "Voice", None::<i64>))?;
        tx.run(insert, (voice.db(), id.db(), ChannelKind::Voice.code(), "General", category.db()))?;
    }
    tx.run(
        "INSERT INTO members (guild_id, user_id, joined_at) VALUES (?, ?, ?)",
        [id.db(), owner.db(), now_ms().db()],
    )?;
    tx.touch(id);
    Ok(id)
}

/// `GUILD_CREATE` as `user` must receive it.
pub fn guild_create(cx: &Ctx, state: &crate::guild::GuildState, user: Snowflake) -> Result<Guild> {
    let mut guild = crate::gateway::visible_guild(cx, state, user)?.ok_or(Error::UNKNOWN_GUILD)?;
    guild.members = store::member(cx, state.id, user)?.into_iter().collect();
    let talking = crate::gateway::people_in_voice(cx, Some(&guild))?;
    guild.members.extend(talking.into_iter().filter(|m| m.id() != Some(user)));
    guild.presences = cx.app.hub.presences(state.members.keys().copied());
    Ok(guild)
}

async fn read(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Guild>> {
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        reply(cx, id)
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Directory {
    query: String,
    offset: u32,
    limit: Option<u32>,
}

/// The guilds that chose to be found, most people first.
async fn directory(State(app): State<Arc<App>>, me: Login, Q(q): Q<Directory>) -> Result<Json<Value>> {
    app.limits.check(limit::SEARCH, me.user)?;
    app.read(move |cx| {
        let filter = "listed = 1 AND instr(fold(name || ' ' || coalesce(description, '')), fold(?1)) > 0";
        let query = q.query.trim();
        let total: u32 = cx.value(&format!("SELECT count(*) FROM guilds WHERE {filter}"), [query])?;
        let sql = format!(
            "SELECT id FROM guilds WHERE {filter}
             ORDER BY (SELECT count(*) FROM members WHERE guild_id = guilds.id) DESC, id LIMIT ?2 OFFSET ?3"
        );
        let limit = q.limit.unwrap_or(24).clamp(1, 48);
        let ids = cx.all(&sql, (query, limit, q.offset.min(10_000)), |r| r.id(0))?;
        let shown = |id: Snowflake| {
            let g = store::guild(cx, id)?.ok_or(Error::UNKNOWN_GUILD)?;
            let online = cx.app.hub.presences(cx.guild(id)?.members.keys().copied()).len();
            Ok(json!({
                "id": id, "name": g.name, "icon": g.icon, "banner": g.banner, "description": g.description,
                "features": g.features, "approximate_member_count": g.member_count,
                "approximate_presence_count": online,
            }))
        };
        let guilds = ids.into_iter().map(shown).collect::<Result<Vec<Value>>>()?;
        Ok(Json(json!({ "guilds": guilds, "total": total, "offset": q.offset, "limit": limit })))
    })
    .await
}

async fn mine(State(app): State<Arc<App>>, me: Login) -> Result<Json<Vec<Value>>> {
    app.read(move |cx| {
        let ids =
            cx.all("SELECT guild_id FROM members WHERE user_id = ? ORDER BY joined_at", [me.user.db()], |r| r.id(0))?;
        ids.into_iter()
            .map(|id| {
                let state = cx.guild_of(me.user, id)?;
                let g = store::guild(cx, id)?.ok_or(Error::UNKNOWN_GUILD)?;
                Ok(json!({
                    "id": id, "name": g.name, "icon": g.icon, "banner": g.banner, "owner": state.owner == me.user,
                    "permissions": state.permissions(me.user), "features": g.features,
                    "approximate_member_count": g.member_count,
                }))
            })
            .collect::<Result<_>>()
            .map(Json)
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EditGuild {
    name: Option<String>,
    #[serde(deserialize_with = "double_option")]
    icon: Option<Option<String>>,
    #[serde(deserialize_with = "double_option")]
    banner: Option<Option<String>>,
    #[serde(deserialize_with = "double_option")]
    description: Option<Option<String>>,
    #[serde(deserialize_with = "double_option")]
    system_channel_id: Option<Option<Snowflake>>,
    #[serde(deserialize_with = "double_option")]
    rules_channel_id: Option<Option<Snowflake>>,
    owner_id: Option<Snowflake>,
    default_message_notifications: Option<NotificationLevel>,
    verification_level: Option<u8>,
    /// Only [`store::LISTED`] can be there or not.
    features: Option<Vec<String>>,
}

async fn edit(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(e): In<EditGuild>,
) -> Result<Json<Guild>> {
    // Before decoding pictures, which costs more.
    let user = me.user;
    app.read(move |cx| cx.guild_with(user, id, Permissions::MANAGE_GUILD).map(|_| ())).await?;
    let new_name = e.name.map(|n| name("name", &n, 100)).transpose()?;
    let description = e.description.map(|d| text("description", d, 300)).transpose()?;
    if e.default_message_notifications.is_some_and(|l| l.code() > 1) {
        return Err(Error::field("default_message_notifications", "BASE_TYPE_CHOICES", "Must be 0 or 1."));
    }
    // Neither e-mail addresses nor phone numbers are verified here.
    if e.verification_level.is_some_and(|l| ![0, 2, 3].contains(&l)) {
        return Err(Error::field("verification_level", "BASE_TYPE_CHOICES", "Must be 0, 2 or 3 on this server."));
    }
    let icon = app.read_picture_change("icon", e.icon).await?;
    let banner = app.read_picture_change("banner", e.banner).await?;
    app.write(move |tx| {
        let guild = tx.guild_with(me.user, id, Permissions::MANAGE_GUILD)?;
        let old = store::guild(tx, id)?;
        if let Some(name) = new_name {
            tx.run("UPDATE guilds SET name = ? WHERE id = ?", (name, id.db()))?;
        }
        if let Some(d) = description {
            tx.run("UPDATE guilds SET description = ? WHERE id = ?", (d, id.db()))?;
        }
        for (column, channel) in [("system_channel_id", e.system_channel_id), ("rules_channel_id", e.rules_channel_id)]
        {
            let Some(channel) = channel else { continue };
            if channel.is_some_and(|c| guild.channels.get(&c).is_none_or(|c| c.kind != ChannelKind::Text)) {
                return Err(Error::UNKNOWN_CHANNEL);
            }
            tx.run(&format!("UPDATE guilds SET {column} = ? WHERE id = ?"), (channel.map(ToDb::db), id.db()))?;
        }
        for (column, picture) in [("icon", &icon), ("banner", &banner)] {
            if let Some(picture) = picture {
                tx.set_picture("guilds", column, id, picture.as_ref())?;
            }
        }
        if let Some(level) = e.default_message_notifications {
            tx.run("UPDATE guilds SET notifications = ? WHERE id = ?", (level.code(), id.db()))?;
        }
        if let Some(level) = e.verification_level {
            tx.run("UPDATE guilds SET verification = ? WHERE id = ?", (level, id.db()))?;
        }
        if let Some(features) = &e.features {
            let listed = features.iter().any(|f| f == store::LISTED);
            tx.run("UPDATE guilds SET listed = ? WHERE id = ?", (listed, id.db()))?;
        }
        if let Some(owner) = e.owner_id.filter(|o| *o != guild.owner) {
            if guild.owner != me.user {
                return Err(Error::MISSING_PERMISSIONS);
            }
            tx.require_mfa(&me)?;
            if !guild.members.contains_key(&owner) {
                return Err(Error::UNKNOWN_MEMBER);
            }
            tx.run("UPDATE guilds SET owner_id = ? WHERE id = ?", [owner.db(), id.db()])?;
        }
        tx.touch(id);
        let reply = reply(tx, id)?;
        tx.audit_change(&me, id, (action::GUILD_UPDATE, audit::GUILD), id, old.as_ref(), Some(&reply.0))?;
        tx.emit(Audience::Guild(id), "GUILD_UPDATE", &reply.0)?;
        Ok(reply)
    })
    .await
}

async fn delete(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<StatusCode> {
    app.write(move |tx| {
        if tx.guild_of(me.user, id)?.owner != me.user {
            return Err(Error::MISSING_PERMISSIONS);
        }
        tx.require_mfa(&me)?;
        let members = tx.all("SELECT user_id FROM members WHERE guild_id = ?", [id.db()], |r| r.id(0))?;
        let blobs = tx.blobs("m.channel_id IN (SELECT id FROM channels WHERE guild_id = ?)", [id.db()])?;
        tx.run(
            "DELETE FROM images WHERE owner_id = ?1 OR owner_id IN
             (SELECT id FROM emojis WHERE guild_id = ?1 UNION ALL SELECT id FROM webhooks WHERE guild_id = ?1
              UNION ALL SELECT id FROM roles WHERE guild_id = ?1 UNION ALL SELECT id FROM stickers WHERE guild_id = ?1
              UNION ALL SELECT id FROM scheduled_events WHERE guild_id = ?1)",
            [id.db()],
        )?;
        tx.run("DELETE FROM notification_settings WHERE guild_id = ?", [id.db()])?;
        tx.run("DELETE FROM guilds WHERE id = ?", [id.db()])?;
        tx.release(blobs)?;
        tx.touch(id);
        let event = gateway::GuildDelete { id, unavailable: false };
        tx.emit(Audience::Users(members), "GUILD_DELETE", &event)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

// ---- Emojis ---------------------------------------------------------------

async fn emojis(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<Emoji>>> {
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        Ok(Json(store::emojis(cx, id)?))
    })
    .await
}

fn emoji_name(name: &str) -> Result<()> {
    if (2..=32).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Ok(());
    }
    Err(Error::field("name", "EMOJI_NAME_INVALID", "Must be 2 to 32 letters, digits or underscores."))
}

fn emojis_changed(tx: &mut Tx, guild_id: Snowflake) -> Result<()> {
    let event = gateway::GuildEmojis { guild_id, emojis: store::emojis(tx, guild_id)? };
    tx.emit(Audience::Guild(guild_id), "GUILD_EMOJIS_UPDATE", &event)
}

#[derive(Deserialize)]
struct NewEmoji {
    name: String,
    image: String,
}

async fn create_emoji(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(new): In<NewEmoji>,
) -> Result<(StatusCode, Json<Emoji>)> {
    emoji_name(&new.name)?;
    let user = me.user;
    app.read(move |cx| cx.guild_with(user, id, Permissions::MANAGE_EXPRESSIONS).map(|_| ())).await?;
    let picture = app.read_picture("image", new.image, MAX_SIDE / 8).await?;
    if picture.animated && picture.size() > MAX_ANIMATED_EMOJI {
        return Err(Error::field("image", "BINARY_TYPE_MAX_SIZE", "An animated emoji cannot be larger than 256 KB."));
    }
    app.write(move |tx| {
        tx.guild_with(me.user, id, Permissions::MANAGE_EXPRESSIONS)?;
        if tx.value::<u32>("SELECT count(*) FROM emojis WHERE guild_id = ?", [id.db()])? >= MAX_EMOJIS {
            return Err(Error::TOO_MANY_EMOJIS);
        }
        let emoji = tx.app.ids.next();
        tx.run(
            "INSERT INTO emojis (id, guild_id, name, animated) VALUES (?, ?, ?, ?)",
            (emoji.db(), id.db(), &new.name, picture.animated),
        )?;
        tx.store_picture(emoji, "", &picture)?;
        emojis_changed(tx, id)?;
        let emoji = find_emoji(tx, id, emoji)?;
        audit_emoji(tx, &me, id, action::EMOJI_CREATE, None, Some(&emoji))?;
        Ok((StatusCode::CREATED, Json(emoji)))
    })
    .await
}

fn find_emoji(cx: &Ctx, guild: Snowflake, id: Snowflake) -> Result<Emoji> {
    store::emojis(cx, guild)?.into_iter().find(|e| e.id == Some(id)).ok_or(Error::UNKNOWN_EMOJI)
}

fn audit_emoji(
    tx: &mut Tx,
    me: &Login,
    guild: Snowflake,
    action: u32,
    old: Option<&Emoji>,
    new: Option<&Emoji>,
) -> Result<()> {
    let id = old.or(new).and_then(|e| e.id).unwrap_or_default();
    tx.audit_change(me, guild, (action, audit::EMOJI), id, old, new)
}

#[derive(Deserialize)]
struct EditEmoji {
    name: String,
}

async fn edit_emoji(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, emoji)): P<(Snowflake, Snowflake)>,
    In(e): In<EditEmoji>,
) -> Result<Json<Emoji>> {
    emoji_name(&e.name)?;
    app.write(move |tx| {
        tx.guild_with(me.user, id, Permissions::MANAGE_EXPRESSIONS)?;
        let old = find_emoji(tx, id, emoji)?;
        tx.run("UPDATE emojis SET name = ? WHERE id = ? AND guild_id = ?", (e.name, emoji.db(), id.db()))?;
        emojis_changed(tx, id)?;
        let new = find_emoji(tx, id, emoji)?;
        audit_emoji(tx, &me, id, action::EMOJI_UPDATE, Some(&old), Some(&new))?;
        Ok(Json(new))
    })
    .await
}

async fn delete_emoji(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, emoji)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        tx.guild_with(me.user, id, Permissions::MANAGE_EXPRESSIONS)?;
        let old = find_emoji(tx, id, emoji)?;
        tx.run("DELETE FROM emojis WHERE id = ?", [emoji.db()])?;
        audit_emoji(tx, &me, id, action::EMOJI_DELETE, Some(&old), None)?;
        tx.run("DELETE FROM images WHERE owner_id = ?", [emoji.db()])?;
        tx.app.cache.forget(&emoji.to_string());
        emojis_changed(tx, id)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}
