//! Shared screens, each one a call of its own next to that of the channel: its own connections, its
//! own encryption, and only its author sending something in it. Those who watch have to be in the
//! channel, and leave the stream with it.
//!
//! Guilds and private calls are the same here: what differs is in [`may_share`]. As for places in
//! channels, every change is made while holding the writer of the database.

use super::{Rules, states::Change};
use crate::{
    app::{App, Ctx},
    error::{Error, Result},
    gateway::session::{Packet, Session},
    limit,
};
use axum::body::Bytes;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use turbocord_model::{
    gateway::{CreateStream, SetStreamPaused, Stream as Shown, StreamDelete, StreamEnd, StreamKey, StreamServerUpdate},
    voice::close,
    *,
};

/// Bits per second of the sound of a screen: music in stereo.
const BITRATE: u32 = 128_000;

pub struct Stream {
    /// The encryption group, and the place of the packets. Clients are told the next number, and
    /// know that this one comes just before.
    pub group: Snowflake,
    /// The connection of its author to the main gateway.
    session: String,
    /// Who watches, by the same.
    viewers: BTreeMap<Snowflake, String>,
    paused: bool,
    /// What it looked like not long ago, and the address nobody can guess. Never written to the disk.
    preview: Option<(String, Bytes)>,
}

pub type Streams = BTreeMap<StreamKey, Stream>;

/// What a client asks (operations 18, 19, 20 and 22).
pub enum Ask {
    Create(CreateStream),
    Stop(StreamKey),
    Watch(StreamKey),
    Pause(SetStreamPaused),
}

impl Stream {
    pub fn server(&self) -> Snowflake {
        Snowflake(self.group.0 + 1)
    }

    fn show(&self, key: StreamKey) -> Shown {
        Shown {
            stream_key: key,
            viewer_ids: self.viewers.keys().copied().collect(),
            paused: self.paused,
            ..Shown::default()
        }
    }

    fn sessions(&self) -> impl Iterator<Item = &String> {
        self.viewers.values().chain([&self.session])
    }
}

/// Whether someone in a call may share their screen there. In a private call, everybody.
fn may_share(app: &App, state: &VoiceState) -> bool {
    let Some(guild) = state.guild_id else { return state.channel_id.is_some() };
    let allowed = |guild: Arc<crate::guild::GuildState>| {
        let channel = state.channel_id.unwrap_or_default();
        guild.channel_permissions(state.user_id, channel).contains(Permissions::STREAM)
    };
    app.hub.guild(guild).is_some_and(allowed)
}

fn is_there(state: &VoiceState, key: StreamKey) -> bool {
    (state.guild_id, state.channel_id) == (key.guild, Some(key.channel))
}

/// Whether someone shares their screen where `state` says that they are.
pub fn is_sharing(app: &App, state: &VoiceState) -> bool {
    let key = StreamKey { guild: state.guild_id, channel: state.channel_id.unwrap_or_default(), user: state.user_id };
    app.voice.streams.lock().contains_key(&key)
}

/// `None` for someone who has nothing to do in this stream any more.
pub fn rules(app: &App, user: Snowflake, key: StreamKey) -> Option<Rules> {
    let state = app.hub.voice(user)?.state;
    let known = app.voice.streams.lock().get(&key).is_some_and(|s| user == key.user || s.viewers.contains_key(&user));
    if !known || !is_there(&state, key) {
        return None;
    }
    let ours = user == key.user;
    Some(Rules {
        // Someone silenced by a moderator is not heard this way either.
        talks: ours && !(state.mute || state.suppress),
        shows: ours && may_share(app, &state),
        hears: !ours && !state.deaf,
        priority: false,
        bitrate: BITRATE,
    })
}

pub async fn ask(app: &Arc<App>, session: &Arc<Session>, ask: Ask) -> Result<()> {
    if !app.voice.is_on() {
        return Ok(());
    }
    app.limits.check(limit::STREAM, session.user)?;
    let session = session.clone();
    app.write(move |tx| {
        tx.voice(Change::Stream { session, ask });
        Ok(())
    })
    .await
}

fn refuse(session: &Session, key: StreamKey, reason: StreamEnd) -> Result<()> {
    session.push(&Packet::new("STREAM_DELETE", &StreamDelete { stream_key: key, reason, unavailable: false })?);
    Ok(())
}

pub fn apply(cx: &Ctx, session: &Arc<Session>, ask: Ask) -> Result<()> {
    let (app, user) = (cx.app, session.user);
    // Only the device that is in the call.
    let state = app.hub.voice(user).map(|p| p.state).filter(|s| s.session_id == session.id);
    match ask {
        Ask::Create(wanted) => {
            let key = StreamKey { guild: wanted.guild_id, channel: wanted.channel_id, user };
            let Some(state) = state.filter(|s| is_there(s, key)) else {
                return refuse(session, key, StreamEnd::InvalidChannel);
            };
            if !may_share(app, &state) {
                return refuse(session, key, StreamEnd::Unauthorized);
            }
            {
                let limits = &app.config.voice;
                let mut streams = app.voice.streams.lock();
                let here = streams.keys().filter(|k| k.channel == key.channel).count() as u32;
                let full = streams.len() as u32 >= limits.streams || here >= limits.streams_per_channel;
                if !streams.contains_key(&key) && full {
                    drop(streams);
                    return refuse(session, key, StreamEnd::StreamFull);
                }
                // Asked twice, it is the way to connect that was lost.
                let new = || Stream {
                    group: app.ids.next(),
                    session: String::new(),
                    viewers: BTreeMap::new(),
                    paused: false,
                    preview: None,
                };
                let stream = streams.entry(key).or_insert_with(new);
                (stream.session, stream.paused) = (session.id.clone(), false);
            }
            super::states::show_again(cx, user)?;
            invite(app, session, key)
        }
        Ask::Watch(key) => {
            if state.is_none_or(|s| !is_there(&s, key)) || user == key.user {
                return refuse(session, key, StreamEnd::Unauthorized);
            }
            let known = app.voice.streams.lock().get(&key).map(|stream| stream.viewers.contains_key(&user));
            match known {
                None => return refuse(session, key, StreamEnd::StreamEnded),
                Some(false) if !app.voice.relay.as_ref().is_some_and(|relay| relay.has_room()) => {
                    tracing::warn!(
                        "voice: a stream was refused to someone, the others would see it worse (`voice.total_mbps`)"
                    );
                    return refuse(session, key, StreamEnd::StreamFull);
                }
                Some(_) => {}
            }
            if let Some(stream) = app.voice.streams.lock().get_mut(&key) {
                stream.viewers.insert(user, session.id.clone());
            }
            invite(app, session, key)?;
            tell(app, key, Some(&session.id))
        }
        Ask::Stop(key) if key.user == user => match state {
            Some(_) => end(cx, key, StreamEnd::StreamEnded),
            None => Ok(()),
        },
        Ask::Stop(key) => {
            let watched = app.voice.streams.lock().get(&key).is_some_and(|s| s.viewers.get(&user) == Some(&session.id));
            if watched { leave(cx, user, key, StreamEnd::UserRequested) } else { Ok(()) }
        }
        Ask::Pause(SetStreamPaused { stream_key: key, paused }) => {
            let mut streams = app.voice.streams.lock();
            let stream =
                streams.get_mut(&key).filter(|s| key.user == user && s.session == session.id && s.paused != paused);
            let Some(stream) = stream else { return Ok(()) };
            stream.paused = paused;
            drop(streams);
            tell(app, key, None)
        }
    }
}

/// Keeps what a stream looks like, as its author sends it.
pub fn set_preview(app: &App, user: Snowflake, key: StreamKey, picture: Vec<u8>) -> Result<()> {
    let mut streams = app.voice.streams.lock();
    let stream = streams.get_mut(&key).filter(|_| key.user == user).ok_or(Error::NOT_FOUND)?;
    stream.preview = Some((crate::id::hex(&crate::id::random::<16>()), picture.into()));
    Ok(())
}

/// The name of that picture, for whoever may join the channel.
pub fn preview_name(cx: &Ctx, user: Snowflake, key: StreamKey) -> Result<String> {
    let needed =
        if key.guild.is_some() { Permissions::VIEW_CHANNEL | Permissions::CONNECT } else { Permissions::empty() };
    cx.access_with(user, key.channel, needed)?;
    let streams = cx.app.voice.streams.lock();
    streams.get(&key).and_then(|s| s.preview.as_ref()).map(|(name, _)| name.clone()).ok_or(Error::NOT_FOUND)
}

pub fn preview(app: &App, name: &str) -> Option<Bytes> {
    let streams = app.voice.streams.lock();
    streams.values().filter_map(|s| s.preview.as_ref()).find(|(known, _)| known == name).map(|(_, data)| data.clone())
}

/// Tells someone how to connect to a stream, theirs or not.
fn invite(app: &Arc<App>, session: &Arc<Session>, key: StreamKey) -> Result<()> {
    let Some((server, group, shown)) =
        app.voice.streams.lock().get(&key).map(|stream| (stream.server(), stream.group, stream.show(key)))
    else {
        return Ok(());
    };
    let shown = Shown { rtc_server_id: Some(server), rtc_channel_id: Some(group), ..shown };
    session.push(&Packet::new("STREAM_CREATE", &shown)?);
    let (token, ticket) = app.voice.admit_to_stream(app, session, key, server, group);
    let access =
        StreamServerUpdate { token: Secret::new(token), stream_key: key, endpoint: Some(super::endpoint(app)) };
    session.push(&Packet::new("STREAM_SERVER_UPDATE", &access)?);
    super::states::expect(app, ticket);
    Ok(())
}

/// Tells those of a stream who watches it, and whether it is paused.
fn tell(app: &App, key: StreamKey, except: Option<&str>) -> Result<()> {
    let known = app.voice.streams.lock().get(&key).map(|s| (s.show(key), s.sessions().cloned().collect::<Vec<_>>()));
    let Some((shown, sessions)) = known else { return Ok(()) };
    let packet = Packet::new("STREAM_UPDATE", &shown)?;
    for session in sessions.iter().filter(|id| Some(id.as_str()) != except).filter_map(|id| app.hub.session(id)) {
        session.push(&packet);
    }
    Ok(())
}

/// It is over for everybody.
fn end(cx: &Ctx, key: StreamKey, reason: StreamEnd) -> Result<()> {
    let app = cx.app;
    let Some(stream) = app.voice.streams.lock().remove(&key) else { return Ok(()) };
    let packet = Packet::new("STREAM_DELETE", &StreamDelete { stream_key: key, reason, unavailable: false })?;
    for session in stream.sessions().filter_map(|id| app.hub.session(id)) {
        session.push(&packet);
    }
    app.voice.dismiss_from_stream(app, None, key, close::CALL_ENDED);
    super::states::show_again(cx, key.user)
}

/// Someone stops watching.
fn leave(cx: &Ctx, user: Snowflake, key: StreamKey, reason: StreamEnd) -> Result<()> {
    let app = cx.app;
    let left = app.voice.streams.lock().get_mut(&key).and_then(|stream| stream.viewers.remove(&user));
    let Some(session) = left else { return Ok(()) };
    if let Some(session) = app.hub.session(&session) {
        refuse(&session, key, reason)?;
    }
    app.voice.dismiss_from_stream(app, Some(user), key, close::DISCONNECTED);
    tell(app, key, None)
}

/// Someone never came to a stream, or did not come back.
pub fn give_up(cx: &Ctx, user: Snowflake, key: StreamKey) -> Result<()> {
    if user == key.user { end(cx, key, StreamEnd::StreamEnded) } else { leave(cx, user, key, StreamEnd::StreamEnded) }
}

/// Something changed about the place of someone, or what they may do there: their streams end where
/// they have nothing to do any more.
pub fn follow(cx: &Ctx, user: Snowflake) -> Result<()> {
    let app = cx.app;
    let state = app.hub.voice(user).map(|p| p.state);
    let concerned: BTreeSet<(StreamKey, String)> = {
        let streams = app.voice.streams.lock();
        let session = |(key, s): (&StreamKey, &Stream)| {
            let id = if key.user == user { Some(&s.session) } else { s.viewers.get(&user) };
            id.map(|id| (*key, id.clone()))
        };
        streams.iter().filter_map(session).collect()
    };
    for (key, session) in concerned {
        let there = state.as_ref().is_some_and(|s| is_there(s, key) && s.session_id == session);
        if !there {
            give_up(cx, user, key)?;
        } else if key.user == user && state.as_ref().is_some_and(|s| !may_share(app, s)) {
            end(cx, key, StreamEnd::Unauthorized)?;
        } else if let Some(rules) = rules(app, user, key) {
            app.voice.set_stream_rules(user, key, rules);
        }
    }
    Ok(())
}
