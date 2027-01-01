//! Voice: who is in which channel ([`states`]), the calls of conversations ([`calls`]), the WebSocket
//! of each call ([`socket`]), the changes of its encryption ([`dave`], [`mls`]), the packets
//! themselves ([`relay`]) and the WebSocket that carries them where UDP is blocked ([`tunnel`]).
//! Shared screens are calls next to those of the channels ([`streams`]), and [`video`] decides which
//! pictures the relay sends to whom.
//!
//! The server never decodes, mixes nor decrypts what people say. All of it lives in memory: a
//! restart ends the calls, and clients join again. See `docs/VOICE.md`.
//!
//! Locks are taken in this order, never backwards: writer of the database, hub, calls, relay. That of
//! the streams is only held for a moment, and nothing else is taken meanwhile.

pub mod calls;
mod dave;
mod mls;
mod relay;
pub mod session;
pub mod socket;
pub mod states;
pub mod status;
pub mod streams;
pub mod tunnel;
mod video;

use relay::MAX_DATAGRAM;
pub use relay::{Bound, Relay, Rules, SOCKET_BUFFER, bind};

use crate::{
    app::App,
    error::Result,
    id::{random, sha256},
    limit,
};
use dave::{Dave, Timer};
use mls::KeyPackage;
use parking_lot::Mutex;
use session::Session;
use std::{
    collections::{BTreeMap, HashMap},
    net::IpAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use streams::Streams;
use turbocord_model::{
    Snowflake,
    gateway::{StreamKey, VideoLimits},
    voice::*,
};
use turbocord_rtp::{H264, H264_REPAIR, MAX_LAYERS, Mode, OPUS, Role, SessionKey, Ssrcs};
use video::{Offer, Types};

/// How long a token may wait before it is used, and how long someone stays shown in a channel
/// without being connected to it.
const TICKET_WITHIN: Duration = Duration::from_secs(60);
/// How long an address found by name is trusted.
const ADDRESS_FOR: Duration = Duration::from_secs(300);

/// What a voice token opens: one connection, for one person in one channel. After that it only
/// serves to resume it.
struct Ticket {
    user: Snowflake,
    /// As said when identifying: the guild, or the channel of a private call.
    server: Snowflake,
    channel: Snowflake,
    /// Of the main gateway.
    gateway: String,
    /// In a stream, next to the call of the channel.
    stream: Option<StreamKey>,
    state: State,
}

enum State {
    Fresh(Instant),
    Open(Arc<Session>),
    Spent,
}

type TicketId = [u8; 32];

struct Person {
    session: Arc<Session>,
    /// The last ones they sent, for those who arrive.
    speaking: Option<Speaking>,
    video: Option<Video>,
}

/// The people connected to a channel.
struct Room {
    people: BTreeMap<Snowflake, Person>,
    dave: Dave,
}

#[derive(Default)]
struct Calls {
    /// By a hash of their token.
    tickets: HashMap<TicketId, Ticket>,
    rooms: HashMap<Snowflake, Room>,
}

/// Empty when voice is off.
#[derive(Default)]
pub struct Voice {
    relay: Option<Arc<Relay>>,
    /// Calls of private conversations.
    private: calls::Calls,
    calls: Mutex<Calls>,
    streams: Mutex<Streams>,
    /// Where clients send their packets, as last found.
    found: Mutex<Option<(Instant, Vec<IpAddr>)>>,
}

impl Voice {
    pub fn new(relay: Option<Arc<Relay>>) -> Self {
        Self {
            relay,
            private: Default::default(),
            calls: Mutex::default(),
            streams: Mutex::default(),
            found: Mutex::default(),
        }
    }

    pub fn is_on(&self) -> bool {
        self.relay.is_some()
    }

    /// Ends every call. Clients try to resume, and find out that they have to join again.
    pub fn stop(&self) {
        let calls = std::mem::take(&mut *self.calls.lock());
        for ticket in calls.tickets.into_values() {
            if let State::Open(session) = ticket.state {
                session.end(close::SERVER_CRASHED);
            }
        }
        if let Some(relay) = &self.relay {
            relay.stop();
        }
    }

    // ---- Tickets ----------------------------------------------------------

    /// Lets someone connect to a channel, and ends what they were connected to. The
    /// caller checked that they may, and holds the writer of the database.
    fn admit(
        &self,
        app: &Arc<App>,
        user: Snowflake,
        server: Snowflake,
        channel: Snowflake,
        gateway: &str,
    ) -> (String, TicketId) {
        self.dismiss(app, user, close::DISCONNECTED);
        self.issue(user, server, channel, gateway, None)
    }

    fn issue(
        &self,
        user: Snowflake,
        server: Snowflake,
        channel: Snowflake,
        gateway: &str,
        stream: Option<StreamKey>,
    ) -> (String, TicketId) {
        let token = crate::id::hex(&random::<32>());
        let id = ticket_id(&token);
        let state = State::Fresh(Instant::now() + TICKET_WITHIN);
        let ticket = Ticket { user, server, channel, gateway: gateway.to_owned(), stream, state };
        self.calls.lock().tickets.insert(id, ticket);
        (token, id)
    }

    /// The same for a stream, next to the call they are in.
    fn admit_to_stream(
        &self,
        app: &Arc<App>,
        session: &crate::gateway::session::Session,
        key: StreamKey,
        server: Snowflake,
        group: Snowflake,
    ) -> (String, TicketId) {
        self.dismiss_from_stream(app, Some(session.user), key, close::DISCONNECTED);
        self.issue(session.user, server, group, &session.id, Some(key))
    }

    /// Ends the connections to a stream, or that of one person.
    fn dismiss_from_stream(&self, app: &Arc<App>, user: Option<Snowflake>, key: StreamKey, code: u16) {
        self.dismiss_all(app, code, |t| t.stream == Some(key) && user.is_none_or(|user| t.user == user));
    }

    /// Ends the connection of someone, and forgets their token.
    fn dismiss(&self, app: &Arc<App>, user: Snowflake, code: u16) {
        self.dismiss_all(app, code, |t| t.user == user && t.stream.is_none());
    }

    fn dismiss_all(&self, app: &Arc<App>, code: u16, matches: impl Fn(&Ticket) -> bool) {
        let mut calls = self.calls.lock();
        let gone: Vec<_> = calls.tickets.extract_if(|_, t| matches(t)).collect();
        for (_, ticket) in gone {
            if let State::Open(session) = ticket.state {
                session.end(code);
                self.forget(app, &mut calls, &session);
            }
        }
    }

    /// Whether they are connected, or were a moment ago.
    fn is_connected(&self, user: Snowflake) -> bool {
        let calls = self.calls.lock();
        calls.tickets.values().any(|t| t.user == user && t.stream.is_none() && matches!(t.state, State::Open(_)))
    }

    /// The person of a ticket that nobody uses any more, and its stream.
    fn unused(&self, id: &TicketId) -> Option<(Snowflake, Option<StreamKey>)> {
        let calls = self.calls.lock();
        let ticket = calls.tickets.get(id)?;
        let unused = match ticket.state {
            State::Fresh(until) => until <= Instant::now(),
            State::Open(_) => false,
            State::Spent => true,
        };
        unused.then_some((ticket.user, ticket.stream))
    }

    fn set_rules(&self, user: Snowflake, rules: Rules) {
        self.set_rules_of(user, None, rules);
    }

    fn set_stream_rules(&self, user: Snowflake, key: StreamKey, rules: Rules) {
        self.set_rules_of(user, Some(key), rules);
    }

    fn set_rules_of(&self, user: Snowflake, stream: Option<StreamKey>, rules: Rules) {
        let mut calls = self.calls.lock();
        let Calls { tickets, rooms } = &mut *calls;
        for ticket in tickets.values().filter(|t| t.user == user && t.stream == stream) {
            let (State::Open(session), Some(relay)) = (&ticket.state, &self.relay) else { continue };
            relay.set_rules(session.ssrcs, rules);
            // The others would go on showing the last picture.
            if !rules.shows
                && let Some(room) = rooms.get_mut(&session.room)
                && let Some(person) = room.people.get_mut(&user)
                && let Some(video) = person.video.take_if(|video| !video.streams.is_empty())
            {
                let over = Video { video_ssrc: 0, streams: Vec::new(), ..video };
                person.video = Some(over.clone());
                room.tell(Some(user), &ServerMessage::Video(over));
            }
        }
    }

    /// What someone may do where a token leads. `None` when that is nowhere any more.
    fn rules(app: &App, user: Snowflake, stream: Option<StreamKey>) -> Option<Rules> {
        match stream {
            Some(key) => streams::rules(app, user, key),
            None => states::rules(app, user),
        }
    }

    // ---- Connections ------------------------------------------------------

    /// Opens the connection a token is for. The error is the code to close with.
    fn identify(&self, app: &App, hello: &Identify, address: IpAddr) -> Result<Arc<Session>, u16> {
        let relay = self.relay.as_ref().ok_or(close::SERVER_NOT_FOUND)?;
        if hello.max_dave_protocol_version < DAVE_VERSION {
            return Err(close::ENCRYPTION_REQUIRED);
        }
        // The hub first: see the order of the locks. What it says is for who has the token.
        let id = ticket_id(hello.token.expose());
        let stream = self.calls.lock().tickets.get(&id).and_then(|ticket| ticket.stream);
        let rules = Self::rules(app, hello.user_id, stream);
        let mut calls = self.calls.lock();
        let ticket = calls.tickets.get_mut(&id).ok_or(close::AUTHENTICATION_FAILED)?;
        if (ticket.user, ticket.server) != (hello.user_id, hello.server_id) {
            return Err(close::AUTHENTICATION_FAILED);
        }
        let fresh = matches!(ticket.state, State::Fresh(until) if until > Instant::now());
        if !fresh || ticket.gateway != hello.session_id.expose() {
            return Err(close::SESSION_INVALID);
        }
        let rules = rules.ok_or(close::SESSION_INVALID)?;
        // Two people get the same number once in 500 million: try again then.
        let session = (0..4).find_map(|_| {
            let ssrcs = Ssrcs::new(u32::from_ne_bytes(random()));
            let session = Arc::new(Session::new(ticket.user, ticket.channel, ssrcs, address));
            relay.add(&session, rules, hello.video).then_some(session)
        });
        let session = session.ok_or(close::SESSION_INVALID)?;
        ticket.state = State::Open(session.clone());
        drop(calls);
        // What was decided about them meanwhile did not find this connection. Read again after each
        // time, in case something was decided in between and would be overwritten.
        let mut known = rules;
        while let Some(rules) = Self::rules(app, hello.user_id, stream).filter(|rules| *rules != known) {
            relay.set_rules(session.ssrcs, rules);
            known = rules;
        }
        Ok(session)
    }

    /// Finds an interrupted connection, and gives it to a new WebSocket.
    fn resume(&self, back: &Resume, address: IpAddr) -> Result<(Arc<Session>, u64), u16> {
        let calls = self.calls.lock();
        let ticket = calls.tickets.get(&ticket_id(back.token.expose())).ok_or(close::SESSION_INVALID)?;
        let State::Open(session) = &ticket.state else { return Err(close::SESSION_INVALID) };
        if (ticket.server, &*ticket.gateway) != (back.server_id, back.session_id.expose()) {
            return Err(close::SESSION_INVALID);
        }
        let epoch = session.attach(back.seq_ack.unwrap_or(-1), address).ok_or(close::SESSION_INVALID)?;
        if let Some(relay) = &self.relay {
            relay.moved(session);
        }
        Ok((session.clone(), epoch))
    }

    /// Opens the way that a token of [`Session::tunnel`] is for.
    fn tunnel(&self, token: &str) -> Option<(Arc<Relay>, Arc<tunnel::Tunnel>)> {
        let (relay, wanted) = (self.relay.as_ref()?, ticket_id(token));
        // Held to the end: a call that ends meanwhile would leave a tunnel behind.
        let calls = self.calls.lock();
        let session = calls.tickets.values().find_map(|ticket| match &ticket.state {
            State::Open(session) => (ticket_id(session.tunnel.expose()) == wanted).then_some(session),
            _ => None,
        })?;
        Some((relay.clone(), relay.open_tunnel(session.ssrcs)?))
    }

    /// Ends a connection that will not come back. Returns its ticket, to see later whether its
    /// person joined again.
    fn close(&self, app: &Arc<App>, session: &Arc<Session>) -> Option<TicketId> {
        let mut calls = self.calls.lock();
        let held = |t: &Ticket| matches!(&t.state, State::Open(open) if Arc::ptr_eq(open, session));
        let (id, ticket) = calls.tickets.iter_mut().find(|(_, t)| held(t))?;
        ticket.state = State::Spent;
        let id = *id;
        self.forget(app, &mut calls, session);
        Some(id)
    }

    /// Takes someone out of the relay and of their channel.
    fn forget(&self, app: &Arc<App>, calls: &mut Calls, session: &Session) {
        if let Some(relay) = &self.relay {
            relay.remove(session.ssrcs);
        }
        let Some(room) = calls.rooms.get_mut(&session.room) else { return };
        if room.people.remove(&session.user).is_none() {
            return;
        }
        if room.people.is_empty() {
            calls.rooms.remove(&session.room);
            return;
        }
        let gone = ServerMessage::ClientDisconnect(ClientDisconnect { user_id: session.user });
        room.tell(None, &gone);
        room.dave.leave(session.user.0);
        Self::schedule(app, session.room, room.deliver(app));
    }

    /// The way packets are sealed was chosen: from now on they are in the call. Returns what
    /// answers them, before anything else.
    fn select(&self, app: &Arc<App>, session: &Arc<Session>, chosen: &SelectProtocol) -> Result<ServerMessage, u16> {
        let relay = self.relay.as_ref().ok_or(close::SERVER_NOT_FOUND)?;
        if chosen.protocol != "udp" {
            return Err(close::UNKNOWN_PROTOCOL);
        }
        let data = &chosen.data;
        let mode = Mode::from_name(&data.mode).ok_or(close::UNKNOWN_MODE)?;
        let mut calls = self.calls.lock();
        // It may have been closed from elsewhere a moment ago.
        let known = calls.tickets.values().any(|t| matches!(&t.state, State::Open(s) if Arc::ptr_eq(s, session)));
        if !known {
            return Err(close::SESSION_INVALID);
        }
        // What they say of their packets. H.264 is the only video here.
        let h264 = chosen.codecs.iter().find(|codec| codec.name.eq_ignore_ascii_case(Codec::H264));
        let is_free = |kind: &u8| !matches!(kind & 0x7F, OPUS | 64..=95);
        let types = h264.map(|codec| Types {
            video: Some(codec.payload_type).filter(is_free).unwrap_or(H264) & 0x7F,
            repair: codec.rtx_payload_type.filter(is_free).unwrap_or(H264_REPAIR) & 0x7F,
        });
        if let Some(types) = types.filter(|types| types.video != types.repair) {
            relay.set_types(session.ssrcs, types);
        }
        let secret = random();
        let declared = data.address.parse().ok().map(|ip: IpAddr| (ip, data.port));
        let proof = data.proof.as_deref().and_then(|p| p.parse().ok());
        if !relay.open(session.ssrcs, SessionKey::new(mode, &secret), declared, proof) {
            // Said without an address: who is where is nobody's business.
            tracing::warn!(
                "voice: someone's packets do not come from where their WebSocket does, they will hear nothing. Behind \
                 a reverse proxy, check `trusted_proxies`"
            );
        }
        let room = match calls.rooms.entry(session.room) {
            std::collections::hash_map::Entry::Occupied(room) => room.into_mut(),
            std::collections::hash_map::Entry::Vacant(place) => {
                let dave = Dave::new(session.room.0).ok_or(close::SERVER_CRASHED)?;
                place.insert(Room { people: BTreeMap::new(), dave })
            }
        };
        let others: Vec<_> = room.people.keys().copied().collect();
        let newcomer = ServerMessage::ClientsConnect(ClientsConnect { user_ids: vec![session.user] });
        room.tell(None, &newcomer);
        if !others.is_empty() {
            send(session, ServerMessage::ClientsConnect(ClientsConnect { user_ids: others }));
        }
        room.dave.join(session.user.0);
        let states = room.people.values().flat_map(|p| {
            let speaking = p.speaking.clone().map(ServerMessage::Speaking);
            speaking.into_iter().chain(p.video.clone().map(ServerMessage::Video))
        });
        let states: Vec<_> = states.collect();
        room.people.insert(session.user, Person { session: session.clone(), speaking: None, video: None });
        Self::schedule(app, session.room, room.deliver(app));
        states.into_iter().for_each(|state| send(session, state));
        Ok(ServerMessage::SessionDescription(SessionDescription {
            mode: data.mode.clone(),
            secret_key: Some(SecretKey(secret)),
            dave_protocol_version: DAVE_VERSION,
            audio_codec: Some("opus".into()),
            video_codec: h264.map(|_| Codec::H264.into()),
            ..Default::default()
        }))
    }

    // ---- In a call --------------------------------------------------------

    /// Does something in the channel of someone who is in it, and waits for what follows.
    fn in_room(app: &Arc<App>, session: &Session, act: impl FnOnce(&mut Room)) {
        let mut calls = app.voice.calls.lock();
        let Some(room) = calls.rooms.get_mut(&session.room) else { return };
        // A connection that was replaced has nothing to say.
        if room.people.get(&session.user).is_some_and(|p| std::ptr::eq(&*p.session, session)) {
            act(room);
            Self::schedule(app, session.room, room.deliver(app));
        }
    }

    fn schedule(app: &Arc<App>, channel: Snowflake, timer: Option<Timer>) {
        let (Some(timer), Ok(runtime)) = (timer, tokio::runtime::Handle::try_current()) else { return };
        let app = app.clone();
        runtime.spawn(async move {
            tokio::time::sleep(timer.after).await;
            let mut calls = app.voice.calls.lock();
            if let Some(room) = calls.rooms.get_mut(&channel) {
                room.dave.expire(timer);
                Self::schedule(&app, channel, room.deliver(&app));
            }
        });
    }

    /// What someone says of themselves, once they are in the call.
    fn hear(app: &Arc<App>, session: &Session, message: ClientMessage) {
        let Some(relay) = &app.voice.relay else { return };
        let (ssrcs, user) = (session.ssrcs, session.user);
        match message {
            ClientMessage::Speaking(Speaking { mut speaking, .. }) => {
                if !relay.rules(ssrcs).priority {
                    speaking.remove(SpeakingFlags::PRIORITY);
                }
                let state = Speaking { speaking, ssrc: ssrcs.sound(), user_id: Some(user), delay: None };
                Self::in_room(app, session, |room| {
                    room.show(app, user, |p| &mut p.speaking, state, ServerMessage::Speaking);
                });
            }
            ClientMessage::Video(video) => {
                let allowed = relay.rules(ssrcs).shows.then(|| app.config.voice.video_limits());
                let state = own_video(video, user, ssrcs, allowed);
                relay.show(ssrcs, offers(&state, ssrcs));
                Self::in_room(app, session, |room| room.show(app, user, |p| &mut p.video, state, ServerMessage::Video));
            }
            ClientMessage::Wants(wants) => relay.set_wants(ssrcs, wants),
            ClientMessage::TransitionReady(t) => {
                Self::in_room(app, session, |room| room.dave.ready(user.0, t.transition_id));
            }
            ClientMessage::InvalidCommit(t) => {
                // Each one may cost everybody a new group. Too many of them only count as an answer.
                let heard = app.limits.check(limit::VOICE_REFUSAL, user).is_ok();
                Self::in_room(app, session, |room| {
                    if heard {
                        room.dave.invalid(user.0, t.transition_id);
                    } else {
                        room.dave.ready(user.0, t.transition_id);
                    }
                });
            }
            _ => {}
        }
    }

    fn hear_dave(app: &Arc<App>, session: &Session, command: DaveCommand) -> Result<(), u16> {
        let user = session.user;
        match command {
            DaveCommand::KeyPackage(bytes) => {
                match KeyPackage::read(user.0, &bytes) {
                    // One that was not asked for costs as much as a refusal.
                    Ok(package) => Self::in_room(app, session, |room| {
                        if room.dave.expects(user.0) || app.limits.check(limit::VOICE_REFUSAL, user).is_ok() {
                            room.dave.key_package(user.0, package);
                        }
                    }),
                    Err(reason) => tracing::debug!("key package not taken: {reason}"),
                }
            }
            DaveCommand::CommitWelcome(payload) => {
                Self::in_room(app, session, |room| room.dave.commit(user.0, &payload));
            }
            DaveCommand::Unknown(_) => {}
        }
        Ok(())
    }

    /// Where clients send their packets, of the same family as `client` when there is a choice:
    /// both of their connections then come from the same address.
    async fn address(&self, app: &App, client: IpAddr) -> Option<IpAddr> {
        let relay = self.relay.as_ref()?;
        let choose = |all: &[IpAddr]| {
            let usable = || all.iter().filter(|ip| ip.is_ipv4() || relay.is_ipv6());
            usable().find(|ip| ip.is_ipv4() == client.is_ipv4()).or_else(|| usable().next()).copied()
        };
        let host = app.config.voice_host(&app.urls);
        if let Ok(ip) = host.parse() {
            return Some(ip);
        }
        let known = self.found.lock().clone();
        if let Some((at, all)) = &known
            && at.elapsed() < ADDRESS_FOR
        {
            return choose(all);
        }
        let look = tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((host, 0)));
        let Ok(Ok(found)) = look.await else {
            // Better the last one known than none.
            return known.and_then(|(_, all)| choose(&all));
        };
        let all: Vec<_> = found.map(|a| a.ip().to_canonical()).collect();
        let chosen = choose(&all);
        *self.found.lock() = Some((Instant::now(), all));
        chosen
    }
}

impl Drop for Voice {
    /// The thread of the packets holds itself: it has to be told.
    fn drop(&mut self) {
        if let Some(relay) = &self.relay {
            relay.stop();
        }
    }
}

impl Room {
    fn tell(&self, except: Option<Snowflake>, message: &ServerMessage) {
        for (_, person) in self.people.iter().filter(|(user, _)| Some(**user) != except) {
            send(&person.session, message.clone());
        }
    }

    /// Remembers the state of someone, and tells the others if it is another one. Nothing of what
    /// comes too often: the packets themselves tell who talks.
    fn show<T: Clone + PartialEq>(
        &mut self,
        app: &App,
        user: Snowflake,
        place: impl FnOnce(&mut Person) -> &mut Option<T>,
        state: T,
        message: impl FnOnce(T) -> ServerMessage,
    ) {
        let Some(place) = self.people.get_mut(&user).map(place) else { return };
        if place.as_ref() != Some(&state) && app.limits.check(limit::VOICE_SHOWN, user).is_ok() {
            *place = Some(state.clone());
            self.tell(Some(user), &message(state));
        }
    }

    /// Sends what the encryption asks for. The timer it returns is to be waited for.
    fn deliver(&mut self, app: &App) -> Option<Timer> {
        let (messages, timer) = self.dave.take();
        for (user, message) in messages {
            if let Some(person) = self.people.get(&Snowflake(user))
                && let Err(e) = person.session.push(&message)
            {
                tracing::error!("voice: {e:?}");
            }
        }
        for user in self.dave.take_equipped() {
            if let (Some(person), Some(relay)) = (self.people.get(&Snowflake(user)), &app.voice.relay) {
                relay.set_equipped(person.session.ssrcs);
            }
        }
        timer
    }
}

/// What others are told of a video: only the numbers of its author, and nothing at all without
/// the permission, or beyond what the owner of the server allows.
fn own_video(video: Video, user: Snowflake, ssrcs: Ssrcs, limits: Option<VideoLimits>) -> Video {
    let own = |s: &Stream| s.ssrc.is_some_and(|n| matches!(ssrcs.role(n), Some(Role::Video(_))));
    let fits = |s: &Stream| {
        let Some(limits) = limits else { return false };
        let size = s.max_resolution.as_ref().map_or((0, 0), |r| (r.width, r.height));
        // A tall window has the same right as a wide one.
        size.0.max(size.1) <= limits.width.max(limits.height)
            && u64::from(size.0) * u64::from(size.1) <= u64::from(limits.width) * u64::from(limits.height)
    };
    let streams = video.streams.into_iter().filter(|s| own(s) && fits(s)).take(MAX_LAYERS.into());
    let most = limits.unwrap_or_default().bitrate;
    let streams: Vec<_> = streams
        .map(|s| Stream {
            kind: Some("video".into()),
            rid: s.rid.chars().take(16).collect(),
            rtx_ssrc: s.ssrc.map(|n| n + 1),
            max_bitrate: s.max_bitrate.map(|rate| rate.min(most)),
            max_resolution: s.max_resolution.filter(|r| r.kind.len() <= 16),
            ..s
        })
        .collect();
    let shown = |n: &u32| streams.iter().any(|s| s.ssrc == Some(*n) && s.active != Some(false));
    let video_ssrc = Some(video.video_ssrc).filter(shown).unwrap_or_default();
    Video { user_id: Some(user), audio_ssrc: ssrcs.sound(), video_ssrc, rtx_ssrc: None, streams }
}

/// The qualities that a video has right now, for the relay.
fn offers(video: &Video, ssrcs: Ssrcs) -> [Option<Offer>; MAX_LAYERS as usize] {
    std::array::from_fn(|layer| {
        let active = |s: &&Stream| s.ssrc == Some(ssrcs.video(layer as u8)) && s.active != Some(false);
        let stream = video.streams.iter().find(active).filter(|_| video.video_ssrc != 0)?;
        let pixels = stream.max_resolution.as_ref().map_or(0, |r| r.width.saturating_mul(r.height));
        Some(Offer { pixels, bitrate: stream.max_bitrate.unwrap_or_default() })
    })
}

/// Where the WebSockets of the calls are, without a scheme.
fn endpoint(app: &App) -> String {
    let ws = &app.urls.ws;
    format!("{}/voice", ws.split_once("://").map_or(ws.as_str(), |(_, host)| host))
}

fn send(session: &Session, message: ServerMessage) {
    if let Err(e) = session.say(message) {
        tracing::error!("voice: {e:?}");
    }
}

fn ticket_id(token: &str) -> TicketId {
    sha256(token.as_bytes())
}
