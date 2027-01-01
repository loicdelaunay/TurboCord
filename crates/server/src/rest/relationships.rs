//! Friends, requests, blocked users, and private notes about others.

use super::{In, P, settings, text};
use crate::{
    app::{App, Tx},
    auth::Login,
    error::{Error, Result},
    hub::Audience,
    id::now_ms,
    limit,
    store::{self, RowExt, Sql, ToDb},
    voice::states::Change,
};
use RelationshipKind::{Blocked, Friend, Incoming, Outgoing};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, put},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use turbocord_model::*;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/users/@me/relationships", get(list).post(request))
        .route("/users/@me/relationships/{id}", put(set).patch(rename).delete(remove))
        .route("/users/@me/relationships/{id}/ignore", put(ignore).delete(unignore))
        .route("/users/@me/notes", get(notes))
        .route("/users/@me/notes/{id}", get(note).put(set_note))
}

async fn list(State(app): State<Arc<App>>, me: Login) -> Result<Json<Vec<Relationship>>> {
    app.read(move |cx| Ok(Json(store::relationships(cx, me.user)?))).await
}

fn write(tx: &mut Tx, user: Snowflake, other: Snowflake, kind: RelationshipKind) -> Result<()> {
    tx.run(
        "INSERT INTO relationships (user_id, other_id, kind, since) VALUES (?, ?, ?, ?)
         ON CONFLICT DO UPDATE SET kind = excluded.kind, since = excluded.since",
        (user.db(), other.db(), kind.code(), now_ms().db()),
    )?;
    tx.touch_friends(user);
    tx.emit(Audience::user(user), "RELATIONSHIP_ADD", &store::relationship(tx, user, other)?)
}

pub fn erase(tx: &mut Tx, user: Snowflake, other: Snowflake) -> Result<()> {
    // Ignoring someone is something else, which stays.
    let sql = "UPDATE relationships SET kind = 0, nickname = NULL
               WHERE user_id = ? AND other_id = ? AND ignored AND kind != 0";
    if tx.run(sql, [user.db(), other.db()])? > 0 {
        tx.touch_friends(user);
        return told(tx, user, other);
    }
    let sql = "DELETE FROM relationships WHERE user_id = ? AND other_id = ? RETURNING kind";
    let Some(kind) = tx.one(sql, [user.db(), other.db()], |r| r.get::<_, u8>(0))? else { return Ok(()) };
    tx.touch_friends(user);
    tx.emit(Audience::user(user), "RELATIONSHIP_REMOVE", &json!({"id": other, "type": kind}))
}

fn told(tx: &mut Tx, user: Snowflake, other: Snowflake) -> Result<()> {
    tx.emit(Audience::user(user), "RELATIONSHIP_UPDATE", &store::relationship(tx, user, other)?)
}

/// Asks to be friends, or accepts if the other one already asked. Returns
/// whether they are friends now.
fn befriend(tx: &mut Tx, me: Snowflake, other: Snowflake) -> Result<bool> {
    if me == other {
        return Err(Error::FRIEND_SELF);
    }
    if store::is_deleted(tx, other)? {
        return Err(Error::FRIEND_UNKNOWN);
    }
    if store::blocked(tx, me, other)? {
        return Err(Error::FRIEND_REQUEST_BLOCKED);
    }
    match store::relationship(tx, me, other)?.map(|r| r.kind) {
        Some(Friend) => return Err(Error::ALREADY_FRIENDS),
        Some(Outgoing) => {}
        Some(Incoming) => {
            write(tx, me, other, Friend)?;
            write(tx, other, me, Friend)?;
            return Ok(true);
        }
        _ => {
            if !settings::accepts_requests(tx, me, other)? {
                return Err(Error::FRIEND_REQUEST_BLOCKED);
            }
            write(tx, me, other, Outgoing)?;
            write(tx, other, me, Incoming)?;
        }
    }
    Ok(false)
}

#[derive(Deserialize)]
struct Request {
    username: String,
}

async fn request(State(app): State<Arc<App>>, me: Login, In(r): In<Request>) -> Result<StatusCode> {
    app.limits.check(limit::FRIEND_REQUEST, me.user)?;
    let name = r.username.trim().trim_start_matches('@').to_lowercase();
    let friend = app
        .write(move |tx| {
            let other = tx.one("SELECT id FROM users WHERE username = ?", [name], |r| r.id(0))?;
            let other = other.ok_or(Error::FRIEND_UNKNOWN)?;
            Ok(befriend(tx, me.user, other)?.then_some(other))
        })
        .await?;
    introduce(&app, me.user, friend);
    Ok(StatusCode::NO_CONTENT)
}

/// New friends learn whether the other is connected.
fn introduce(app: &Arc<App>, me: Snowflake, friend: Option<Snowflake>) {
    if let Some(friend) = friend {
        app.presence_changed(me);
        app.presence_changed(friend);
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Set {
    #[serde(rename = "type")]
    kind: Option<RelationshipKind>,
}

async fn set(State(app): State<Arc<App>>, me: Login, P(other): P<Snowflake>, In(r): In<Set>) -> Result<StatusCode> {
    app.limits.check(limit::FRIEND_REQUEST, me.user)?;
    let friend = app
        .write(move |tx| {
            if !tx.knows(me.user, other)? {
                return Err(Error::UNKNOWN_USER);
            }
            match r.kind {
                Some(Blocked) if other != me.user => {
                    write(tx, me.user, other, Blocked)?;
                    // The other side is not told why the relation ended.
                    if store::relationship(tx, other, me.user)?.is_some_and(|r| r.kind != Blocked) {
                        erase(tx, other, me.user)?;
                    }
                    // What they cannot write, they cannot say either.
                    if let Some(channel) = store::conversation_of(tx, me.user, other)? {
                        tx.voice(Change::Quit { user: other, channel });
                        tx.voice(Change::Quit { user: me.user, channel });
                    }
                    Ok(None)
                }
                None | Some(Friend) => Ok(befriend(tx, me.user, other)?.then_some(other)),
                _ => Err(Error::INVALID_FORM),
            }
        })
        .await?;
    introduce(&app, me.user, friend);
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(State(app): State<Arc<App>>, me: Login, P(other): P<Snowflake>) -> Result<StatusCode> {
    app.write(move |tx| {
        let mine = store::relationship(tx, me.user, other)?.filter(|r| r.kind != RelationshipKind::None);
        let mine = mine.ok_or(Error::UNKNOWN_USER)?;
        erase(tx, me.user, other)?;
        if mine.kind != Blocked {
            erase(tx, other, me.user)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

/// Nothing changes for the other person, who is not told: hiding is up to the client.
async fn ignore(State(app): State<Arc<App>>, me: Login, P(other): P<Snowflake>) -> Result<StatusCode> {
    app.write(move |tx| {
        if other == me.user || !tx.knows(me.user, other)? {
            return Err(Error::UNKNOWN_USER);
        }
        tx.run(
            "INSERT INTO relationships (user_id, other_id, kind, since, ignored) VALUES (?, ?, 0, ?, 1)
             ON CONFLICT DO UPDATE SET ignored = 1",
            (me.user.db(), other.db(), now_ms().db()),
        )?;
        told(tx, me.user, other)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn unignore(State(app): State<Arc<App>>, me: Login, P(other): P<Snowflake>) -> Result<StatusCode> {
    app.write(move |tx| {
        let key = [me.user.db(), other.db()];
        if tx.run("UPDATE relationships SET ignored = 0 WHERE user_id = ? AND other_id = ? AND ignored", key)? == 0 {
            return Err(Error::UNKNOWN_USER);
        }
        // Nothing may be left between them.
        let sql = "DELETE FROM relationships WHERE user_id = ? AND other_id = ? AND kind = 0";
        if tx.run(sql, key)? > 0 {
            tx.emit(Audience::user(me.user), "RELATIONSHIP_REMOVE", &json!({"id": other, "type": 0}))?;
        } else {
            told(tx, me.user, other)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Rename {
    nickname: Option<String>,
}

async fn rename(
    State(app): State<Arc<App>>,
    me: Login,
    P(other): P<Snowflake>,
    In(r): In<Rename>,
) -> Result<StatusCode> {
    let nickname = text("nickname", r.nickname, 32)?;
    app.write(move |tx| {
        let sql = "UPDATE relationships SET nickname = ? WHERE user_id = ? AND other_id = ? AND kind = 1";
        if tx.run(sql, (nickname, me.user.db(), other.db()))? == 0 {
            return Err(Error::UNKNOWN_USER);
        }
        told(tx, me.user, other)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

// ---- Notes ----------------------------------------------------------------

async fn notes(State(app): State<Arc<App>>, me: Login) -> Result<Json<Map<String, Value>>> {
    app.read(move |cx| {
        let sql = "SELECT other_id, note FROM notes WHERE user_id = ?";
        let all = cx.all(sql, [me.user.db()], |r| Ok((r.id(0)?.to_string(), Value::String(r.get(1)?))))?;
        Ok(Json(all.into_iter().collect()))
    })
    .await
}

async fn note(State(app): State<Arc<App>>, me: Login, P(other): P<Snowflake>) -> Result<Json<Value>> {
    app.read(move |cx| {
        let sql = "SELECT note FROM notes WHERE user_id = ? AND other_id = ?";
        let note: String = cx.one(sql, [me.user.db(), other.db()], |r| r.get(0))?.ok_or(Error::UNKNOWN_USER)?;
        Ok(Json(json!({"user_id": me.user, "note_user_id": other, "note": note})))
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SetNote {
    note: Option<String>,
}

async fn set_note(
    State(app): State<Arc<App>>,
    me: Login,
    P(other): P<Snowflake>,
    In(n): In<SetNote>,
) -> Result<StatusCode> {
    let note = text("note", n.note, 1000)?;
    app.write(move |tx| {
        if !tx.knows(me.user, other)? {
            return Err(Error::UNKNOWN_USER);
        }
        let key = [me.user.db(), other.db()];
        tx.run("DELETE FROM notes WHERE user_id = ? AND other_id = ?", key)?;
        if let Some(note) = &note {
            tx.run("INSERT INTO notes (user_id, other_id, note) VALUES (?, ?, ?)", (key[0], key[1], note))?;
        }
        let event = json!({"id": other, "note": note.unwrap_or_default()});
        tx.emit(Audience::user(me.user), "USER_NOTE_UPDATE", &event)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}
