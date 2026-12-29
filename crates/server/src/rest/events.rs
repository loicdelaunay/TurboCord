//! Scheduled events of a guild. They all happen somewhere else: those of a voice
//! channel are not offered yet.

use super::{In, MAX_PICTURE_BODY, P, Q, audit, name, text};
use crate::{
    app::{App, Ctx, Tx},
    auth::Login,
    error::{Error, Result},
    guild::GuildState,
    hub::Audience,
    id::{iso, now_ms, parse_iso},
    store::{self, RowExt, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    routing::{get, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::{audit as action, double_option, *};

const MAX_EVENTS: u32 = 100;
/// Those that are over are forgotten after this long.
const KEPT_MS: u64 = 30 * 86_400_000;
const EXTERNAL: u8 = 3;

pub fn router() -> Router<Arc<App>> {
    let pictures = DefaultBodyLimit::max(MAX_PICTURE_BODY);
    Router::new()
        .route("/guilds/{id}/scheduled-events", get(list).post(create).layer(pictures))
        .route("/guilds/{id}/scheduled-events/{event}", get(read).patch(edit).delete(delete).layer(pictures))
        .route("/guilds/{id}/scheduled-events/{event}/users", get(users))
        .route("/guilds/{id}/scheduled-events/{event}/users/@me", put(follow).delete(unfollow))
        .route("/users/@me/scheduled-events", get(followed))
}

/// Events start and end by the mere passing of time: computing it when they are
/// read spares a timer.
fn status(stored: u8, start: u64, end: u64) -> u8 {
    match (stored, now_ms()) {
        (1 | 2, now) if now >= end => 3,
        (1, now) if now >= start => 2,
        _ => stored,
    }
}

fn select(cx: &Ctx, filter: &str, id: Snowflake) -> Result<Vec<ScheduledEvent>> {
    let sql = format!(
        "SELECT id, guild_id, creator_id, name, description, location, start_at, end_at, status, image,
                (SELECT count(*) FROM event_users WHERE event_id = e.id)
         FROM scheduled_events e WHERE {filter} = ? ORDER BY start_at"
    );
    let mut events = cx.all(&sql, [id.db()], |r| {
        let (start, end) = (r.uint(6)?, r.uint(7)?);
        Ok(ScheduledEvent {
            id: r.id(0)?,
            guild_id: r.id(1)?,
            creator_id: r.opt_id(2)?,
            name: r.get(3)?,
            description: r.get(4)?,
            entity_metadata: Some(json!({ "location": r.get::<_, String>(5)? })),
            scheduled_start_time: iso(start),
            scheduled_end_time: Some(iso(end)),
            privacy_level: 2,
            status: status(r.get(8)?, start, end),
            entity_type: EXTERNAL,
            image: r.get(9)?,
            user_count: r.get(10)?,
            ..Default::default()
        })
    })?;
    for event in &mut events {
        event.creator = event.creator_id.map(|id| store::user(cx, id)).transpose()?.flatten();
    }
    Ok(events)
}

/// Those to come and those under way.
pub fn current(cx: &Ctx, guild: Snowflake) -> Result<Vec<ScheduledEvent>> {
    let mut events = select(cx, "guild_id", guild)?;
    events.retain(|e| e.status <= 2);
    Ok(events)
}

fn find(cx: &Ctx, guild: Snowflake, event: Snowflake) -> Result<ScheduledEvent> {
    let found = select(cx, "id", event)?.pop().filter(|e| e.guild_id == guild);
    found.ok_or(Error::UNKNOWN_EVENT)
}

async fn list(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<ScheduledEvent>>> {
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        current(cx, id).map(Json)
    })
    .await
}

async fn read(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, event)): P<(Snowflake, Snowflake)>,
) -> Result<Json<ScheduledEvent>> {
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        find(cx, id, event).map(Json)
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Place {
    location: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Fields {
    name: Option<String>,
    #[serde(deserialize_with = "double_option")]
    description: Option<Option<String>>,
    scheduled_start_time: Option<String>,
    scheduled_end_time: Option<String>,
    entity_type: Option<u8>,
    entity_metadata: Option<Place>,
    #[serde(deserialize_with = "double_option")]
    image: Option<Option<String>>,
    status: Option<u8>,
}

fn may_create(guild: &GuildState, me: Snowflake) -> Result<()> {
    if guild.permissions(me).intersects(Permissions::CREATE_EVENTS | Permissions::MANAGE_EVENTS) {
        Ok(())
    } else {
        Err(Error::MISSING_PERMISSIONS)
    }
}

/// One's own, or any for who manages them.
fn may_edit(guild: &GuildState, me: Snowflake, event: &ScheduledEvent) -> Result<()> {
    if event.creator_id == Some(me) {
        return may_create(guild, me);
    }
    if guild.permissions(me).contains(Permissions::MANAGE_EVENTS) { Ok(()) } else { Err(Error::MISSING_PERMISSIONS) }
}

fn date(field: &'static str, value: Option<&str>) -> Result<Option<u64>> {
    let invalid = || Error::field(field, "DATETIME_INVALID", "Must be a date.");
    value.map(|v| parse_iso(v).ok_or_else(invalid)).transpose()
}

/// Writes what is given, and checks that the whole makes sense.
fn apply(tx: &Tx, event: Snowflake, f: &Fields) -> Result<()> {
    if f.entity_type.is_some_and(|t| t != EXTERNAL) {
        let message = "Events in a voice channel are not offered yet: it must be somewhere else.";
        return Err(Error::field("entity_type", "BASE_TYPE_CHOICES", message));
    }
    let row = event.db();
    if let Some(v) = &f.name {
        tx.run("UPDATE scheduled_events SET name = ? WHERE id = ?", (name("name", v, 100)?, row))?;
    }
    if let Some(v) = f.description.clone() {
        let description = text("description", v, 1000)?;
        tx.run("UPDATE scheduled_events SET description = ? WHERE id = ?", (description, row))?;
    }
    if let Some(v) = f.entity_metadata.as_ref().and_then(|p| p.location.as_deref()) {
        let place = name("entity_metadata.location", v, 100)?;
        tx.run("UPDATE scheduled_events SET location = ? WHERE id = ?", (place, row))?;
    }
    let start = date("scheduled_start_time", f.scheduled_start_time.as_deref())?;
    let end = date("scheduled_end_time", f.scheduled_end_time.as_deref())?;
    tx.run(
        "UPDATE scheduled_events SET start_at = coalesce(?, start_at), end_at = coalesce(?, end_at) WHERE id = ?",
        (start.map(ToDb::db), end.map(ToDb::db), row),
    )?;
    if tx.exists("SELECT 1 FROM scheduled_events WHERE id = ? AND end_at <= start_at", [row])? {
        return Err(Error::field("scheduled_end_time", "EVENT_END_BEFORE_START", "Must be after the start."));
    }
    if start.is_some_and(|s| s + 60_000 < now_ms()) {
        return Err(Error::field("scheduled_start_time", "EVENT_IN_THE_PAST", "Must be in the future."));
    }
    Ok(())
}

async fn create(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(mut f): In<Fields>,
) -> Result<Json<ScheduledEvent>> {
    let user = me.user;
    app.read(move |cx| may_create(&*cx.guild_of(user, id)?, user)).await?;
    for (field, given) in [
        ("name", f.name.is_some()),
        ("scheduled_start_time", f.scheduled_start_time.is_some()),
        ("scheduled_end_time", f.scheduled_end_time.is_some()),
        ("entity_metadata.location", f.entity_metadata.as_ref().is_some_and(|p| p.location.is_some())),
    ] {
        if !given {
            return Err(Error::field(field, "BASE_TYPE_REQUIRED", "This field is required"));
        }
    }
    let image = app.read_picture_change("image", f.image.take()).await?.flatten();
    app.write(move |tx| {
        may_create(&*tx.guild_of(me.user, id)?, me.user)?;
        let old = now_ms().saturating_sub(KEPT_MS);
        for gone in tx.all(
            "DELETE FROM scheduled_events WHERE guild_id = ? AND end_at < ? RETURNING id",
            [id.db(), old.db()],
            |r| r.id(0),
        )? {
            tx.tidy_pictures(gone)?;
        }
        if current(tx, id)?.len() as u32 >= MAX_EVENTS {
            return Err(Error::TOO_MANY_EVENTS);
        }
        let event = tx.app.ids.next();
        tx.run(
            "INSERT INTO scheduled_events (id, guild_id, creator_id, name, location, start_at, end_at)
             VALUES (?, ?, ?, '', '', 0, 0)",
            [event.db(), id.db(), me.user.db()],
        )?;
        apply(tx, event, &f)?;
        if image.is_some() {
            tx.set_picture("scheduled_events", "image", event, image.as_ref())?;
        }
        tx.run("INSERT INTO event_users (event_id, user_id) VALUES (?, ?)", [event.db(), me.user.db()])?;
        let created = find(tx, id, event)?;
        tx.audit_change(&me, id, (action::EVENT_CREATE, audit::EVENT), event, None, Some(&created))?;
        tx.emit(Audience::Guild(id), "GUILD_SCHEDULED_EVENT_CREATE", &created)?;
        Ok(Json(created))
    })
    .await
}

async fn edit(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, event)): P<(Snowflake, Snowflake)>,
    In(mut f): In<Fields>,
) -> Result<Json<ScheduledEvent>> {
    let user = me.user;
    app.read(move |cx| may_edit(&*cx.guild_of(user, id)?, user, &find(cx, id, event)?)).await?;
    let image = app.read_picture_change("image", f.image.take()).await?;
    app.write(move |tx| {
        let guild = tx.guild_of(me.user, id)?;
        let old = find(tx, id, event)?;
        may_edit(&guild, me.user, &old)?;
        if old.status > 2 {
            return Err(Error::EVENT_FINISHED);
        }
        apply(tx, event, &f)?;
        match (old.status, f.status) {
            (_, None) => {}
            (now, Some(same)) if now == same => {}
            (1, Some(new @ (2 | 4))) | (2, Some(new @ 3)) => {
                tx.run("UPDATE scheduled_events SET status = ? WHERE id = ?", (new, event.db()))?;
            }
            _ => return Err(Error::field("status", "EVENT_STATUS_INVALID", "Not a possible change of status.")),
        }
        if let Some(picture) = &image {
            tx.set_picture("scheduled_events", "image", event, picture.as_ref())?;
        }
        let new = find(tx, id, event)?;
        tx.audit_change(&me, id, (action::EVENT_UPDATE, audit::EVENT), event, Some(&old), Some(&new))?;
        tx.emit(Audience::Guild(id), "GUILD_SCHEDULED_EVENT_UPDATE", &new)?;
        Ok(Json(new))
    })
    .await
}

async fn delete(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, event)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let guild = tx.guild_of(me.user, id)?;
        let old = find(tx, id, event)?;
        may_edit(&guild, me.user, &old)?;
        tx.run("DELETE FROM scheduled_events WHERE id = ?", [event.db()])?;
        tx.tidy_pictures(event)?;
        tx.audit_change(&me, id, (action::EVENT_DELETE, audit::EVENT), event, Some(&old), None)?;
        tx.emit(Audience::Guild(id), "GUILD_SCHEDULED_EVENT_DELETE", &old)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

// ---- Interested people ----------------------------------------------------

#[derive(Default, Deserialize)]
#[serde(default)]
struct Page {
    after: Snowflake,
    limit: Option<u32>,
}

async fn users(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, event)): P<(Snowflake, Snowflake)>,
    Q(page): Q<Page>,
) -> Result<Json<Vec<Value>>> {
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        find(cx, id, event)?;
        let sql = "SELECT user_id FROM event_users WHERE event_id = ? AND user_id > ? ORDER BY user_id LIMIT ?";
        let limit = page.limit.unwrap_or(100).clamp(1, 100);
        let people = cx.all(sql, (event.db(), page.after.db(), limit), |r| r.id(0))?;
        let shown = |user: User| json!({"guild_scheduled_event_id": event, "user_id": user.id, "user": user});
        Ok(Json(store::users(cx, &people)?.into_iter().map(shown).collect()))
    })
    .await
}

async fn follow(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, event)): P<(Snowflake, Snowflake)>,
) -> Result<Json<Value>> {
    app.write(move |tx| {
        tx.guild_of(me.user, id)?;
        if find(tx, id, event)?.status > 2 {
            return Err(Error::EVENT_FINISHED);
        }
        let sql = "INSERT OR IGNORE INTO event_users (event_id, user_id) VALUES (?, ?)";
        interest(tx, me.user, id, event, sql, "GUILD_SCHEDULED_EVENT_USER_ADD")?;
        Ok(Json(json!({"guild_scheduled_event_id": event, "user_id": me.user})))
    })
    .await
}

async fn unfollow(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, event)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        tx.guild_of(me.user, id)?;
        find(tx, id, event)?;
        let sql = "DELETE FROM event_users WHERE event_id = ? AND user_id = ?";
        interest(tx, me.user, id, event, sql, "GUILD_SCHEDULED_EVENT_USER_REMOVE")?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

fn interest(
    tx: &mut Tx,
    user_id: Snowflake,
    guild_id: Snowflake,
    event: Snowflake,
    sql: &'static str,
    name: &'static str,
) -> Result<()> {
    if tx.run(sql, [event.db(), user_id.db()])? == 0 {
        return Ok(());
    }
    let change = gateway::EventUser { guild_id, guild_scheduled_event_id: event, user_id };
    tx.emit(Audience::Guild(guild_id), name, &change)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Followed {
    guild_ids: Option<Snowflake>,
}

async fn followed(State(app): State<Arc<App>>, me: Login, Q(q): Q<Followed>) -> Result<Json<Vec<Value>>> {
    app.read(move |cx| {
        let sql = "SELECT e.id FROM event_users u JOIN scheduled_events e ON e.id = u.event_id
                   JOIN members m ON m.guild_id = e.guild_id AND m.user_id = u.user_id
                   WHERE u.user_id = ?1 AND (?2 IS NULL OR e.guild_id = ?2)";
        let events = cx.all(sql, (me.user.db(), q.guild_ids.map(ToDb::db)), |r| r.id(0))?;
        let shown = |id| json!({"guild_scheduled_event_id": id, "user_id": me.user});
        Ok(Json(events.into_iter().map(shown).collect()))
    })
    .await
}
