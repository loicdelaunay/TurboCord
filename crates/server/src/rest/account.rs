//! Logging in and out, registering, and one's own account.

use super::{In, MAX_PICTURE_BODY, P, instance, invites, text};
use crate::{
    app::App,
    auth::{self, Login, NewUser},
    error::{Error, Result},
    hub::Audience,
    id::iso,
    limit,
    mfa::{self, Purpose},
    net::ClientIp,
    store::{self, RowExt, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header::USER_AGENT},
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::{double_option, *};

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/auth/login", post(login))
        .route("/auth/register", post(register))
        .route("/auth/logout", post(logout))
        .route("/auth/sessions", get(sessions))
        .route("/auth/sessions/logout", post(logout_sessions))
        .route("/users/@me", get(me).patch(edit).layer(DefaultBodyLimit::max(MAX_PICTURE_BODY)))
        .route("/users/@me/profile", patch(edit).layer(DefaultBodyLimit::max(MAX_PICTURE_BODY)))
        .route("/users/{id}", get(user))
        .route("/users/{id}/profile", get(profile))
}

pub fn client_name(headers: &HeaderMap) -> String {
    let agent = headers.get(USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("unknown");
    agent.chars().take(200).collect()
}

#[derive(Deserialize)]
struct Credentials {
    login: String,
    password: String,
}

async fn login(
    State(app): State<Arc<App>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    In(c): In<Credentials>,
) -> Result<Json<Value>> {
    app.limits.check(limit::LOGIN_ADDRESS, ip)?;
    let login = c.login.trim().to_lowercase();
    app.limits.check(limit::LOGIN_NAME, &login)?;
    let found: Option<(Snowflake, (String, u8))> = app
        .read(move |cx| {
            let sql = "SELECT id, password, state FROM users WHERE (username = ?1 OR email = ?1) AND state <> 2";
            Ok(cx.one(sql, [&login], |r| Ok((r.id(0)?, (r.get(1)?, r.get(2)?))))?)
        })
        .await?;
    let (user, found) = found.unzip();
    let (stored, state) = found.unzip();
    let valid = c.password.len() <= 256 && app.check_password(c.password, stored.clone()).await?;
    let (Some(user), Some(stored), true) = (user, stored, valid) else {
        return Err(Error::field("login", "INVALID_LOGIN", "Login or password is invalid."));
    };
    if state != Some(0) {
        // Only told to those who know the password.
        let message = "An administrator of this server disabled this account.";
        return Err(Error::field("login", "ACCOUNT_DISABLED", message));
    }
    if app.read(move |cx| cx.has_mfa(user)).await? {
        let ticket = app.signer.sign(Purpose::Login, user, mfa::fingerprint(&stored));
        return Ok(Json(json!({
            "user_id": user, "token": null, "mfa": true, "ticket": ticket,
            "totp": true, "backup": true, "sms": false, "webauthn": null,
        })));
    }
    let client = client_name(&headers);
    app.write(move |tx| {
        // The password may have changed while it was being checked.
        if !tx.exists("SELECT 1 FROM users WHERE id = ? AND password = ? AND state = 0", (user.db(), stored))? {
            return Err(Error::field("login", "INVALID_LOGIN", "Login or password is invalid."));
        }
        let token = auth::sign_in(tx, user, &client)?;
        Ok(Json(json!({"user_id": user, "token": token})))
    })
    .await
}

#[derive(Deserialize)]
struct Registration {
    username: String,
    password: String,
    email: Option<String>,
    global_name: Option<String>,
    #[serde(default)]
    invite: Option<String>,
}

async fn register(
    State(app): State<Arc<App>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    In(r): In<Registration>,
) -> Result<Json<Value>> {
    app.limits.check(limit::REGISTER, ip)?;
    let invalid =
        || Error::field("invite", "INVITE_INVALID", "This server is by invitation only: this one is not valid.");
    let code = r.invite.as_deref().map(invites::bare_code).filter(|c| !c.is_empty()).ok_or_else(invalid)?.to_owned();
    auth::check_username(&r.username)?;
    auth::check_password_strength("password", &r.password)?;
    let global_name = text("global_name", r.global_name, 32)?;
    let email = r.email.map(|e| e.trim().to_lowercase()).filter(|e| !e.is_empty());
    let new = NewUser {
        username: r.username,
        global_name,
        email,
        password_hash: app.hash_password(r.password).await?,
        admin: false,
    };
    let client = client_name(&headers);
    app.write(move |tx| {
        let guild_allowed = tx.app.config.registration.guild_invites;
        // The invitation first: without one, nothing is learnt about existing accounts.
        let (guild, by_guild_invite) = match instance::redeem_invite(tx, &code)? {
            Some(guild) => (guild, false),
            None if guild_allowed => (Some(invites::valid(tx, &code)?.ok_or_else(invalid)?.guild), true),
            None => return Err(invalid()),
        };
        let user = auth::create_user(tx, &new)?;
        if by_guild_invite {
            invites::count_use(tx, &code)?;
        }
        if let Some(guild) = guild {
            tx.join_guild(guild, user)?;
        }
        let token = auth::sign_in(tx, user, &client)?;
        Ok(Json(json!({"user_id": user, "token": token})))
    })
    .await
}

async fn logout(State(app): State<Arc<App>>, me: Login) -> Result<StatusCode> {
    app.write(move |tx| Ok(tx.run("DELETE FROM sessions WHERE id = ?", [me.id.db()])?)).await?;
    app.hub.sign_out(me.user, |login| login == me.id);
    Ok(StatusCode::NO_CONTENT)
}

async fn sessions(State(app): State<Arc<App>>, me: Login) -> Result<Json<Value>> {
    app.read(move |cx| {
        let sql = "SELECT id, client, last_used FROM sessions WHERE user_id = ? ORDER BY last_used DESC";
        let all = cx.all(sql, [me.user.db()], |r| {
            let (id, client) = (r.id(0)?, r.get::<_, String>(1)?);
            Ok(json!({
                "id_hash": id, "approx_last_used_time": iso(r.uint(2)?), "created_at": iso(id.timestamp_ms()),
                "client_info": {"os": null, "platform": client, "location": null}, "current": id == me.id,
            }))
        })?;
        Ok(Json(json!({"user_sessions": all})))
    })
    .await
}

#[derive(Deserialize)]
struct LogoutSessions {
    session_id_hashes: Vec<Snowflake>,
    password: String,
}

async fn logout_sessions(State(app): State<Arc<App>>, me: Login, In(r): In<LogoutSessions>) -> Result<StatusCode> {
    if !app.check_own_password(me.user, r.password).await? {
        return Err(Error::field("password", "PASSWORD_DOES_NOT_MATCH", "Password does not match."));
    }
    let ids = r.session_id_hashes;
    let ended = app
        .write(move |tx| {
            for id in &ids {
                tx.run("DELETE FROM sessions WHERE id = ? AND user_id = ?", [id.db(), me.user.db()])?;
            }
            Ok(ids)
        })
        .await?;
    app.hub.sign_out(me.user, |login| ended.contains(&login));
    Ok(StatusCode::NO_CONTENT)
}

async fn me(State(app): State<Arc<App>>, me: Login) -> Result<Json<User>> {
    app.read(move |cx| store::full_user(cx, me.user, true)?.map(Json).ok_or(Error::UNAUTHORIZED)).await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EditAccount {
    username: Option<String>,
    #[serde(deserialize_with = "double_option")]
    global_name: Option<Option<String>>,
    email: Option<String>,
    #[serde(deserialize_with = "double_option")]
    avatar: Option<Option<String>>,
    #[serde(deserialize_with = "double_option")]
    banner: Option<Option<String>>,
    #[serde(deserialize_with = "double_option")]
    accent_color: Option<Option<u32>>,
    bio: Option<String>,
    pronouns: Option<String>,
    /// The current one, needed for whatever gives access to the account.
    password: Option<String>,
    new_password: Option<String>,
}

#[derive(Serialize)]
struct Edited {
    #[serde(flatten)]
    user: User,
    /// The same login continues; the others were ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<String>,
}

async fn edit(State(app): State<Arc<App>>, me: Login, In(e): In<EditAccount>) -> Result<Json<Edited>> {
    if e.username.is_some() || e.email.is_some() || e.new_password.is_some() {
        let known = match e.password {
            Some(p) => app.check_own_password(me.user, p).await?,
            None => false,
        };
        if !known {
            return Err(Error::field("password", "PASSWORD_DOES_NOT_MATCH", "Password does not match."));
        }
        let asking = me.clone();
        app.read(move |cx| cx.require_mfa(&asking)).await?;
    }
    let password = match e.new_password {
        Some(p) => {
            auth::check_password_strength("new_password", &p)?;
            Some(app.hash_password(p).await?)
        }
        None => None,
    };
    let avatar = app.read_picture_change("avatar", e.avatar).await?;
    let banner = app.read_picture_change("banner", e.banner).await?;
    let global_name = e.global_name.map(|n| text("global_name", n, 32)).transpose()?;
    let bio = e.bio.map(|b| text("bio", Some(b), 1000)).transpose()?.map(Option::unwrap_or_default);
    let pronouns = e.pronouns.map(|p| text("pronouns", Some(p), 40)).transpose()?.map(Option::unwrap_or_default);
    let (user, login, changed_password) = (me.user, me.id, password.is_some());
    let edited = app
        .write(move |tx| {
            let id = me.user.db();
            if let Some(name) = &e.username {
                auth::check_username(name)?;
                if tx.exists("SELECT 1 FROM users WHERE username = ? AND id <> ?", (name, id))? {
                    return Err(Error::field("username", "USERNAME_ALREADY_TAKEN", "Username is already taken."));
                }
                tx.run("UPDATE users SET username = ? WHERE id = ?", (name, id))?;
            }
            if let Some(email) = e.email.map(|e| e.trim().to_lowercase()) {
                auth::check_email(&email)?;
                if tx.exists("SELECT 1 FROM users WHERE email = ? AND id <> ?", (&email, id))? {
                    return Err(Error::field("email", "EMAIL_ALREADY_REGISTERED", "Email is already registered."));
                }
                tx.run("UPDATE users SET email = ? WHERE id = ?", (email, id))?;
            }
            if let Some(v) = &global_name {
                tx.run("UPDATE users SET global_name = ? WHERE id = ?", (v, id))?;
            }
            if let Some(v) = e.accent_color {
                tx.run("UPDATE users SET accent_color = ? WHERE id = ?", (v, id))?;
            }
            if let Some(v) = bio {
                tx.run("UPDATE users SET bio = ? WHERE id = ?", (v, id))?;
            }
            if let Some(v) = pronouns {
                tx.run("UPDATE users SET pronouns = ? WHERE id = ?", (v, id))?;
            }
            for (column, picture) in [("avatar", &avatar), ("banner", &banner)] {
                if let Some(picture) = picture {
                    tx.set_picture("users", column, me.user, picture.as_ref())?;
                }
            }
            let mut token = None;
            if let Some(hash) = password {
                tx.run("UPDATE users SET password = ? WHERE id = ?", (hash, id))?;
                token = Some(auth::renew(tx, &me)?);
            }
            let renamed = e.username.is_some() || global_name.is_some();
            let user = store::full_user(tx, me.user, true)?.ok_or(Error::UNAUTHORIZED)?;
            tx.emit(Audience::user(me.user), "USER_UPDATE", &user)?;
            // Everyone else learns it as a change to a member.
            for guild in tx.all("SELECT guild_id FROM members WHERE user_id = ?", [id], |r| r.id(0))? {
                if renamed {
                    tx.touch(guild);
                }
                if let Some(member) = store::member(tx, guild, me.user)? {
                    let event = gateway::GuildMember { guild_id: guild, member };
                    tx.emit(Audience::Guild(guild), "GUILD_MEMBER_UPDATE", &event)?;
                }
            }
            Ok(Edited { user, token })
        })
        .await?;
    if changed_password {
        app.hub.sign_out(user, |other| other != login);
    }
    Ok(Json(edited))
}

async fn user(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<User>> {
    app.read(move |cx| {
        if !cx.knows(me.user, id)? {
            return Err(Error::UNKNOWN_USER);
        }
        store::user(cx, id)?.map(Json).ok_or(Error::UNKNOWN_USER)
    })
    .await
}

async fn profile(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Value>> {
    app.read(move |cx| {
        if !cx.knows(me.user, id)? {
            return Err(Error::UNKNOWN_USER);
        }
        let user = store::full_user(cx, id, false)?.ok_or(Error::UNKNOWN_USER)?;
        let guilds = cx.all(
            "SELECT b.guild_id, b.nick FROM members a JOIN members b USING (guild_id)
             WHERE a.user_id = ? AND b.user_id = ?",
            [me.user.db(), id.db()],
            |r| Ok(json!({"id": r.id(0)?, "nick": r.get::<_, Option<String>>(1)?})),
        )?;
        let friends = cx.all(
            "SELECT other_id FROM relationships a JOIN relationships b USING (other_id)
             WHERE a.user_id = ? AND b.user_id = ? AND a.kind = 1 AND b.kind = 1",
            [me.user.db(), id.db()],
            |r| r.id(0),
        )?;
        Ok(Json(json!({
            "user": user,
            "user_profile": {"bio": user.bio, "accent_color": user.accent_color, "pronouns": user.pronouns, "banner": user.banner},
            "badges": [], "connected_accounts": [], "premium_type": 0,
            "mutual_guilds": guilds, "mutual_friends": store::users(cx, &friends)?, "mutual_friends_count": friends.len(),
        })))
    })
    .await
}
