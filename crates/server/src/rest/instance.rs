//! What this server is, and who may join it.

use super::{In, P};
use crate::{
    app::App,
    auth::Login,
    error::{Error, Result},
    id::{code, iso, now_ms},
    messages::MAX_CONTENT,
    store::{RowExt, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{Html, IntoResponse},
    routing::{delete, get},
};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::Snowflake;

/// Outside `/api`: how clients find everything else.
pub fn discovery() -> Router<Arc<App>> {
    Router::new()
        .route("/.well-known/spacebar", get(legacy))
        .route("/.well-known/spacebar/client", get(client))
        .route("/invite/{code}", get(async |State(app): State<Arc<App>>| welcome(&app)))
}

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/ping", get(ping))
        .route("/gateway", get(async |State(app): State<Arc<App>>| Json(json!({"url": app.urls.ws}))))
        .route("/policies/instance", get(policies))
        .route("/policies/instance/domains", get(domains))
        .route("/policies/instance/limits", get(limits))
        .route("/instance/invites", get(list_invites).post(create_invite))
        .route("/instance/invites/{code}", delete(delete_invite))
}

async fn legacy(State(app): State<Arc<App>>) -> Json<Value> {
    Json(json!({"api": format!("{}/api/v9", app.urls.http)}))
}

async fn client(State(app): State<Arc<App>>) -> Json<Value> {
    let urls = &app.urls;
    Json(json!({
        "api": {"baseUrl": format!("{}/api", urls.http), "apiVersions": {"default": "9", "active": ["9", "10"]}},
        "cdn": {"baseUrl": urls.http},
        "gateway": {"baseUrl": urls.ws, "encoding": ["json"], "compression": ["zstd-stream", "zlib-stream", null]},
    }))
}

async fn domains(State(app): State<Arc<App>>) -> Json<Value> {
    let urls = &app.urls;
    Json(json!({
        "cdn": urls.http, "gateway": urls.ws, "defaultApiVersion": "9",
        "api": format!("{}/api", urls.http), "apiEndpoint": format!("{}/api/v9", urls.http),
    }))
}

fn describe(app: &App) -> Value {
    json!({
        "instanceName": app.config.name, "instanceDescription": null, "image": null,
        "software": {"name": "turbocord-server", "version": env!("CARGO_PKG_VERSION")},
        "registration": {"inviteOnly": true, "guildInvites": app.config.registration.guild_invites},
    })
}

async fn ping(State(app): State<Arc<App>>) -> Json<Value> {
    Json(json!({"ping": "pong!", "instance": describe(&app)}))
}

async fn policies(State(app): State<Arc<App>>) -> Json<Value> {
    Json(describe(&app))
}

async fn limits(State(app): State<Arc<App>>) -> Json<Value> {
    let l = &app.config.limits;
    Json(json!({
        "user": {"maxGuilds": l.guilds_per_user, "maxUsername": 32},
        "message": {"maxCharacters": MAX_CONTENT, "maxAttachmentSize": l.file_mb << 20},
        "channel": {"maxPins": super::reactions::MAX_PINS, "maxTopic": 1024},
    }))
}

/// For a person who opened the address in a browser.
pub fn welcome(app: &App) -> impl IntoResponse + use<> {
    let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
    let (name, url) = (escape(&app.config.name), escape(&app.urls.http));
    let page = format!(
        "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width'>\
         <title>{name}</title><body style='font:16px system-ui;max-width:36em;margin:4em auto;padding:0 1em'>\
         <h1>{name}</h1><p>This is a TurboCord server. In the TurboCord app, add the server <b>{url}</b>, then \
         create your account with the invitation you received.<p lang=fr>Ceci est un serveur TurboCord. Dans \
         l’application TurboCord, ajoutez le serveur <b>{url}</b>, puis créez votre compte avec l’invitation reçue."
    );
    ([("content-security-policy", "default-src 'none'; style-src 'unsafe-inline'")], Html(page))
}

// ---- Invitations to the server itself, for its administrators -------------

#[derive(Clone, Deserialize)]
#[serde(default)]
pub struct NewInvite {
    /// 0 for no limit.
    pub max_uses: u32,
    /// Seconds; 0 for no end.
    pub max_age: u64,
    /// Joined by those who register with it.
    pub guild_id: Option<Snowflake>,
}

impl Default for NewInvite {
    fn default() -> Self {
        Self { max_uses: 1, max_age: 7 * 86_400, guild_id: None }
    }
}

pub fn insert_invite(conn: &Connection, new: &NewInvite) -> Result<String> {
    if let Some(guild) = new.guild_id
        && !conn.exists("SELECT 1 FROM guilds WHERE id = ?", [guild.db()])?
    {
        return Err(Error::UNKNOWN_GUILD);
    }
    let code = code::<12>();
    let expires = (new.max_age > 0).then(|| now_ms() + new.max_age.min(u64::from(u32::MAX)) * 1000);
    conn.run(
        "INSERT INTO instance_invites (code, guild_id, max_uses, created_at, expires_at) VALUES (?, ?, ?, ?, ?)",
        (&code, new.guild_id.map(ToDb::db), new.max_uses, now_ms().db(), expires.map(ToDb::db)),
    )?;
    Ok(code)
}

/// Uses an invitation up. `None` if it is not valid; the inner option is the
/// guild to join.
pub fn redeem_invite(conn: &Connection, code: &str) -> Result<Option<Option<Snowflake>>> {
    Ok(conn.one(
        "UPDATE instance_invites SET uses = uses + 1
         WHERE code = ? AND (max_uses = 0 OR uses < max_uses) AND (expires_at IS NULL OR expires_at > ?)
         RETURNING guild_id",
        (code, now_ms().db()),
        |r| r.opt_id(0),
    )?)
}

/// The guild that an invitation to this server also opens, while it is valid.
/// `None` when there is no such invitation, or when it opens none.
pub fn invited_guild(conn: &Connection, code: &str) -> Result<Option<(Snowflake, Option<u64>)>> {
    Ok(conn.one(
        "SELECT guild_id, expires_at FROM instance_invites WHERE code = ? AND guild_id IS NOT NULL
         AND (max_uses = 0 OR uses < max_uses) AND (expires_at IS NULL OR expires_at > ?)",
        (code, now_ms().db()),
        |r| Ok((r.id(0)?, r.get::<_, Option<i64>>(1)?.map(|t| t as u64))),
    )?)
}

fn require_admin(conn: &Connection, user: Snowflake) -> Result<()> {
    if conn.exists("SELECT 1 FROM users WHERE id = ? AND admin = 1", [user.db()])? {
        Ok(())
    } else {
        Err(Error::MISSING_PERMISSIONS)
    }
}

async fn create_invite(State(app): State<Arc<App>>, me: Login, In(new): In<NewInvite>) -> Result<Json<Value>> {
    app.write(move |tx| {
        require_admin(tx, me.user)?;
        if let Some(guild) = new.guild_id {
            tx.guild_of(me.user, guild)?;
        }
        let code = insert_invite(tx, &new)?;
        Ok(Json(json!({"code": code, "max_uses": new.max_uses, "max_age": new.max_age, "guild_id": new.guild_id})))
    })
    .await
}

async fn list_invites(State(app): State<Arc<App>>, me: Login) -> Result<Json<Vec<Value>>> {
    app.read(move |cx| {
        require_admin(cx, me.user)?;
        let sql = "SELECT code, guild_id, max_uses, uses, created_at, expires_at FROM instance_invites
                   ORDER BY created_at DESC";
        Ok(Json(cx.all(sql, [], |r| {
            Ok(json!({
                "code": r.get::<_, String>(0)?, "guild_id": r.opt_id(1)?, "max_uses": r.get::<_, u32>(2)?,
                "uses": r.get::<_, u32>(3)?, "created_at": iso(r.uint(4)?), "expires_at": r.date(5)?,
            }))
        })?))
    })
    .await
}

async fn delete_invite(State(app): State<Arc<App>>, me: Login, P(code): P<String>) -> Result<StatusCode> {
    app.write(move |tx| {
        require_admin(tx, me.user)?;
        match tx.run("DELETE FROM instance_invites WHERE code = ?", [&code])? {
            0 => Err(Error::UNKNOWN_INVITE),
            _ => Ok(StatusCode::NO_CONTENT),
        }
    })
    .await
}
