//! Who is in which voice channel, as shown to everybody, and what decides on it: permissions,
//! limits, moderators. One place at a time for each account, whatever its devices.
//!
//! Every change is made while holding the writer of the database, like the others: see
//! [`crate::hub`].

use super::{Rules, TicketId, calls, status, streams};
use crate::{
    app::{App, Ctx, Tx},
    error::{Error, Result},
    gateway::session::{Packet, Session},
    guild::GuildState,
    limit, store,
};
use serde::Serialize;
use std::sync::Arc;
use turbocord_model::{
    gateway::{StreamKey, UpdateVoiceState},
    voice::close,
    *,
};

/// Bits per second of a channel that says nothing, and bounds of what it may say.
pub const BITRATE: u32 = 64_000;
pub const BITRATES: std::ops::RangeInclusive<u32> = 8_000..=128_000;
/// Of the setting that limits the people of a channel.
pub const MAX_USER_LIMIT: u32 = 99;

/// Someone in a voice channel.
#[derive(Clone, PartialEq)]
pub struct Presence {
    /// Without the member.
    pub state: VoiceState,
    /// Moved here by someone who may: not being allowed to connect does not make them leave.
    pub brought: bool,
}

/// To be done once the rest of a change is saved.
pub enum Change {
    /// A client joins, or asks again how to connect.
    Enter {
        session: Arc<Session>,
        presence: Presence,
        /// The message of the private call they start.
        call: Option<Snowflake>,
    },
    /// Something about themselves, without connecting again.
    Update(Presence),
    Move {
        user: Snowflake,
        channel: Snowflake,
    },
    Leave {
        user: Snowflake,
    },
    /// Someone lost the conversation where they may be in a call, or be called.
    Quit {
        user: Snowflake,
        channel: Snowflake,
    },
    /// They see a conversation since a moment ago.
    Reveal {
        user: Snowflake,
        channel: Snowflake,
    },
    /// People are called to a private call.
    Ring {
        channel: Snowflake,
        users: Vec<Snowflake>,
    },
    /// They answered, or somebody gave up.
    Hush {
        channel: Snowflake,
        users: Vec<Snowflake>,
    },
    /// Nobody answered that time.
    RingOver {
        channel: Snowflake,
        time: u64,
    },
    /// Someone is not in a stream, whatever they asked.
    Forsake {
        user: Snowflake,
        key: StreamKey,
    },
    /// What a channel says of itself.
    Status {
        guild: Snowflake,
        channel: Snowflake,
        status: Option<String>,
    },
    /// Something about a shared screen.
    Stream {
        session: Arc<Session>,
        ask: streams::Ask,
    },
}

/// `VOICE_SERVER_UPDATE`. The address has no scheme.
#[derive(Serialize)]
struct Server<'a> {
    token: &'a str,
    guild_id: Option<Snowflake>,
    /// Instead of the guild for a private call.
    #[serde(skip_serializing_if = "Option::is_none")]
    channel_id: Option<Snowflake>,
    endpoint: &'a str,
}

/// What everybody may do in a private call.
const IN_PRIVATE: Permissions = Permissions::SPEAK.union(Permissions::STREAM);

fn permissions(guild: Option<&GuildState>, state: &VoiceState) -> Permissions {
    guild.map_or(IN_PRIVATE, |g| g.channel_permissions(state.user_id, state.channel_id.unwrap_or_default()))
}

/// What `user` may do in a channel, given what is said of them there. No guild for a private call.
fn judge(guild: Option<&GuildState>, state: &VoiceState) -> Rules {
    let channel = state.channel_id.unwrap_or_default();
    let perms = permissions(guild, state);
    Rules {
        // Those who chose not to hear may talk all the same: bots that play music do.
        talks: !(state.suppress || state.mute || state.self_mute),
        shows: perms.contains(Permissions::STREAM),
        hears: !(state.deaf || state.self_deaf),
        priority: perms.contains(Permissions::PRIORITY_SPEAKER),
        bitrate: guild.and_then(|g| g.channels.get(&channel)?.bitrate).unwrap_or(BITRATE),
    }
}

/// `None` for someone who is in no channel.
pub fn rules(app: &App, user: Snowflake) -> Option<Rules> {
    let state = app.hub.voice(user)?.state;
    match state.guild_id {
        Some(id) => Some(judge(Some(&*app.hub.guild(id)?), &state)),
        None => Some(judge(None, &state)),
    }
}

/// Writes in a state what the guild decides: moderators and permissions.
fn settle(guild: Option<&GuildState>, state: &mut VoiceState) {
    let perms = permissions(guild, state);
    let member = guild.and_then(|g| g.members.get(&state.user_id));
    (state.mute, state.deaf) = member.map_or((false, false), |m| (m.mute, m.deaf));
    state.suppress = !perms.contains(Permissions::SPEAK);
    state.self_video &= perms.contains(Permissions::STREAM);
}

/// What a client asks about its own place (operation 4). What cannot be is ignored, as Discord
/// does: the client is told of its place, not of a refusal.
pub async fn update(app: &Arc<App>, session: &Arc<Session>, wanted: UpdateVoiceState) -> Result<()> {
    if !app.voice.is_on() {
        return Ok(());
    }
    let session = session.clone();
    app.write(move |tx| {
        let user = session.user;
        let now = tx.app.hub.voice(user);
        // The place taken from another device is not ours to give up.
        let ours = now.filter(|p| p.state.session_id == session.id);
        let Some(channel) = wanted.channel_id else {
            if ours.is_some() {
                tx.voice(Change::Leave { user });
            }
            return Ok(());
        };
        let guild = wanted.guild_id.map(|id| tx.guild_of(user, id)).transpose()?;
        let mut state = VoiceState {
            guild_id: wanted.guild_id,
            channel_id: Some(channel),
            user_id: user,
            session_id: session.id.clone(),
            self_mute: wanted.self_mute,
            self_deaf: wanted.self_deaf,
            self_video: wanted.self_video,
            ..Default::default()
        };
        settle(guild.as_deref(), &mut state);
        state.self_stream = streams::is_sharing(tx.app, &state);
        // The same place under another name is another one, which does not exist.
        let same = |p: &Presence| (p.state.guild_id, p.state.channel_id) == (wanted.guild_id, Some(channel));
        if let Some(ours) = ours.filter(same) {
            let presence = Presence { state, brought: ours.brought };
            // The same thing twice, or nobody at the other end, asks for another connection. A token
            // not used yet is no one: they may have gone elsewhere and back since, without a word.
            if presence != ours && tx.app.voice.is_connected(user) {
                tx.voice(Change::Update(presence));
                return Ok(());
            }
            tx.app.limits.check(limit::VOICE_JOIN, user)?;
            tx.voice(Change::Enter { session, presence, call: None });
            return Ok(());
        }
        let mut may_move = false;
        if let Some(guild) = &guild {
            let perms = guild.channel_permissions(user, channel);
            let is_voice = guild.channels.get(&channel).is_some_and(|c| c.kind == ChannelKind::Voice);
            if !is_voice || !perms.contains(Permissions::VIEW_CHANNEL | Permissions::CONNECT) {
                return Err(Error::MISSING_PERMISSIONS);
            }
            may_move = perms.contains(Permissions::MOVE_MEMBERS);
        }
        if is_full(tx, guild.as_deref(), user, channel, may_move) {
            return Ok(());
        }
        tx.app.limits.check(limit::VOICE_JOIN, user)?;
        let call = if guild.is_none() { calls::prepare(tx, user, channel)? } else { None };
        tx.voice(Change::Enter { session, presence: Presence { state, brought: false }, call });
        Ok(())
    })
    .await
}

/// Whether a channel, or the whole server, has no place left for `user`. Those who can move
/// people only care about the limits of the server.
pub fn is_full(cx: &Ctx, guild: Option<&GuildState>, user: Snowflake, channel: Snowflake, may_move: bool) -> bool {
    let limits = &cx.app.config.voice;
    let (everybody, here) = cx.app.hub.count_voices(channel, user);
    let own = guild.and_then(|g| g.channels.get(&channel)?.user_limit).filter(|n| *n > 0 && !may_move);
    let full = here >= limits.people_per_channel.min(own.unwrap_or(u32::MAX));
    if everybody >= limits.people {
        tracing::warn!("voice: someone was turned away, {everybody} people are talking (`voice.people`)");
    }
    full || everybody >= limits.people
}

/// Carries out a change, while `cx` still holds the writer.
pub fn apply(cx: &Ctx, change: Change) -> Result<()> {
    let app = cx.app;
    match change {
        Change::Enter { session, presence, call } => enter(cx, &session, presence, call),
        Change::Update(presence) => {
            let user = presence.state.user_id;
            show(cx, user, Some(presence))?;
            if let Some(rules) = rules(app, user) {
                app.voice.set_rules(user, rules);
            }
            Ok(())
        }
        Change::Move { user, channel } => {
            let Some(mut presence) = app.hub.voice(user) else { return Ok(()) };
            let Some(session) = app.hub.session(&presence.state.session_id) else { return Ok(()) };
            let Some(guild) = presence.state.guild_id.and_then(|id| app.hub.guild(id)) else { return Ok(()) };
            presence.state.channel_id = Some(channel);
            presence.brought = true;
            settle(Some(&guild), &mut presence.state);
            enter(cx, &session, presence, None)
        }
        Change::Leave { user } => leave(cx, user, close::DISCONNECTED),
        Change::Quit { user, channel } => {
            calls::stop_ringing(cx, channel, |called, _| called == user)?;
            let there = |p: Presence| p.state.guild_id.is_none() && p.state.channel_id == Some(channel);
            if app.hub.voice(user).is_some_and(there) { leave(cx, user, close::CALL_ENDED) } else { Ok(()) }
        }
        Change::Reveal { user, channel } => calls::reveal(cx, user, channel),
        Change::Ring { channel, users } => calls::ring(cx, channel, &users),
        Change::Hush { channel, users } => calls::stop_ringing(cx, channel, |called, _| users.contains(&called)),
        Change::RingOver { channel, time } => calls::stop_ringing(cx, channel, |_, own| own == time),
        Change::Status { guild, channel, status } => status::set(cx, guild, channel, status),
        Change::Forsake { user, key } => streams::give_up(cx, user, key),
        Change::Stream { session, ask } => streams::apply(cx, &session, ask),
    }
}

/// Shows someone in a channel, and tells their client how to connect to it.
fn enter(cx: &Ctx, session: &Arc<Session>, presence: Presence, call: Option<Snowflake>) -> Result<()> {
    let (app, user) = (cx.app, session.user);
    let (guild_id, Some(channel)) = (presence.state.guild_id, presence.state.channel_id) else { return Ok(()) };
    // Its session may have ended while this waited for its turn.
    if app.hub.session(&session.id).is_none() {
        return call.map_or(Ok(()), |message| calls::conclude(cx, channel, message));
    }
    calls::enter(cx, &presence.state, call)?;
    if app.hub.voice(user).as_ref() == Some(&presence) {
        // Clients wait for both answers, even when they are where they were.
        let state = VoiceState { member: member_of(cx, &presence.state)?, ..presence.state };
        session.push(&Packet::new("VOICE_STATE_UPDATE", &state)?);
    } else {
        show(cx, user, Some(presence))?;
    }
    let (token, ticket) = app.voice.admit(app, user, guild_id.unwrap_or(channel), channel, &session.id);
    let endpoint = super::endpoint(app);
    let channel_id = guild_id.is_none().then_some(channel);
    let server = Server { token: &token, guild_id, channel_id, endpoint: &endpoint };
    session.push(&Packet::new("VOICE_SERVER_UPDATE", &server)?);
    expect(app, ticket);
    Ok(())
}

/// Nobody stays shown in a channel, or in a stream, without ever connecting to it.
pub fn expect(app: &Arc<App>, ticket: TicketId) {
    let app = app.clone();
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(async move { leave_unless_back(&app, ticket).await });
    }
}

fn leave(cx: &Ctx, user: Snowflake, code: u16) -> Result<()> {
    show(cx, user, None)?;
    cx.app.voice.dismiss(cx.app, user, code);
    Ok(())
}

/// Replaces the place of someone, and tells those who see it.
fn show(cx: &Ctx, user: Snowflake, mut presence: Option<Presence>) -> Result<()> {
    let before = cx.app.hub.voice(user);
    if let Some(presence) = &mut presence {
        presence.state.self_stream = streams::is_sharing(cx.app, &presence.state);
    }
    let private = |p: &Option<Presence>| {
        let state = &p.as_ref()?.state;
        state.channel_id.filter(|_| state.guild_id.is_none())
    };
    let (from, to) = (private(&before), private(&presence));
    let channel = |p: &Option<Presence>| p.as_ref().map(|p| (p.state.guild_id, p.state.channel_id));
    let left = channel(&before).filter(|place| Some(*place) != channel(&presence));
    if before != presence {
        let guild = presence.as_ref().or(before.as_ref()).and_then(|p| p.state.guild_id);
        let member = guild.map(|g| store::member(cx, g, user)).transpose()?.flatten();
        let people = |channel: Option<Snowflake>| {
            channel.map_or_else(|| Ok(Vec::new()), |channel| store::recipients(cx, channel))
        };
        cx.app.hub.set_voice(user, presence, member, [people(from)?, people(to)?])?;
    }
    if let Some((Some(guild), Some(channel))) = left {
        status::forget_if_empty(cx, guild, channel)?;
    }
    // Even then: what they may do can have changed alone.
    streams::follow(cx, user)?;
    match from.filter(|_| from != to) {
        Some(channel) => calls::left(cx, channel),
        None => Ok(()),
    }
}

/// Someone began or stopped sharing their screen, which is part of what is shown.
pub fn show_again(cx: &Ctx, user: Snowflake) -> Result<()> {
    match cx.app.hub.voice(user) {
        Some(presence) if streams::is_sharing(cx.app, &presence.state) != presence.state.self_stream => {
            show(cx, user, Some(presence))
        }
        _ => Ok(()),
    }
}

/// A guild changed: those who may not stay in a channel leave it, and the others are judged again.
pub fn review(cx: &Ctx, guild_id: Snowflake) -> Result<()> {
    let app = cx.app;
    let guild = app.hub.guild(guild_id);
    for presence in app.hub.voices(|s| s.guild_id == Some(guild_id)) {
        let (user, channel) = (presence.state.user_id, presence.state.channel_id.unwrap_or_default());
        let Some(guild) = guild.as_ref().filter(|g| g.channels.contains_key(&channel)) else {
            leave(cx, user, close::CALL_ENDED)?;
            continue;
        };
        let perms = guild.channel_permissions(user, channel);
        let stays =
            perms.contains(Permissions::VIEW_CHANNEL) && (presence.brought || perms.contains(Permissions::CONNECT));
        if !stays {
            leave(cx, user, close::DISCONNECTED)?;
            continue;
        }
        let mut now = presence;
        settle(Some(guild), &mut now.state);
        let rules = judge(Some(guild), &now.state);
        show(cx, user, Some(now))?;
        app.voice.set_rules(user, rules);
    }
    Ok(())
}

/// The states of the people in `channels`, for `user` who sees them since a moment ago, or does
/// not any more.
pub fn reveal(cx: &Ctx, user: Snowflake, channels: &[Snowflake], shown: bool) -> Result<()> {
    let there = |s: &VoiceState| s.channel_id.is_some_and(|c| channels.contains(&c));
    for Presence { mut state, .. } in cx.app.hub.voices(there) {
        if shown {
            state.member = member_of(cx, &state)?;
        } else {
            state.channel_id = None;
        }
        cx.app.hub.publish(&crate::hub::Audience::user(user), &Packet::new("VOICE_STATE_UPDATE", &state)?);
    }
    Ok(())
}

pub fn member_of(cx: &Ctx, state: &VoiceState) -> Result<Option<Box<Member>>> {
    let member = state.guild_id.map(|guild| store::member(cx, guild, state.user_id)).transpose()?;
    Ok(member.flatten().map(Box::new))
}

/// The session of the main gateway is over, and the call it asked for with it.
pub fn session_ended(app: &Arc<App>, session: &Session) {
    let held = |app: &App, id: &str, user| app.hub.voice(user).is_some_and(|p| p.state.session_id == *id);
    if !held(app, &session.id, session.user) {
        return;
    }
    let (app, id, user) = (app.clone(), session.id.clone(), session.user);
    tokio::spawn(async move {
        let left = app.write(move |tx| {
            // They may have joined from elsewhere meanwhile.
            if held(tx.app, &id, user) {
                tx.voice(Change::Leave { user });
            }
            Ok(())
        });
        if let Err(e) = left.await {
            tracing::error!("voice: {e:?}");
        }
    });
}

/// Waits, then makes the person of a ticket leave if they are still not connected with it.
pub async fn leave_unless_back(app: &Arc<App>, ticket: TicketId) {
    tokio::time::sleep(super::TICKET_WITHIN).await;
    if app.voice.unused(&ticket).is_none() {
        return;
    }
    let left = app.write(move |tx| {
        match tx.app.voice.unused(&ticket) {
            Some((user, Some(key))) => tx.voice(Change::Forsake { user, key }),
            Some((user, None)) => tx.voice(Change::Leave { user }),
            None => {}
        }
        Ok(())
    });
    if let Err(e) = left.await {
        tracing::error!("voice: {e:?}");
    }
}

/// What a moderator decides about someone who is in a channel: silence, or another channel.
#[derive(Default)]
pub struct Moderation {
    pub mute: Option<bool>,
    pub deaf: Option<bool>,
    /// `Some(None)` disconnects.
    pub channel: Option<Option<Snowflake>>,
}

impl Moderation {
    pub fn is_empty(&self) -> bool {
        self.mute.is_none() && self.deaf.is_none() && self.channel.is_none()
    }

    /// Checks everything. No rank here: as on Discord, the permission is enough.
    pub fn check(&self, tx: &Tx, guild: &GuildState, me: Snowflake, target: Snowflake) -> Result<VoiceState> {
        // Someone in a channel that `me` does not see is not known to be anywhere.
        let seen = |s: &VoiceState| s.channel_id.is_some_and(|channel| guild.can_see(me, channel));
        let there = tx.app.hub.voice(target).map(|p| p.state).filter(|s| s.guild_id == Some(guild.id) && seen(s));
        let there = there.ok_or(Error::NOT_IN_VOICE)?;
        let perms = guild.channel_permissions(me, there.channel_id.unwrap_or_default());
        let asked = [
            (self.mute.is_some(), Permissions::MUTE_MEMBERS),
            (self.deaf.is_some(), Permissions::DEAFEN_MEMBERS),
            (self.channel.is_some(), Permissions::MOVE_MEMBERS),
        ];
        if asked.into_iter().any(|(asked, needed)| asked && !perms.contains(needed)) {
            return Err(Error::MISSING_PERMISSIONS);
        }
        if let Some(Some(to)) = self.channel {
            let (mine, theirs) = (guild.channel_permissions(me, to), guild.channel_permissions(target, to));
            if guild.channels.get(&to).is_none_or(|c| c.kind != ChannelKind::Voice)
                || !mine.contains(Permissions::VIEW_CHANNEL)
            {
                return Err(Error::UNKNOWN_CHANNEL);
            }
            // They have to see where they are.
            if !mine.contains(Permissions::CONNECT) || !theirs.contains(Permissions::VIEW_CHANNEL) {
                return Err(Error::MISSING_PERMISSIONS);
            }
            if is_full(tx, Some(guild), target, to, true) {
                return Err(Error::field("channel_id", "CHANNEL_FULL", "This channel is full."));
            }
        }
        Ok(there)
    }
}
