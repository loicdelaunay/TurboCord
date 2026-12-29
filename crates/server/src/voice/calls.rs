//! Calls of private conversations and groups: they start with the first person and end with the
//! last one, and ring at those who are asked for. Only the people of the conversation hear of them.
//!
//! Who is there is in the hub, like the people of voice channels. Everything here changes while the
//! writer of the database is held, and the lock is never kept while taking another one.

use super::states::Change;
use crate::{
    app::{Access, App, Ctx, Tx},
    error::{Error, Result},
    gateway::session::Packet,
    hub::Audience,
    id::{iso, now_ms},
    limit,
    messages::{Draft, update_payload},
    store::{self, RowExt, Sql, ToDb},
};
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Duration,
};
use turbocord_model::*;

/// A call going on.
struct Ongoing {
    /// The one that says so in the conversation.
    message: Snowflake,
    /// Everybody who took part.
    people: Vec<Snowflake>,
    /// Who is being called, and which time it is: a former time that ends says nothing of this one.
    ringing: BTreeMap<Snowflake, u64>,
}

#[derive(Default)]
struct Inner {
    /// By conversation.
    calls: HashMap<Snowflake, Ongoing>,
    /// Counts the times that somebody was called.
    rings: u64,
}

#[derive(Default)]
pub struct Calls(Mutex<Inner>);

impl Calls {
    fn is_on(&self, channel: Snowflake) -> bool {
        self.0.lock().calls.contains_key(&channel)
    }
}

/// Refuses a call where a message would be.
fn refuse(cx: &Ctx, user: Snowflake, access: &Access) -> Result<()> {
    cx.refuse_blocked(user, access)?;
    cx.refuse_deleted(user, access)
}

fn conversation(cx: &Ctx, user: Snowflake, channel: Snowflake) -> Result<Access> {
    let access = cx.access(user, channel)?;
    if access.guild.is_some() { Err(Error::WRONG_CHANNEL_TYPE) } else { Ok(access) }
}

/// Whether `user` may ring there. Anybody of a common guild may write to someone, but only rings at
/// friends, or at those who wrote to them once. The people of a group were brought together by friends.
fn is_known(cx: &Ctx, user: Snowflake, access: &Access) -> Result<bool> {
    let other = access.people.iter().find(|u| **u != user).filter(|_| access.channel.kind == ChannelKind::Dm);
    let Some(other) = other else { return Ok(true) };
    let friends = store::relationship(cx, *other, user)?.is_some_and(|r| r.kind == RelationshipKind::Friend);
    let wrote = "SELECT 1 FROM messages WHERE author_id = ? AND channel_id = ?";
    Ok(friends || cx.exists(wrote, [other.db(), access.channel.id.db()])?)
}

/// Whether `user` may call there: what a client asks before it does.
pub fn is_ringable(cx: &Ctx, user: Snowflake, channel: Snowflake) -> Result<bool> {
    let access = conversation(cx, user, channel)?;
    let possible = cx.app.voice.is_on() && access.people.len() > 1 && refuse(cx, user, &access).is_ok();
    Ok(possible && is_known(cx, user, &access)?)
}

/// Checks that `user` may be in the call of a conversation, and announces that call if it is a new
/// one: the message comes first. Returns that message.
pub fn prepare(tx: &mut Tx, user: Snowflake, channel: Snowflake) -> Result<Option<Snowflake>> {
    let access = conversation(tx, user, channel)?;
    refuse(tx, user, &access)?;
    if tx.app.voice.private.is_on(channel) {
        return Ok(None);
    }
    tx.app.limits.check(limit::CALL, user)?;
    let call = Some(vec![user]);
    let message = tx.post(user, &access, Draft { kind: MessageKind::Call, call, ..Default::default() })?;
    Ok(Some(message.id))
}

/// `CALL_CREATE`, for whoever hears of a call that goes on already.
pub fn announcement(cx: &Ctx, channel: Snowflake) -> Result<Option<Arc<Packet>>> {
    let Some((message, ringing)) = cx.app.voice.private.see(channel) else { return Ok(None) };
    let there = cx.app.hub.voices(|s| s.guild_id.is_none() && s.channel_id == Some(channel));
    let states = there.into_iter().map(|v| v.state).collect();
    created(channel, message, ringing, states).map(Some)
}

fn created(
    channel_id: Snowflake,
    message: Snowflake,
    ringing: Vec<Snowflake>,
    states: Vec<VoiceState>,
) -> Result<Arc<Packet>> {
    let message_id = Some(message);
    let call = gateway::Call { channel_id, message_id, region: None, ringing, voice_states: Some(states) };
    Ok(Packet::new("CALL_CREATE", &call)?)
}

impl Calls {
    fn see(&self, channel: Snowflake) -> Option<(Snowflake, Vec<Snowflake>)> {
        let inner = self.0.lock();
        inner.calls.get(&channel).map(|call| (call.message, call.ringing.keys().copied().collect()))
    }

    /// Stops calling some people. Returns whether one of them was.
    fn hush(&self, channel: Snowflake, stops: impl Fn(Snowflake, u64) -> bool) -> bool {
        let mut inner = self.0.lock();
        let Some(call) = inner.calls.get_mut(&channel) else { return false };
        let before = call.ringing.len();
        call.ringing.retain(|user, time| !stops(*user, *time));
        call.ringing.len() < before
    }
}

/// Someone is about to be shown in the call of a conversation. `message` is that of a new call.
pub fn enter(cx: &Ctx, state: &VoiceState, message: Option<Snowflake>) -> Result<()> {
    let (calls, user) = (&cx.app.voice.private, state.user_id);
    let Some(channel) = state.channel_id.filter(|_| state.guild_id.is_none()) else { return Ok(()) };
    if let Some(message) = message {
        let call = Ongoing { message, people: vec![user], ringing: BTreeMap::new() };
        calls.0.lock().calls.insert(channel, call);
        let packet = created(channel, message, Vec::new(), vec![state.clone()])?;
        cx.app.hub.publish(&audience(cx, channel)?, &packet);
        return Ok(());
    }
    let newcomer = {
        let mut inner = calls.0.lock();
        inner.calls.get_mut(&channel).filter(|call| !call.people.contains(&user)).map(|call| {
            call.people.push(user);
            (call.message, call.people.clone())
        })
    };
    if let Some((message, people)) = newcomer {
        // Written at once: a server that stops badly still knows who did not miss the call.
        cx.run("UPDATE calls SET people = ? WHERE message_id = ?", (serde_json::to_string(&people)?, message.db()))?;
    }
    // Answered, on any device.
    if calls.hush(channel, |called, _| called == user) {
        update(cx, channel)?;
    }
    Ok(())
}

/// Someone is not shown any more in the call of a conversation. It ends with the last one.
pub fn left(cx: &Ctx, channel: Snowflake) -> Result<()> {
    let there = |s: &VoiceState| s.guild_id.is_none() && s.channel_id == Some(channel);
    if !cx.app.hub.voices(there).is_empty() {
        return Ok(());
    }
    let ended = cx.app.voice.private.0.lock().calls.remove(&channel);
    let Some(call) = ended else { return Ok(()) };
    conclude(cx, channel, call.message)?;
    let event = gateway::CallDelete { channel_id: channel, unavailable: false };
    cx.app.hub.publish(&audience(cx, channel)?, &Packet::new("CALL_DELETE", &event)?);
    Ok(())
}

/// Writes in the message of a call that it is over.
pub fn conclude(cx: &Ctx, channel: Snowflake, message: Snowflake) -> Result<()> {
    let sql = "UPDATE calls SET ended = ? WHERE message_id = ? AND ended IS NULL";
    // The message may have been deleted, or its conversation.
    if cx.run(sql, [now_ms().db(), message.db()])? > 0 {
        // What depends on who looks is left out.
        let payload = update_payload(&cx.message(Snowflake(0), channel, message)?, None)?;
        cx.app.hub.publish(&audience(cx, channel)?, &Packet::new("MESSAGE_UPDATE", &payload)?);
    }
    Ok(())
}

fn audience(cx: &Ctx, channel: Snowflake) -> Result<Audience> {
    Ok(Audience::Users(store::recipients(cx, channel)?))
}

fn update(cx: &Ctx, channel: Snowflake) -> Result<()> {
    let Some((message, ringing)) = cx.app.voice.private.see(channel) else { return Ok(()) };
    let message_id = Some(message);
    let call = gateway::Call { channel_id: channel, message_id, region: None, ringing, voice_states: None };
    cx.app.hub.publish(&audience(cx, channel)?, &Packet::new("CALL_UPDATE", &call)?);
    Ok(())
}

/// Someone in a call asks others to come: everybody, or the ones named.
pub fn ask(tx: &mut Tx, user: Snowflake, channel: Snowflake, named: Option<Vec<Snowflake>>) -> Result<()> {
    let access = conversation(tx, user, channel)?;
    let place = |who| tx.app.hub.voice(who).filter(|p| p.state.guild_id.is_none()).and_then(|p| p.state.channel_id);
    if place(user) != Some(channel) {
        return Err(Error::NOT_IN_VOICE);
    }
    let (_, already) = tx.app.voice.private.see(channel).ok_or(Error::NOT_IN_VOICE)?;
    if !is_known(tx, user, &access)? {
        return Err(Error::CANNOT_MESSAGE_USER);
    }
    tx.app.limits.check(limit::RING, user)?;
    let mut called = Vec::new();
    for other in access.people.iter().copied().filter(|other| *other != user && !already.contains(other)) {
        if named.as_ref().is_some_and(|named| !named.contains(&other)) || place(other) == Some(channel) {
            continue;
        }
        // In a group, those who do not want to hear of someone are not disturbed by them. It is not
        // said to anybody.
        if store::relationship(tx, other, user)?.is_some_and(|r| r.kind == RelationshipKind::Blocked) {
            continue;
        }
        tx.app.limits.check(limit::RING_ONE, (user, other))?;
        called.push(other);
    }
    if !called.is_empty() {
        tx.voice(Change::Ring { channel, users: called });
    }
    Ok(())
}

/// Stops calling oneself, on every device, or others when one is in the call.
pub fn hush(tx: &mut Tx, user: Snowflake, channel: Snowflake, named: Option<Vec<Snowflake>>) -> Result<()> {
    conversation(tx, user, channel)?;
    let users = named.unwrap_or_else(|| vec![user]);
    let there =
        tx.app.hub.voice(user).is_some_and(|p| p.state.guild_id.is_none() && p.state.channel_id == Some(channel));
    if !there && users.iter().any(|named| *named != user) {
        return Err(Error::NOT_IN_VOICE);
    }
    tx.voice(Change::Hush { channel, users });
    Ok(())
}

pub fn ring(cx: &Ctx, channel: Snowflake, users: &[Snowflake]) -> Result<()> {
    let time = {
        let mut inner = cx.app.voice.private.0.lock();
        inner.rings += 1;
        let time = inner.rings;
        let Some(call) = inner.calls.get_mut(&channel) else { return Ok(()) };
        call.ringing.extend(users.iter().map(|user| (*user, time)));
        time
    };
    update(cx, channel)?;
    let (app, length) = (cx.app.clone(), Duration::from_secs(cx.app.config.voice.ring_seconds.into()));
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(async move {
            tokio::time::sleep(length).await;
            let stopped = app.write(move |tx| {
                tx.voice(Change::RingOver { channel, time });
                Ok(())
            });
            if let Err(e) = stopped.await {
                tracing::error!("voice: {e:?}");
            }
        });
    }
    Ok(())
}

pub fn stop_ringing(cx: &Ctx, channel: Snowflake, stops: impl Fn(Snowflake, u64) -> bool) -> Result<()> {
    if cx.app.voice.private.hush(channel, stops) { update(cx, channel) } else { Ok(()) }
}

/// Someone came into a conversation where a call may be going on.
pub fn reveal(cx: &Ctx, user: Snowflake, channel: Snowflake) -> Result<()> {
    if let Some(packet) = announcement(cx, channel)? {
        cx.app.hub.publish(&Audience::user(user), &packet);
    }
    Ok(())
}

/// Nobody is in a call any more: the server stops. Clients call again by themselves when it is back.
pub fn stop(app: &Arc<App>) -> Result<()> {
    app.voice.private.0.lock().calls.clear();
    app.write_now(|tx| Ok(tx.run("UPDATE calls SET ended = ? WHERE ended IS NULL", [now_ms().db()]).map(|_| ())?))
}

/// Ends the calls of a server that did not stop properly. How long they lasted is not known.
pub fn repair(app: &Arc<App>) -> Result<()> {
    app.write_now(|tx| {
        for message in tx.all("SELECT message_id FROM calls WHERE ended IS NULL", [], |r| r.id(0))? {
            tx.run("UPDATE calls SET ended = ? WHERE message_id = ?", [message.timestamp_ms().db(), message.db()])?;
        }
        Ok(())
    })
}

/// What the message of a call says of it.
pub fn told(cx: &Ctx, message: Snowflake) -> anyhow::Result<Option<Box<MessageCall>>> {
    let sql = "SELECT people, ended FROM calls WHERE message_id = ?";
    let call = cx.one(sql, [message.db()], |r| {
        let ended = r.get::<_, Option<i64>>(1)?.map(|at| iso(at as u64));
        Ok(MessageCall { participants: r.json(0)?.unwrap_or_default(), ended_timestamp: ended })
    })?;
    Ok(call.map(Box::new))
}
