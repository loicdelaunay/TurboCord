//! Accounts: passwords, tokens, and who is making a request.

use crate::{
    app::{App, Tx},
    error::{Error, Result},
    id::{now_ms, random, sha256},
    limit,
    mfa::Purpose,
    rest::percent_decode,
    store::{RowExt, Sql, ToDb},
};
use anyhow::anyhow;
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use axum::{
    extract::FromRequestParts,
    http::{header::AUTHORIZATION, request::Parts},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use rusqlite::Connection;
use std::sync::{Arc, LazyLock};
use turbocord_model::Snowflake;

/// The author of a request: an account, through one of its logins.
#[derive(Clone)]
pub struct Login {
    pub user: Snowflake,
    pub id: Snowflake,
    /// Given for the audit log.
    pub reason: Option<Arc<str>>,
    /// Gave the second factor a moment ago.
    pub proven: bool,
}

impl FromRequestParts<Arc<App>> for Login {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self> {
        let token = parts.headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()).ok_or(Error::UNAUTHORIZED)?;
        let token = token.to_owned();
        let mut login = app.read(move |cx| verify(cx, &token)).await?;
        app.limits.check(limit::ACCOUNT, login.user)?;
        let header = |name: &str| parts.headers.get(name).and_then(|v| v.to_str().ok());
        if let Some(reason) = header("x-audit-log-reason").map(percent_decode) {
            let reason = reason.trim().chars().take(512).collect::<String>();
            login.reason = Some(reason.into()).filter(|r: &Arc<str>| !r.is_empty());
        }
        let proof = header("x-discord-mfa-authorization").and_then(|p| app.signer.open(Purpose::Proof, p));
        login.proven = proof == Some((login.user, login.id.0));
        Ok(login)
    }
}

pub fn verify(conn: &Connection, token: &str) -> Result<Login> {
    conn.one("SELECT user_id, id FROM sessions WHERE token = ?", [sha256(token.as_bytes())], |r| {
        Ok(Login { user: r.id(0)?, id: r.id(1)?, reason: None, proven: false })
    })?
    .ok_or(Error::UNAUTHORIZED)
}

/// Opens a login and returns its token, which is not stored.
pub fn sign_in(tx: &Tx, user: Snowflake, client: &str) -> Result<String> {
    let token = BASE64_URL_SAFE_NO_PAD.encode(random::<32>());
    tx.run(
        "INSERT INTO sessions (id, user_id, token, client, last_used) VALUES (?, ?, ?, ?, ?)",
        (tx.app.ids.next().db(), user.db(), sha256(token.as_bytes()), client, now_ms().db()),
    )?;
    Ok(token)
}

/// Gives a login a new token, and ends every other one.
pub fn renew(tx: &Tx, me: &Login) -> Result<String> {
    let token = BASE64_URL_SAFE_NO_PAD.encode(random::<32>());
    tx.run("DELETE FROM sessions WHERE user_id = ? AND id <> ?", [me.user.db(), me.id.db()])?;
    tx.run("UPDATE sessions SET token = ? WHERE id = ?", (sha256(token.as_bytes()), me.id.db()))?;
    Ok(token)
}

pub fn hash(password: &str) -> Result<String> {
    let hash = Argon2::default().hash_password(password.as_bytes()).map_err(|e| anyhow!("cannot hash: {e}"))?;
    Ok(hash.to_string())
}

fn matches(password: &str, hash: &str) -> bool {
    Argon2::default().verify_password(password.as_bytes(), hash).is_ok()
}

impl App {
    pub async fn hash_password(self: &Arc<Self>, password: String) -> Result<String> {
        let _permit = self.hashing.acquire().await?;
        tokio::task::spawn_blocking(move || hash(&password)).await?
    }

    /// Takes as long for an account that does not exist (`stored` is `None`).
    pub async fn check_password(self: &Arc<Self>, password: String, stored: Option<String>) -> Result<bool> {
        static NOBODY: LazyLock<Option<String>> = LazyLock::new(|| hash("nobody").ok());
        let _permit = self.hashing.acquire().await?;
        let check = move || match (&stored, &*NOBODY) {
            (Some(hash), _) => matches(&password, hash),
            (None, decoy) => {
                let _ = decoy.as_ref().is_some_and(|decoy| matches(&password, decoy));
                false
            }
        };
        Ok(tokio::task::spawn_blocking(check).await?)
    }

    pub async fn check_own_password(self: &Arc<Self>, user: Snowflake, password: String) -> Result<bool> {
        self.limits.check(limit::PASSWORD, user)?;
        let stored = self
            .read(move |cx| Ok(cx.one("SELECT password FROM users WHERE id = ?", [user.db()], |r| r.get(0))?))
            .await?;
        self.check_password(password, stored).await
    }
}

pub struct NewUser {
    pub username: String,
    pub global_name: Option<String>,
    pub email: Option<String>,
    pub password_hash: String,
    pub admin: bool,
}

pub fn check_username(name: &str) -> Result<()> {
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.');
    if !(2..=32).contains(&name.len()) || !name.chars().all(ok) || name.contains("..") {
        let message = "Must be 2 to 32 characters: lowercase letters, digits, underscores and single periods.";
        return Err(Error::field("username", "USERNAME_INVALID", message));
    }
    let reserved = matches!(name, "everyone" | "here" | "discord" | "system" | "turbocord");
    if reserved || name.starts_with("deleted_user_") {
        return Err(Error::field("username", "USERNAME_INVALID_CONTAINS", "This username is reserved."));
    }
    Ok(())
}

pub fn check_password_strength(field: &str, password: &str) -> Result<()> {
    if password.chars().count() < 8 || password.len() > 256 {
        return Err(Error::field(field, "PASSWORD_BAD_LENGTH", "Must be between 8 and 256 characters in length."));
    }
    Ok(())
}

pub fn check_email(email: &str) -> Result<()> {
    let ok = email.len() <= 254 && !email.contains(char::is_whitespace);
    if !ok || !email.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.')) {
        return Err(Error::field("email", "EMAIL_TYPE_INVALID_EMAIL", "Not a well formed email address."));
    }
    Ok(())
}

pub fn create_user(tx: &Tx, new: &NewUser) -> Result<Snowflake> {
    check_username(&new.username)?;
    if tx.exists("SELECT 1 FROM users WHERE username = ?", [&new.username])? {
        return Err(Error::field("username", "USERNAME_ALREADY_TAKEN", "Username is already taken."));
    }
    if let Some(email) = &new.email {
        check_email(email)?;
        if tx.exists("SELECT 1 FROM users WHERE email = ?", [email])? {
            return Err(Error::field("email", "EMAIL_ALREADY_REGISTERED", "Email is already registered."));
        }
    }
    let id = tx.app.ids.next();
    tx.run(
        "INSERT INTO users (id, username, global_name, email, password, admin) VALUES (?, ?, ?, ?, ?, ?)",
        (id.db(), &new.username, &new.global_name, &new.email, &new.password_hash, new.admin),
    )?;
    Ok(id)
}
