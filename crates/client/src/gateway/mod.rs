//! The live connection: one task per instance, reconnecting by itself.

mod driver;
mod inflate;

use crate::{CustomStatus, Endpoints, Inspector, Token};
use driver::Driver;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Notify, mpsc};
use turbocord_model::{
    self as model, Event, Snowflake,
    gateway::{CreateStream, OnStream, Opcode, SetStreamPaused, StreamKey, StreamKind, UpdateVoiceState},
};

/// Events waiting for the application. When it is full nothing more is read
/// from the network, while heartbeats go on.
const QUEUE: usize = 256;
const MAX_MEMBER_REQUESTS: usize = 64;
const MAX_STREAM_REQUESTS: usize = 32;
const MAX_GUILD_REQUESTS: usize = 64;

#[derive(Clone, Debug)]
pub enum GatewayEvent {
    Status(Status),
    Event(Event),
    /// The server replaced the token. Already in use here: store it, and give it
    /// to [`crate::Rest::set_token`].
    TokenRotated(Token),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Status {
    Connecting,
    /// After a resume nothing was missed. Otherwise a new [`Event::Ready`] follows.
    Online {
        resumed: bool,
    },
    /// Will try again by itself, or now with [`GatewayHandle::poke`].
    Waiting {
        retry_in: Duration,
        failures: u32,
        reason: DropReason,
    },
    /// Last event: this connection will not come back.
    Closed(CloseReason),
}

/// Why a connection ended that will be made again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DropReason {
    Network,
    /// The server moves its sessions elsewhere, a routine event.
    Moved,
    /// No answer to heartbeats.
    Silent,
    SessionRefused,
    /// With the code given by the server.
    Closed(u16),
    Protocol,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CloseReason {
    /// The handle or the receiver was dropped.
    Requested,
    /// The token is dead: forget it and log in again.
    TokenRefused,
    TooManySessions,
    /// The server does not speak this version of the protocol.
    Incompatible(u16),
}

#[derive(Clone, Default)]
pub struct GatewayOptions {
    /// The status to take at once. Otherwise the one of the account.
    pub presence: Option<PresenceUpdate>,
    /// Such as `fr` or `en-US`.
    pub locale: Option<String>,
    pub inspector: Option<Arc<dyn Inspector>>,
}

/// The status shown by this session. Accepted 5 times in 20 seconds at most.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PresenceUpdate {
    pub status: model::Status,
    pub custom_status: Option<CustomStatus>,
    /// When the user left the computer, in Unix milliseconds. Mobile
    /// notifications are only sent for people who are away.
    pub idle_since: Option<u64>,
    pub game: Option<Game>,
}

/// What is being played, for the others to see.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Game {
    pub name: String,
    /// Its number at Discord, which gives it its picture.
    pub application: Option<Snowflake>,
    /// Since when, in Unix milliseconds.
    pub since: u64,
}

impl PresenceUpdate {
    fn to_value(&self) -> Value {
        let activities: Vec<_> = self
            .custom_status
            .iter()
            .map(|custom| {
                let mut activity = json!({ "name": "Custom Status", "type": 4 });
                if let Some(text) = &custom.text {
                    activity["state"] = text.as_str().into();
                }
                if custom.emoji_name.is_some() {
                    activity["emoji"] = json!({ "id": custom.emoji_id, "name": custom.emoji_name });
                }
                activity
            })
            .chain(self.game.iter().map(|game| {
                let mut activity = json!({ "name": game.name, "type": 0, "timestamps": { "start": game.since } });
                if let Some(application) = game.application {
                    activity["application_id"] = json!(application);
                }
                activity
            }))
            .collect();
        json!({
            "status": self.status,
            "since": self.idle_since.unwrap_or(0),
            "activities": activities,
            "afk": self.idle_since.is_some(),
        })
    }
}

/// What to receive from a guild, beyond its messages. The default is nothing.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize)]
pub struct GuildSubscription {
    pub typing: bool,
    pub threads: bool,
    pub activities: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub member_updates: bool,
    /// People whose presence matters, such as the ones in an open profile.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Snowflake>,
    /// Parts of the member list to keep up to date, by channel, as inclusive
    /// ranges of 100: `[0, 99]`, `[100, 199]`. Three ranges at most.
    pub channels: BTreeMap<Snowflake, Vec<[u32; 2]>>,
    /// Threads whose members are shown.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub thread_member_lists: Vec<Snowflake>,
}

/// A search for members, answered by [`Event::GuildMembersChunk`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct MemberRequest {
    guild_id: Snowflake,
    #[serde(skip_serializing_if = "Option::is_none")]
    query: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u8>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    user_ids: Vec<Snowflake>,
    presences: bool,
    /// Repeated in the answer, 32 bytes at most.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
}

impl MemberRequest {
    /// People whose name starts with `prefix`, 100 at most.
    pub fn search(guild: Snowflake, prefix: &str, limit: u8) -> Self {
        Self {
            guild_id: guild,
            query: Some(prefix.to_owned()),
            limit: Some(limit.clamp(1, 100)),
            user_ids: Vec::new(),
            presences: true,
            nonce: None,
        }
    }

    /// Given people, 100 at most: the authors of messages, typically.
    pub fn users(guild: Snowflake, mut users: Vec<Snowflake>) -> Self {
        users.truncate(100);
        Self { guild_id: guild, query: None, limit: None, user_ids: users, presences: true, nonce: None }
    }
}

/// Measures of a connection, kept across reconnections.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Counters {
    /// Time the last heartbeat took to be acknowledged.
    pub latency: Option<Duration>,
    pub frames_received: u64,
    /// As transferred, compressed.
    pub bytes_received: u64,
    pub bytes_decompressed: u64,
    pub bytes_sent: u64,
}

#[derive(Default)]
struct Shared {
    outbox: Mutex<Outbox>,
    wake: Notify,
    session: Mutex<Option<String>>,
    /// Microseconds, 0 when unknown.
    latency: AtomicU32,
    frames: AtomicU64,
    received: AtomicU64,
    decompressed: AtomicU64,
    sent: AtomicU64,
}

/// What the application wants, which only matters in its latest state: nothing
/// piles up while the connection is down.
#[derive(Default)]
struct Outbox {
    presence: Option<PresenceUpdate>,
    presence_changed: bool,
    subscriptions: BTreeMap<Snowflake, GuildSubscription>,
    subscriptions_changed: BTreeSet<Snowflake>,
    members: VecDeque<MemberRequest>,
    voice: Option<UpdateVoiceState>,
    /// About shared screens, in order. Only of the current session.
    streams: VecDeque<(Opcode, Value)>,
    /// About guilds. Only of the current session too.
    guilds: VecDeque<(Opcode, Value)>,
    /// Replaces the current one from the next connection on.
    token: Option<Token>,
    poked: bool,
    closed: bool,
}

/// What to ask about shared screens (U). Only for the call we are in, from this connection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StreamRequest {
    /// Shares ours. Asked again, it gives another way to connect to the same one.
    Create {
        guild: Option<Snowflake>,
        channel: Snowflake,
    },
    Watch(StreamKey),
    /// Ends ours, or stops watching.
    Stop(StreamKey),
    Pause(StreamKey, bool),
}

impl StreamRequest {
    fn message(self) -> (Opcode, Value) {
        match self {
            Self::Create { guild, channel } => {
                let kind = if guild.is_some() { StreamKind::Guild } else { StreamKind::Call };
                let create = CreateStream { kind, guild_id: guild, channel_id: channel, preferred_region: None };
                (Opcode::StreamCreate, json!(create))
            }
            Self::Watch(stream_key) => (Opcode::StreamWatch, json!(OnStream { stream_key })),
            Self::Stop(stream_key) => (Opcode::StreamDelete, json!(OnStream { stream_key })),
            Self::Pause(stream_key, paused) => (Opcode::StreamSetPaused, json!(SetStreamPaused { stream_key, paused })),
        }
    }
}

/// Controls the connection of one instance. Dropping it goes offline.
pub struct GatewayHandle {
    shared: Arc<Shared>,
}

impl fmt::Debug for GatewayHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GatewayHandle").field("counters", &self.counters()).finish_non_exhaustive()
    }
}

impl GatewayHandle {
    /// Connects, and stays connected until dropped or refused.
    pub fn spawn(
        rt: &tokio::runtime::Handle,
        endpoints: &Endpoints,
        token: Token,
        options: GatewayOptions,
    ) -> (Self, mpsc::Receiver<GatewayEvent>) {
        let (events, receiver) = mpsc::channel(QUEUE);
        let shared = Arc::<Shared>::default();
        shared.outbox.lock().presence = options.presence.clone();
        rt.spawn(Driver::new(endpoints, token, options, shared.clone(), events).run());
        (Self { shared }, receiver)
    }

    fn change(&self, f: impl FnOnce(&mut Outbox)) {
        f(&mut self.shared.outbox.lock());
        self.shared.wake.notify_one();
    }

    /// Replaces what is received from a guild. Kept across reconnections.
    pub fn subscribe(&self, guild: Snowflake, subscription: GuildSubscription) {
        self.change(|out| {
            if out.subscriptions.get(&guild) != Some(&subscription) {
                out.subscriptions.insert(guild, subscription);
                out.subscriptions_changed.insert(guild);
            }
        });
    }

    pub fn unsubscribe(&self, guild: Snowflake) {
        self.change(|out| {
            if out.subscriptions.remove(&guild).is_some() {
                out.subscriptions_changed.insert(guild);
            }
        });
    }

    /// The oldest requests are forgotten when too many are waiting.
    pub fn request_members(&self, request: MemberRequest) {
        self.change(|out| {
            if out.members.len() == MAX_MEMBER_REQUESTS {
                out.members.pop_front();
            }
            out.members.push_back(request);
        });
    }

    /// Joins a voice channel or a call, moves, mutes or leaves: the whole of our state, each time.
    /// The answer comes as [`Event::VoiceStateUpdate`] and [`Event::VoiceServerUpdate`].
    ///
    /// While the connection is down only the last one waits: to give up joining, ask to leave. It is
    /// said once: after [`Status::Online`] without a resume we are nowhere, and to come back is to
    /// ask again.
    pub fn set_voice_state(&self, state: UpdateVoiceState) {
        self.change(|out| out.voice = Some(state));
    }

    /// Asks something about a shared screen. The answer is [`Event::StreamCreate`] then
    /// [`Event::StreamServerUpdate`], to connect with [`crate::voice::Target::stream`], or
    /// [`Event::StreamDelete`] with a reason. Forgotten with the session: after a new one the call
    /// has to be joined again first.
    pub fn stream(&self, request: StreamRequest) {
        self.change(|out| {
            if out.streams.len() == MAX_STREAM_REQUESTS {
                out.streams.pop_front();
            }
            out.streams.push_back(request.message());
        });
    }

    /// Asks for the statuses of the voice channels of a guild, which come as [`Event::ChannelInfo`].
    /// Forgotten with the session.
    pub fn request_statuses(&self, guild: Snowflake) {
        self.ask(Opcode::RequestChannelInfo, json!({ "guild_id": guild, "fields": ["status"] }));
    }

    /// Asks for the soundboards of some guilds: one [`Event::SoundboardSounds`] for each. Forgotten
    /// with the session.
    pub fn request_sounds(&self, guilds: &[Snowflake]) {
        // Far from what a message may weigh.
        for guilds in guilds.chunks(100) {
            self.ask(Opcode::RequestSoundboardSounds, json!({ "guild_ids": guilds }));
        }
    }

    fn ask(&self, op: Opcode, data: Value) {
        self.change(|out| {
            if out.guilds.len() == MAX_GUILD_REQUESTS {
                out.guilds.pop_front();
            }
            out.guilds.push_back((op, data));
        });
    }

    pub fn set_presence(&self, presence: PresenceUpdate) {
        self.change(|out| {
            out.presence_changed |= out.presence.as_ref() != Some(&presence);
            out.presence = Some(presence);
        });
    }

    /// To call when the server gave another token through [`crate::Rest`]: the
    /// connection lives on, and the next one will need it.
    pub fn set_token(&self, token: Token) {
        self.change(|out| out.token = Some(token));
    }

    /// To call when the network changed or the computer woke up: checks the
    /// connection at once, or stops waiting before the next attempt.
    pub fn poke(&self) {
        self.change(|out| out.poked = true);
    }

    /// Needed by [`crate::InteractionContext`]. `None` while there is no session.
    pub fn session_id(&self) -> Option<String> {
        self.shared.session.lock().clone()
    }

    pub fn counters(&self) -> Counters {
        let s = &self.shared;
        let latency = s.latency.load(Ordering::Relaxed);
        Counters {
            latency: (latency > 0).then(|| Duration::from_micros(latency.into())),
            frames_received: s.frames.load(Ordering::Relaxed),
            bytes_received: s.received.load(Ordering::Relaxed),
            bytes_decompressed: s.decompressed.load(Ordering::Relaxed),
            bytes_sent: s.sent.load(Ordering::Relaxed),
        }
    }
}

impl Drop for GatewayHandle {
    fn drop(&mut self) {
        self.change(|out| out.closed = true);
    }
}
