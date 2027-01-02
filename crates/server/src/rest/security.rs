//! The second factor of an account, and its end.

use super::{In, relationships};
use crate::{
    app::{App, Tx},
    auth::{self, Login},
    error::{Error, Result},
    hub::Audience,
    limit,
    mfa::{self, Purpose},
    net::ClientIp,
    store::{self, RowExt, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::Snowflake;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/auth/mfa/totp", post(finish_login))
        .route("/auth/mfa/backup", post(finish_login))
        .route("/mfa/finish", post(prove))
        .route("/users/@me/mfa/totp/enable", post(enable))
        .route("/users/@me/mfa/totp/disable", post(disable))
        .route("/users/@me/mfa/codes", post(renew_codes))
        .route("/users/@me/delete", post(delete))
}

#[derive(Deserialize)]
struct SecondStep {
    ticket: String,
    code: String,
}

/// The end of a login whose password was right.
async fn finish_login(
    State(app): State<Arc<App>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    In(s): In<SecondStep>,
) -> Result<Json<Value>> {
    app.limits.check(limit::LOGIN_ADDRESS, ip)?;
    let (user, password) = app.signer.open(Purpose::Login, &s.ticket).ok_or(Error::MFA_TICKET)?;
    mfa::limit_attempts(&app, user)?;
    let client = super::account::client_name(&headers);
    app.write(move |tx| {
        let sql = "SELECT password FROM users WHERE id = ? AND state = 0";
        let stored: Option<String> = tx.one(sql, [user.db()], |r| r.get(0))?;
        if stored.is_none_or(|hash| mfa::fingerprint(&hash) != password) {
            return Err(Error::MFA_TICKET);
        }
        tx.use_code(user, &s.code)?;
        let token = auth::sign_in(tx, user, &client)?;
        Ok(Json(json!({"user_id": user, "token": token})))
    })
    .await
}

#[derive(Deserialize)]
struct Proof {
    ticket: String,
    /// The kind of code, which tells itself apart.
    data: String,
}

/// Allows the sensitive actions of this login for a few minutes.
async fn prove(State(app): State<Arc<App>>, me: Login, In(p): In<Proof>) -> Result<Json<Value>> {
    let bound = app.signer.open(Purpose::Challenge, &p.ticket);
    if bound != Some((me.user, me.id.0)) {
        return Err(Error::MFA_TICKET);
    }
    mfa::limit_attempts(&app, me.user)?;
    app.write(move |tx| tx.use_code(me.user, &p.data)).await?;
    Ok(Json(json!({"token": app.signer.sign(Purpose::Proof, me.user, me.id.0)})))
}

async fn check_password(app: &Arc<App>, me: &Login, password: Option<String>) -> Result<()> {
    let known = match password {
        Some(password) => app.check_own_password(me.user, password).await?,
        None => false,
    };
    if known { Ok(()) } else { Err(Error::field("password", "PASSWORD_DOES_NOT_MATCH", "Password does not match.")) }
}

fn announce(tx: &mut Tx, user: Snowflake) -> Result<()> {
    let own = store::full_user(tx, user, true)?;
    tx.emit(Audience::user(user), "USER_UPDATE", &own)
}

fn shown(codes: Vec<String>) -> Vec<Value> {
    codes.into_iter().map(|code| json!({"code": code, "consumed": false})).collect()
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Enable {
    password: Option<String>,
    secret: Option<String>,
    code: Option<String>,
}

async fn enable(State(app): State<Arc<App>>, me: Login, In(e): In<Enable>) -> Result<Json<Value>> {
    check_password(&app, &me, e.password).await?;
    let (user, login) = (me.user, me.id);
    let (token, codes) = app
        .write(move |tx| {
            if tx.has_mfa(user)? {
                return Err(Error::MFA_ENROLLED);
            }
            // Clients also send the password alone, to check it first.
            let secret = e.secret.as_deref().and_then(mfa::read_secret).ok_or(Error::MFA_SECRET)?;
            let code = e.code.unwrap_or_default();
            let step = mfa::matching_step(&secret, code.trim()).ok_or(Error::MFA_CODE)?;
            tx.run("UPDATE users SET totp = ?, totp_step = ? WHERE id = ?", (secret, step.db(), user.db()))?;
            let codes = tx.renew_backup_codes(user)?;
            let token = auth::renew(tx, &me)?;
            announce(tx, user)?;
            Ok((token, codes))
        })
        .await?;
    app.hub.sign_out(user, |other| other != login);
    Ok(Json(json!({"token": token, "backup_codes": shown(codes)})))
}

async fn disable(State(app): State<Arc<App>>, me: Login) -> Result<Json<Value>> {
    let (user, login) = (me.user, me.id);
    let token = app
        .write(move |tx| {
            if !tx.has_mfa(user)? {
                return Err(Error::MFA_NOT_ENROLLED);
            }
            tx.require_mfa(&me)?;
            forget(tx, user)?;
            announce(tx, user)?;
            auth::renew(tx, &me)
        })
        .await?;
    app.hub.sign_out(user, |other| other != login);
    Ok(Json(json!({"token": token})))
}

/// Takes the second factor off an account.
pub fn forget(tx: &Tx, user: Snowflake) -> Result<()> {
    tx.run("UPDATE users SET totp = NULL WHERE id = ?", [user.db()])?;
    tx.run("DELETE FROM backup_codes WHERE user_id = ?", [user.db()])?;
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WithPassword {
    password: Option<String>,
}

/// The former codes cannot be shown, only replaced.
async fn renew_codes(State(app): State<Arc<App>>, me: Login, In(r): In<WithPassword>) -> Result<Json<Value>> {
    check_password(&app, &me, r.password).await?;
    app.write(move |tx| {
        if !tx.has_mfa(me.user)? {
            return Err(Error::MFA_NOT_ENROLLED);
        }
        tx.require_mfa(&me)?;
        Ok(Json(json!({"backup_codes": shown(tx.renew_backup_codes(me.user)?)})))
    })
    .await
}

async fn delete(State(app): State<Arc<App>>, me: Login, In(r): In<WithPassword>) -> Result<StatusCode> {
    check_password(&app, &me, r.password).await?;
    let user = me.user;
    app.write(move |tx| {
        tx.require_mfa(&me)?;
        delete_account(tx, user)
    })
    .await?;
    app.hub.sign_out(user, |_| true);
    Ok(StatusCode::NO_CONTENT)
}

/// Erases an account but not what it said: its messages, now without a name,
/// belong to conversations of others too.
fn delete_account(tx: &mut Tx, user: Snowflake) -> Result<()> {
    let id = [user.db()];
    if tx.exists("SELECT 1 FROM guilds WHERE owner_id = ?", id)? {
        return Err(Error::OWNS_GUILDS);
    }
    for guild in tx.all("SELECT guild_id FROM members WHERE user_id = ?", id, |r| r.id(0))? {
        let guild = tx.guild(guild)?;
        tx.remove_member(&guild, user)?;
    }
    let sql = "SELECT c.id FROM recipients r JOIN channels c ON c.id = r.channel_id WHERE r.user_id = ? AND c.kind = 3";
    for group in tx.all(sql, id, |r| r.id(0))? {
        let access = tx.access(user, group)?;
        super::dms::leave_group(tx, user, user, &access)?;
    }
    let sql = "SELECT user_id FROM relationships WHERE other_id = ?1 UNION SELECT other_id FROM relationships
               WHERE user_id = ?1";
    for other in tx.all(sql, id, |r| r.id(0))? {
        relationships::erase(tx, other, user)?;
        relationships::erase(tx, user, other)?;
    }
    tx.run("DELETE FROM relationships WHERE user_id = ?1 OR other_id = ?1", id)?;
    let uploads = tx.all("DELETE FROM uploads WHERE user_id = ? RETURNING blob", id, |r| r.get(0))?;
    tx.delete_blobs(uploads);
    for table in [
        "sessions",
        "backup_codes",
        "bans",
        "event_users",
        "notes",
        "notification_settings",
        "past_members",
        "read_states",
        "settings_proto",
        "thread_members",
    ] {
        tx.run(&format!("DELETE FROM {table} WHERE user_id = ?"), id)?;
    }
    tx.run("DELETE FROM notes WHERE other_id = ?", id)?;
    let sql = "DELETE FROM overwrites WHERE kind = 1 AND target_id = ?
               RETURNING (SELECT guild_id FROM channels WHERE id = channel_id)";
    for guild in tx.all(sql, id, |r| r.id(0))? {
        tx.touch(guild);
    }
    // No password matches this one, and no one else can take this name.
    tx.run(
        "UPDATE users SET state = 2, username = 'deleted_user_' || id, global_name = 'Deleted User', email = NULL,
                password = '!', admin = 0, avatar = NULL, banner = NULL, accent_color = NULL, bio = '', pronouns = '',
                totp = NULL WHERE id = ?",
        id,
    )?;
    tx.tidy_pictures(user)
}
