//! The WebSocket side: one task per connection.

mod ready;
pub use ready::{people_in_voice, visible_guild};
pub mod session;

use crate::{
    app::App,
    auth,
    error::{Error, Result},
    limit, member_list,
    net::{ClientIp, say_why},
    store::{self, Sql, ToDb},
    voice::{self, streams::Ask},
};
use axum::{
    extract::{
        Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::Response,
};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::{Value, json, value::RawValue};
use session::{Next, Packet, Session, frame};
use std::{collections::HashMap, io::Write, sync::Arc, time::Duration};
use tokio::time::{Instant, sleep_until, timeout};
use turbocord_model::{
    gateway::{OnStream, RawFrame, RequestCallConnect, close},
    *,
};

const HEARTBEAT: Duration = Duration::from_millis(41_250);
/// How long an interrupted session waits for its client.
const RESUME_WINDOW: Duration = Duration::from_secs(90);
const IDENTIFY_WITHIN: Duration = Duration::from_secs(30);
const SEND_WITHIN: Duration = Duration::from_secs(20);
const MAX_PAYLOAD: usize = 64 << 10;
/// Frames accepted from a client per minute.
const MAX_FRAMES: u32 = 120;

#[derive(Deserialize)]
pub struct Params {
    v: Option<String>,
    encoding: Option<String>,
    compress: Option<String>,
}

pub async fn connect(
    State(app): State<Arc<App>>,
    ClientIp(ip): ClientIp,
    Query(params): Query<Params>,
    upgrade: WebSocketUpgrade,
) -> Result<Response> {
    app.limits.check(limit::CONNECT, ip)?;
    Ok(upgrade.max_message_size(MAX_PAYLOAD).max_frame_size(MAX_PAYLOAD).on_upgrade(async move |socket| {
        let encoder = match Encoder::new(params.compress.as_deref()) {
            Ok(e) => e,
            Err(e) => return tracing::error!("cannot compress: {e}"),
        };
        let mut link = Link { socket, encoder };
        let code = match (params.v.as_deref(), params.encoding.as_deref()) {
            (None | Some("8" | "9" | "10"), None | Some("json")) => run(&app, &mut link).await,
            (_, None | Some("json")) => Err(close::INVALID_VERSION),
            _ => Err(close::DECODE_ERROR),
        };
        if let Err(code) = code {
            say_why(&mut link.socket, code, reason(code), SEND_WITHIN).await;
        }
    }))
}

fn reason(code: u16) -> &'static str {
    match code {
        close::DECODE_ERROR => "Error while decoding payload.",
        close::NOT_AUTHENTICATED => "Not authenticated.",
        close::AUTHENTICATION_FAILED => "Authentication failed.",
        close::ALREADY_AUTHENTICATED => "Already authenticated.",
        close::RATE_LIMITED => "Rate limited.",
        close::SESSION_TIMED_OUT => "Session timed out.",
        close::INVALID_VERSION => "Invalid API version.",
        _ => "Unknown error.",
    }
}

/// One compression context per connection, flushed at the end of each message.
enum Encoder {
    Plain,
    Zlib(flate2::write::ZlibEncoder<Vec<u8>>),
    Zstd(zstd::stream::write::Encoder<'static, Vec<u8>>),
}

impl Encoder {
    fn new(kind: Option<&str>) -> std::io::Result<Self> {
        Ok(match kind {
            Some("zlib-stream") => Self::Zlib(flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast())),
            Some("zstd-stream") => {
                let mut e = zstd::stream::write::Encoder::new(Vec::new(), 1)?;
                // The default window costs megabytes per connection.
                e.window_log(17)?;
                Self::Zstd(e)
            }
            _ => Self::Plain,
        })
    }

    fn encode(&mut self, text: String) -> std::io::Result<Message> {
        fn deflate<W: Write>(w: &mut W, text: &str) -> std::io::Result<()> {
            w.write_all(text.as_bytes())?;
            w.flush()
        }
        Ok(Message::Binary(match self {
            Self::Plain => return Ok(Message::Text(text.into())),
            Self::Zlib(e) => {
                deflate(e, &text)?;
                std::mem::take(e.get_mut()).into()
            }
            Self::Zstd(e) => {
                deflate(e, &text)?;
                std::mem::take(e.get_mut()).into()
            }
        }))
    }
}

/// The reason to end a connection: `Err` carries a close code to send, `Ok`
/// means that the client is already gone.
type Ended<T = ()> = std::result::Result<T, u16>;

struct Link {
    socket: WebSocket,
    encoder: Encoder,
}

/// Something received from the client.
enum Incoming {
    Text(String),
    Closed {
        /// The client said it will not come back.
        for_good: bool,
    },
}

impl Link {
    async fn send(&mut self, text: String) -> Ended {
        let message = self.encoder.encode(text).map_err(|_| close::UNKNOWN_ERROR)?;
        match timeout(SEND_WITHIN, self.socket.send(message)).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(close::UNKNOWN_ERROR),
        }
    }

    async fn op(&mut self, op: u8, d: Value) -> Ended {
        self.send(json!({"op": op, "d": d}).to_string()).await
    }

    /// Cancel-safe.
    async fn receive(&mut self) -> Incoming {
        loop {
            return match self.socket.recv().await {
                Some(Ok(Message::Text(t))) => Incoming::Text(t.as_str().to_owned()),
                Some(Ok(Message::Binary(b))) => match String::from_utf8(b.into()) {
                    Ok(t) => Incoming::Text(t),
                    Err(_) => Incoming::Text(String::new()),
                },
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(Message::Close(f))) => {
                    Incoming::Closed { for_good: f.is_none_or(|f| matches!(f.code, 1000 | 1001)) }
                }
                Some(Err(_)) | None => Incoming::Closed { for_good: false },
            };
        }
    }
}

#[derive(Deserialize)]
struct Identify {
    token: String,
    #[serde(default, deserialize_with = "or_default")]
    capabilities: u64,
    #[serde(default)]
    presence: Option<PresenceUpdate>,
}

#[derive(Deserialize)]
struct PresenceUpdate {
    /// Clients also send `"unknown"`, which changes nothing.
    status: Value,
    #[serde(default, deserialize_with = "or_default")]
    activities: Vec<Activity>,
}

#[derive(Deserialize)]
struct Resume {
    token: String,
    session_id: String,
    #[serde(default)]
    seq: u64,
}

fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

impl PresenceUpdate {
    fn into_parts(self) -> Option<(Status, Vec<Activity>)> {
        let known = matches!(self.status.as_str(), Some("online" | "idle" | "dnd" | "invisible" | "offline"));
        let status = match serde_json::from_value(self.status) {
            Ok(Status::Offline) => Status::Invisible,
            Ok(s) if known => s,
            _ => return None,
        };
        let clip = |s: Option<String>| s.map(|s| s.chars().take(128).collect());
        let activities = self.activities.into_iter().take(3).map(|a| Activity {
            name: a.name.chars().take(128).collect(),
            state: clip(a.state),
            details: clip(a.details),
            emoji: a.emoji.filter(|e| e.name.as_ref().is_none_or(|n| n.len() <= 64)),
            ..a
        });
        known.then(|| (status, activities.collect()))
    }
}

fn parse<T: DeserializeOwned>(d: Option<&RawValue>) -> Ended<T> {
    serde_json::from_str(d.map_or("null", RawValue::get)).map_err(|_| close::DECODE_ERROR)
}

/// A failure of ours, or a refusal the protocol has no better code for.
fn failed(e: Error) -> u16 {
    match e {
        Error::Known(401, ..) => close::AUTHENTICATION_FAILED,
        Error::RateLimited(_) => close::RATE_LIMITED,
        e => {
            tracing::error!("gateway: {e:?}");
            close::UNKNOWN_ERROR
        }
    }
}

async fn run(app: &Arc<App>, link: &mut Link) -> Ended {
    link.op(10, json!({"heartbeat_interval": HEARTBEAT.as_millis() as u64})).await?;
    let deadline = Instant::now() + IDENTIFY_WITHIN;
    let (session, epoch) = loop {
        let text = match tokio::time::timeout_at(deadline, link.receive()).await {
            Err(_) => return Err(close::NOT_AUTHENTICATED),
            Ok(Incoming::Closed { .. }) => return Ok(()),
            Ok(Incoming::Text(t)) => t,
        };
        let frame: RawFrame = serde_json::from_str(&text).map_err(|_| close::DECODE_ERROR)?;
        match frame.op {
            1 | 40 => link.op(11, Value::Null).await?,
            2 => {
                let Identify { token, capabilities, presence } = parse(frame.d)?;
                let presence = presence.and_then(PresenceUpdate::into_parts);
                let opened =
                    app.write(move |tx| ready::open(tx, &token, capabilities, presence)).await.map_err(failed)?;
                let session = opened.session;
                // From here on the session exists: leave through `end`.
                let sent = async {
                    link.send(self::frame("READY", 1, &opened.ready)).await?;
                    session.push(&opened.supplemental);
                    Ok(())
                };
                if let Err(code) = sent.await {
                    end(app, &session, 0, false);
                    return Err(code);
                }
                app.presence_changed(session.user);
                break (session, 0);
            }
            6 => {
                let Resume { token, session_id, seq } = parse(frame.d)?;
                let login = app.read(move |cx| auth::verify(cx, &token)).await.map_err(failed)?;
                let session = app.hub.session(&session_id).filter(|s| s.user == login.user && s.login == login.id);
                let Some((session, epoch)) = session.and_then(|s| s.attach(seq).map(|e| (s, e))) else {
                    link.op(9, Value::Bool(false)).await?;
                    continue;
                };
                let resumed = async {
                    flush(link, &session, epoch).await?;
                    link.send(self::frame("RESUMED", session.seq(), "{}")).await
                };
                if let Err(code) = resumed.await {
                    end(app, &session, epoch, true);
                    return Err(code);
                }
                break (session, epoch);
            }
            _ => return Err(close::NOT_AUTHENTICATED),
        }
    };
    let ended = serve(app, link, &session, epoch).await;
    // Whatever was cut may come back, unless it was told not to.
    let resumable = !matches!(ended, Ok(true) | Err(close::AUTHENTICATION_FAILED));
    end(app, &session, epoch, resumable);
    ended.map(|_| ())
}

/// Returns whether the client left for good.
async fn serve(app: &Arc<App>, link: &mut Link, session: &Arc<Session>, epoch: u64) -> Ended<bool> {
    let patience = HEARTBEAT + HEARTBEAT / 2;
    let mut deadline = Instant::now() + patience;
    let (mut window, mut frames) = (Instant::now(), 0);
    loop {
        let text = tokio::select! {
            () = session.wake.notified() => {
                if !flush(link, session, epoch).await? {
                    return Ok(false);
                }
                continue;
            }
            () = sleep_until(deadline) => return Err(close::SESSION_TIMED_OUT),
            incoming = link.receive() => match incoming {
                Incoming::Closed { for_good } => return Ok(for_good),
                Incoming::Text(t) => t,
            },
        };
        if window.elapsed() > Duration::from_secs(60) {
            (window, frames) = (Instant::now(), 0);
        }
        frames += 1;
        if frames > MAX_FRAMES {
            return Err(close::RATE_LIMITED);
        }
        let frame: RawFrame = serde_json::from_str(&text).map_err(|_| close::DECODE_ERROR)?;
        match frame.op {
            1 | 40 => {
                deadline = Instant::now() + patience;
                let login = session.login;
                // Also notices accounts signed out by another process (the command line).
                let valid = app.read(move |cx| Ok(cx.exists("SELECT 1 FROM sessions WHERE id = ?", [login.db()])?));
                if !valid.await.map_err(failed)? {
                    return Err(close::AUTHENTICATION_FAILED);
                }
                // The answer comes after all that happened before the question.
                if !flush(link, session, epoch).await? {
                    return Ok(false);
                }
                link.op(11, Value::Null).await?;
            }
            2 | 6 => return Err(close::ALREADY_AUTHENTICATED),
            3 => {
                if let Some((status, activities)) = parse::<PresenceUpdate>(frame.d)?.into_parts() {
                    app.hub.set_presence(session.user, status, activities);
                    app.presence_changed(session.user);
                }
            }
            4 => {
                let wanted = parse(frame.d)?;
                reply(voice::states::update(app, session, wanted).await)?;
            }
            8 => {
                let request = parse(frame.d)?;
                reply(request_members(app, session, request).await)?;
            }
            13 => {
                let RequestCallConnect { channel_id } = parse(frame.d)?;
                let session = session.clone();
                let told = app.write(move |tx| {
                    tx.access(session.user, channel_id)?;
                    if let Some(call) = voice::calls::announcement(tx, channel_id)? {
                        session.push(&call);
                    }
                    Ok(())
                });
                reply(told.await)?;
            }
            14 => {
                let Subscribe { guild_id, subscription } = parse(frame.d)?;
                reply(subscribe(app, session, HashMap::from([(guild_id, subscription)])).await)?;
            }
            37 => {
                let SubscribeBulk { subscriptions } = parse(frame.d)?;
                reply(subscribe(app, session, subscriptions).await)?;
            }
            18..=20 | 22 => {
                let ask = match frame.op {
                    18 => Ask::Create(parse(frame.d)?),
                    19 => Ask::Stop(parse::<OnStream>(frame.d)?.stream_key),
                    20 => Ask::Watch(parse::<OnStream>(frame.d)?.stream_key),
                    _ => Ask::Pause(parse(frame.d)?),
                };
                reply(voice::streams::ask(app, session, ask).await)?;
            }
            // Activities...: not offered here.
            _ => {}
        }
    }
}

/// Requests about things the client may not see are ignored, as Discord does.
fn reply(result: Result<()>) -> Ended {
    match result {
        Ok(()) | Err(Error::Known(..) | Error::RateLimited(_)) => Ok(()),
        Err(e) => Err(failed(e)),
    }
}

/// Sends everything pending. False if another connection took over.
async fn flush(link: &mut Link, session: &Session, epoch: u64) -> Ended<bool> {
    loop {
        match session.take(epoch, 64) {
            Next::Events(events) if events.is_empty() => return Ok(true),
            Next::Events(events) => {
                for (seq, packet) in events {
                    link.send(packet.frame(seq)).await?;
                }
            }
            Next::Close(code) => return Err(code),
            Next::Replaced => return Ok(false),
        }
    }
}

fn end(app: &Arc<App>, session: &Arc<Session>, epoch: u64, resumable: bool) {
    if !session.detach(epoch) {
        return;
    }
    if !resumable {
        close(app, session);
        return;
    }
    let (app, session) = (app.clone(), session.clone());
    tokio::spawn(async move {
        tokio::time::sleep(RESUME_WINDOW).await;
        if session.abandoned(epoch) {
            close(&app, &session);
        }
    });
}

fn close(app: &Arc<App>, session: &Session) {
    if app.hub.close(session) {
        app.presence_changed(session.user);
    }
    voice::states::session_ended(app, session);
}

// ---- Members --------------------------------------------------------------

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    Many(Vec<Snowflake>),
    One(Snowflake),
}

impl OneOrMany {
    fn into_vec(self) -> Vec<Snowflake> {
        match self {
            Self::Many(v) => v,
            Self::One(id) => vec![id],
        }
    }
}

#[derive(Deserialize)]
struct RequestMembers {
    guild_id: OneOrMany,
    query: Option<String>,
    #[serde(default)]
    limit: u32,
    user_ids: Option<OneOrMany>,
    #[serde(default, deserialize_with = "or_default")]
    presences: bool,
    nonce: Option<String>,
}

const CHUNK: usize = 1000;

async fn request_members(app: &Arc<App>, session: &Arc<Session>, r: RequestMembers) -> Result<()> {
    app.limits.check(limit::EXPENSIVE, session.user)?;
    let session = session.clone();
    app.read(move |cx| {
        let nonce = r.nonce.filter(|n| n.len() <= 32);
        let wanted: Option<Vec<_>> = r.user_ids.map(|ids| ids.into_vec().into_iter().take(100).collect());
        for id in r.guild_id.into_vec().into_iter().take(1) {
            let guild = cx.guild_of(session.user, id)?;
            let (members, not_found) = match &wanted {
                Some(ids) => {
                    let (known, unknown): (Vec<_>, Vec<_>) =
                        ids.iter().copied().partition(|u| guild.members.contains_key(u));
                    let members = known.iter().filter_map(|u| store::member(cx, id, *u).transpose());
                    (members.collect::<anyhow::Result<_>>()?, unknown)
                }
                None => {
                    let staff = [Permissions::KICK_MEMBERS, Permissions::BAN_MEMBERS, Permissions::MANAGE_ROLES];
                    let perms = guild.permissions(session.user);
                    let everyone = r.limit == 0 && staff.iter().any(|p| perms.contains(*p));
                    let limit = if everyone { u32::MAX } else { r.limit.clamp(1, 100) };
                    (search_members(cx, id, r.query.as_deref().unwrap_or(""), limit)?, Vec::new())
                }
            };
            let count = members.len().div_ceil(CHUNK).max(1);
            for i in 0..count {
                let chunk = &members[(i * CHUNK).min(members.len())..((i + 1) * CHUNK).min(members.len())];
                let mut d = json!({
                    "guild_id": id, "members": chunk, "chunk_index": i, "chunk_count": count,
                    "not_found": not_found, "nonce": nonce,
                });
                if r.presences {
                    d["presences"] = json!(cx.app.hub.presences(chunk.iter().filter_map(Member::id)));
                }
                session.push(&Packet::new("GUILD_MEMBERS_CHUNK", &d)?);
            }
        }
        Ok(())
    })
    .await
}

/// Members whose nickname, display name or user name starts with `query`.
pub fn search_members(
    conn: &rusqlite::Connection,
    guild: Snowflake,
    query: &str,
    limit: u32,
) -> anyhow::Result<Vec<Member>> {
    store::members(
        conn,
        "m.guild_id = ?1 AND (instr(fold(m.nick), ?2) = 1 OR instr(fold(u.global_name), ?2) = 1
            OR instr(fold(u.username), ?2) = 1) ORDER BY u.username LIMIT ?3",
        (guild.db(), turbocord_model::text::folded(query), limit),
    )
}

#[derive(Deserialize)]
struct Subscribe {
    guild_id: Snowflake,
    #[serde(flatten)]
    subscription: Subscription,
}

#[derive(Deserialize)]
struct SubscribeBulk {
    subscriptions: HashMap<Snowflake, Subscription>,
}

#[derive(Deserialize)]
struct Subscription {
    /// Absent when only something else changes.
    channels: Option<HashMap<Snowflake, Vec<[u32; 2]>>>,
}

async fn subscribe(app: &Arc<App>, session: &Arc<Session>, guilds: HashMap<Snowflake, Subscription>) -> Result<()> {
    let session = session.clone();
    app.read(move |cx| {
        for (id, Subscription { channels }) in guilds.into_iter().take(100) {
            let Some(channels) = channels else { continue };
            let Ok(guild) = cx.guild_of(session.user, id) else { continue };
            let mut views = Vec::new();
            for (channel, ranges) in channels.iter().take(3) {
                match cx.access(session.user, *channel) {
                    // The list of a thread is that of its parent.
                    Ok(a) if a.channel.guild_id == Some(id) => views.push(member_list::view(a.anchor(), ranges)),
                    Ok(_) | Err(Error::Known(..)) => {}
                    Err(e) => return Err(e),
                }
            }
            session.watch(id, views.clone());
            member_list::send(cx, &guild, &[(session.clone(), views)])?;
        }
        Ok(())
    })
    .await
}
