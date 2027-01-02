//! Reactions, pins and poll votes.

use super::{In, P, Q};
use crate::{
    app::{Access, App, Tx},
    auth::Login,
    error::{Error, Result},
    hub::Audience,
    id::{iso, now_ms, parse_iso},
    limit,
    messages::{Draft, poll_ended, stored_emoji},
    store::{self, RowExt, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{delete, get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::*;

pub const MAX_PINS: u32 = 250;
const MAX_KINDS: usize = 20;

pub fn router() -> Router<Arc<App>> {
    let on = "/channels/{id}/messages/{message}/reactions";
    Router::new()
        .route(on, delete(clear))
        .route(&format!("{on}/{{emoji}}"), get(users).delete(clear_emoji))
        .route(&format!("{on}/{{emoji}}/@me"), put(react).delete(unreact))
        .route(&format!("{on}/{{emoji}}/{{user}}"), delete(remove))
        // Some clients put the kind of reaction in the path.
        .route(&format!("{on}/{{emoji}}/{{kind}}/@me"), delete(unreact_kind))
        .route("/channels/{id}/pins", get(pins))
        .route("/channels/{id}/messages/pins", get(pins_page))
        .route("/channels/{id}/pins/{message}", put(pin).delete(unpin))
        .route("/channels/{id}/messages/pins/{message}", put(pin).delete(unpin))
        .route("/channels/{id}/pins/ack", post(async |_: Login| StatusCode::NO_CONTENT))
        .route("/channels/{id}/polls/{message}/answers/{answer}", get(voters))
        .route("/channels/{id}/polls/{message}/answers/@me", put(vote))
        .route("/channels/{id}/polls/{message}/expire", post(end_poll))
}

// ---- Reactions ------------------------------------------------------------

/// `name:id` or a Unicode emoji, as the key under which it is stored.
fn emoji_key(emoji: &str) -> Result<String> {
    if let Some((_, id)) = emoji.rsplit_once(':') {
        return id.parse::<Snowflake>().map(|id| id.to_string()).map_err(|_| Error::UNKNOWN_EMOJI);
    }
    let plausible = !emoji.is_empty()
        && emoji.len() <= 64
        && !emoji.is_ascii()
        && !emoji.chars().any(|c| c.is_alphabetic() || c.is_control() || c.is_whitespace());
    if plausible { Ok(emoji.to_owned()) } else { Err(Error::UNKNOWN_EMOJI) }
}

/// Finds a custom emoji and checks that it may be used here.
fn usable_emoji(tx: &Tx, me: Snowflake, access: &Access, key: &str) -> Result<Emoji> {
    let Ok(id) = key.parse::<Snowflake>() else { return Ok(stored_emoji(key, key.into(), false)) };
    let sql = "SELECT name, animated, guild_id FROM emojis WHERE id = ?";
    let (name, animated, home) =
        tx.one(sql, [id.db()], |r| Ok((r.get(0)?, r.get(1)?, r.id(2)?)))?.ok_or(Error::UNKNOWN_EMOJI)?;
    if access.channel.guild_id != Some(home) {
        tx.guild_of(me, home).map_err(|_| Error::UNKNOWN_EMOJI)?;
        access.require(Permissions::USE_EXTERNAL_EMOJIS)?;
    }
    Ok(stored_emoji(key, name, animated))
}

async fn react(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message, emoji)): P<(Snowflake, Snowflake, String)>,
) -> Result<StatusCode> {
    app.limits.check(limit::REACTION, me.user)?;
    let key = emoji_key(&emoji)?;
    app.write(move |tx| {
        let access = tx.access_with(me.user, id, Permissions::READ_MESSAGE_HISTORY)?;
        tx.refuse_blocked(me.user, &access)?;
        access.refuse_timed_out(me.user)?;
        let present = tx.message(me.user, id, message)?.reactions;
        let known = present.iter().map(|r| &r.emoji).find(|e| stored_key(e) == key);
        let emoji = match known {
            // Joining in needs no permission of its own.
            Some(emoji) => emoji.clone(),
            None if present.len() >= MAX_KINDS => return Err(Error::TOO_MANY_REACTIONS),
            None => {
                access.require(Permissions::ADD_REACTIONS)?;
                usable_emoji(tx, me.user, &access, &key)?
            }
        };
        let added = tx.run(
            "INSERT OR IGNORE INTO reactions (message_id, emoji, user_id, emoji_name, animated, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
            (message.db(), &key, me.user.db(), emoji.name.as_deref().unwrap_or("_"), emoji.animated, now_ms().db()),
        )?;
        if added > 0 {
            announce(tx, &access, "MESSAGE_REACTION_ADD", me.user, message, emoji)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

fn stored_key(emoji: &Emoji) -> String {
    emoji.id.map_or_else(|| emoji.name.clone().unwrap_or_default(), |id| id.to_string())
}

fn announce(
    tx: &mut Tx,
    access: &Access,
    name: &'static str,
    user_id: Snowflake,
    message_id: Snowflake,
    emoji: Emoji,
) -> Result<()> {
    let (channel_id, guild_id) = (access.channel.id, access.channel.guild_id);
    let event = gateway::ReactionEvent { user_id, channel_id, message_id, guild_id, emoji, ..Default::default() };
    tx.emit(access.audience(), name, &event)
}

async fn unreact(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message, emoji)): P<(Snowflake, Snowflake, String)>,
) -> Result<StatusCode> {
    {
        let user = me.user;
        remove_reaction(app, me, id, message, emoji, user).await
    }
}

async fn unreact_kind(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message, emoji, _kind)): P<(Snowflake, Snowflake, String, u8)>,
) -> Result<StatusCode> {
    {
        let user = me.user;
        remove_reaction(app, me, id, message, emoji, user).await
    }
}

async fn remove(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message, emoji, user)): P<(Snowflake, Snowflake, String, Snowflake)>,
) -> Result<StatusCode> {
    remove_reaction(app, me, id, message, emoji, user).await
}

async fn remove_reaction(
    app: Arc<App>,
    me: Login,
    id: Snowflake,
    message: Snowflake,
    emoji: String,
    user: Snowflake,
) -> Result<StatusCode> {
    app.limits.check(limit::REACTION, me.user)?;
    let key = emoji_key(&emoji)?;
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        if user != me.user {
            access.require(Permissions::MANAGE_MESSAGES)?;
        }
        tx.message(me.user, id, message)?;
        let removed = tx.one(
            "DELETE FROM reactions WHERE message_id = ? AND emoji = ? AND user_id = ? RETURNING emoji_name, animated",
            (message.db(), &key, user.db()),
            |r| Ok(stored_emoji(&key, r.get(0)?, r.get(1)?)),
        )?;
        if let Some(emoji) = removed {
            announce(tx, &access, "MESSAGE_REACTION_REMOVE", user, message, emoji)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn clear(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let access = tx.access_with(me.user, id, Permissions::MANAGE_MESSAGES)?;
        tx.message(me.user, id, message)?;
        tx.run("DELETE FROM reactions WHERE message_id = ?", [message.db()])?;
        announce(tx, &access, "MESSAGE_REACTION_REMOVE_ALL", me.user, message, Emoji::default())?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn clear_emoji(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message, emoji)): P<(Snowflake, Snowflake, String)>,
) -> Result<StatusCode> {
    let key = emoji_key(&emoji)?;
    app.write(move |tx| {
        let access = tx.access_with(me.user, id, Permissions::MANAGE_MESSAGES)?;
        let present = tx.message(me.user, id, message)?.reactions;
        let emoji = present.into_iter().map(|r| r.emoji).find(|e| stored_key(e) == key);
        let emoji = emoji.ok_or(Error::UNKNOWN_EMOJI)?;
        tx.run("DELETE FROM reactions WHERE message_id = ? AND emoji = ?", (message.db(), &key))?;
        announce(tx, &access, "MESSAGE_REACTION_REMOVE_EMOJI", me.user, message, emoji)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct UsersPage {
    after: Snowflake,
    limit: Option<u32>,
}

impl UsersPage {
    fn limit(&self) -> u32 {
        self.limit.unwrap_or(25).clamp(1, 100)
    }
}

async fn users(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message, emoji)): P<(Snowflake, Snowflake, String)>,
    Q(page): Q<UsersPage>,
) -> Result<Json<Vec<User>>> {
    let key = emoji_key(&emoji)?;
    app.read(move |cx| {
        cx.access_with(me.user, id, Permissions::READ_MESSAGE_HISTORY)?;
        cx.message(me.user, id, message)?;
        let sql =
            "SELECT user_id FROM reactions WHERE message_id = ? AND emoji = ? AND user_id > ? ORDER BY user_id LIMIT ?";
        let ids = cx.all(sql, (message.db(), &key, page.after.db(), page.limit()), |r| r.id(0))?;
        Ok(Json(store::users(cx, &ids)?))
    })
    .await
}

// ---- Pins -----------------------------------------------------------------

fn pinned(cx: &crate::app::Ctx, me: Snowflake, id: Snowflake, before: u64, limit: u32) -> Result<Vec<(u64, Message)>> {
    cx.access_with(me, id, Permissions::READ_MESSAGE_HISTORY)?;
    let sql =
        "SELECT id, pinned_at FROM messages WHERE channel_id = ? AND pinned_at < ? ORDER BY pinned_at DESC LIMIT ?";
    let ids = cx.all(sql, (id.db(), before.db(), limit), |r| Ok((r.id(0)?, r.uint(1)?)))?;
    ids.into_iter().map(|(message, at)| Ok((at, cx.message(me, id, message)?))).collect()
}

async fn pins(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<Message>>> {
    app.read(move |cx| {
        let all = pinned(cx, me.user, id, i64::MAX as u64, MAX_PINS)?;
        Ok(Json(all.into_iter().map(|(_, m)| m).collect()))
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PinsPage {
    before: Option<String>,
    limit: Option<u32>,
}

async fn pins_page(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    Q(page): Q<PinsPage>,
) -> Result<Json<Value>> {
    app.read(move |cx| {
        let limit = page.limit.unwrap_or(50).clamp(1, 50);
        let before = page.before.as_deref().and_then(parse_iso).unwrap_or(i64::MAX as u64);
        let mut found = pinned(cx, me.user, id, before, limit + 1)?;
        let more = found.len() > limit as usize;
        found.truncate(limit as usize);
        let items: Vec<_> = found.into_iter().map(|(at, m)| json!({"pinned_at": iso(at), "message": m})).collect();
        Ok(Json(json!({"items": items, "has_more": more})))
    })
    .await
}

/// In a conversation, anyone may pin.
fn may_pin(access: &Access) -> Result<()> {
    if access.guild.is_none() { Ok(()) } else { access.require(Permissions::MANAGE_MESSAGES) }
}

fn pins_changed(tx: &mut Tx, access: &Access) -> Result<()> {
    let (channel_id, guild_id) = (access.channel.id, access.channel.guild_id);
    let last: Option<i64> =
        tx.value("SELECT max(pinned_at) FROM messages WHERE channel_id = ? AND pinned_at > 0", [channel_id.db()])?;
    let event = gateway::ChannelPins { channel_id, guild_id, last_pin_timestamp: last.map(|t| iso(t as u64)) };
    tx.emit(access.audience(), "CHANNEL_PINS_UPDATE", &event)
}

async fn pin(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        may_pin(&access)?;
        tx.refuse_blocked(me.user, &access)?;
        let old = tx.message(me.user, id, message)?;
        if old.pinned {
            return Ok(StatusCode::NO_CONTENT);
        }
        // It says so in a message, which counts as any other.
        tx.app.limits.check(limit::MESSAGE, (me.user, id))?;
        let sql = "SELECT count(*) FROM messages WHERE channel_id = ? AND pinned_at > 0";
        if tx.value::<u32>(sql, [id.db()])? >= MAX_PINS {
            return Err(Error::TOO_MANY_PINS);
        }
        tx.run("UPDATE messages SET pinned_at = ? WHERE id = ?", [now_ms().db(), message.db()])?;
        tx.updated(me.user, &access, message)?;
        pins_changed(tx, &access)?;
        let reference = MessageReference { message_id: Some(message), ..Default::default() };
        let draft = Draft { kind: MessageKind::ChannelPinnedMessage, reference: Some(reference), ..Default::default() };
        tx.post(me.user, &access, draft)?;
        audit_pin(tx, &me, &access, audit::MESSAGE_PIN, &old)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

fn audit_pin(tx: &mut Tx, me: &Login, access: &Access, action: u32, message: &Message) -> Result<()> {
    let Some(guild) = access.channel.guild_id else { return Ok(()) };
    let options = json!({"channel_id": access.channel.id, "message_id": message.id});
    tx.audit(me, guild, action, message.author.id, Vec::new(), options)
}

async fn unpin(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        may_pin(&access)?;
        tx.refuse_blocked(me.user, &access)?;
        let old = tx.message(me.user, id, message)?;
        tx.run("UPDATE messages SET pinned_at = NULL WHERE id = ?", [message.db()])?;
        tx.updated(me.user, &access, message)?;
        pins_changed(tx, &access)?;
        if old.pinned {
            audit_pin(tx, &me, &access, audit::MESSAGE_UNPIN, &old)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

// ---- Polls ----------------------------------------------------------------

fn poll_of(tx: &Tx, me: Snowflake, id: Snowflake, message: Snowflake) -> Result<(Message, Poll)> {
    let message = tx.message(me, id, message)?;
    let poll = message.poll.clone().ok_or(Error::UNKNOWN_MESSAGE)?;
    if poll_ended(&poll) { Err(Error::POLL_EXPIRED) } else { Ok((message, poll)) }
}

#[derive(Deserialize)]
struct Vote {
    answer_ids: Vec<Value>,
}

async fn vote(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message_id)): P<(Snowflake, Snowflake)>,
    In(v): In<Vote>,
) -> Result<StatusCode> {
    app.limits.check(limit::REACTION, me.user)?;
    // Sent as strings or numbers depending on the client.
    let read = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok()).and_then(|n| u32::try_from(n).ok());
    let wanted: Vec<u32> = v.answer_ids.iter().map(read).collect::<Option<_>>().ok_or(Error::INVALID_FORM)?;
    app.write(move |tx| {
        let access = tx.access_with(me.user, id, Permissions::READ_MESSAGE_HISTORY)?;
        tx.refuse_blocked(me.user, &access)?;
        access.refuse_timed_out(me.user)?;
        let (_, poll) = poll_of(tx, me.user, id, message_id)?;
        if (wanted.len() > 1 && !poll.allow_multiselect)
            || wanted.iter().any(|w| !poll.answers.iter().any(|a| a.answer_id == *w))
        {
            return Err(Error::field("answer_ids", "INVALID_POLL_ANSWER", "Not an answer of this poll."));
        }
        let key = [message_id.db(), me.user.db()];
        let before: Vec<u32> =
            tx.all("SELECT answer_id FROM poll_votes WHERE message_id = ? AND user_id = ?", key, |r| r.get(0))?;
        let removed = before.iter().filter(|a| !wanted.contains(a));
        let added = wanted.iter().filter(|a| !before.contains(a));
        for (answers, sql, name) in [
            (
                removed.copied().collect::<Vec<_>>(),
                "DELETE FROM poll_votes WHERE message_id = ? AND user_id = ? AND answer_id = ?",
                "MESSAGE_POLL_VOTE_REMOVE",
            ),
            (
                added.copied().collect(),
                "INSERT OR IGNORE INTO poll_votes (message_id, user_id, answer_id) VALUES (?, ?, ?)",
                "MESSAGE_POLL_VOTE_ADD",
            ),
        ] {
            for answer_id in answers {
                tx.run(sql, (message_id.db(), me.user.db(), answer_id))?;
                let mut event = serde_json::to_value(gateway::PollVote {
                    user_id: me.user,
                    channel_id: id,
                    message_id,
                    answer_id,
                })?;
                event["guild_id"] = json!(access.channel.guild_id);
                tx.emit(access.audience(), name, &event)?;
            }
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn voters(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message, answer)): P<(Snowflake, Snowflake, u32)>,
    Q(page): Q<UsersPage>,
) -> Result<Json<Value>> {
    app.read(move |cx| {
        cx.access_with(me.user, id, Permissions::READ_MESSAGE_HISTORY)?;
        cx.message(me.user, id, message)?;
        let sql = "SELECT user_id FROM poll_votes WHERE message_id = ? AND answer_id = ? AND user_id > ?
                   ORDER BY user_id LIMIT ?";
        let ids = cx.all(sql, (message.db(), answer, page.after.db(), page.limit()), |r| r.id(0))?;
        Ok(Json(json!({"users": store::users(cx, &ids)?})))
    })
    .await
}

async fn end_poll(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message_id)): P<(Snowflake, Snowflake)>,
) -> Result<Json<Message>> {
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        let (message, mut poll) = poll_of(tx, me.user, id, message_id)?;
        if message.author.id != me.user {
            return Err(Error::MISSING_PERMISSIONS);
        }
        poll.results = None;
        poll.expiry = Some(iso(now_ms()));
        let sql = "UPDATE messages SET poll = ? WHERE id = ?";
        tx.run(sql, (serde_json::to_string(&poll)?, message_id.db()))?;
        // Results tell each voter what they chose: one event for each.
        let voters = tx.all("SELECT DISTINCT user_id FROM poll_votes WHERE message_id = ?", [message_id.db()], |r| r.id(0))?;
        let event = |poll: &Option<Poll>| {
            json!({"id": message_id, "channel_id": id, "guild_id": access.channel.guild_id, "poll": poll})
        };
        let ended = tx.message(Snowflake::default(), id, message_id)?;
        tx.emit(access.audience(), "MESSAGE_UPDATE", &event(&ended.poll))?;
        for voter in voters {
            if super::messages::can_read(tx, voter, id)? {
                let seen = tx.message(voter, id, message_id)?;
                tx.emit(Audience::user(voter), "MESSAGE_UPDATE", &event(&seen.poll))?;
            }
        }
        tx.message(me.user, id, message_id).map(Json)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::emoji_key;

    #[test]
    fn reactions_accept_emojis_only() {
        assert_eq!(emoji_key("party:123").unwrap(), "123");
        assert_eq!(emoji_key("👍🏽").unwrap(), "👍🏽");
        assert_eq!(emoji_key("1️⃣").unwrap(), "1️⃣");
        for bad in ["", "ok", "é", "a:b", "👍 text"] {
            assert!(emoji_key(bad).is_err(), "{bad}");
        }
    }
}
