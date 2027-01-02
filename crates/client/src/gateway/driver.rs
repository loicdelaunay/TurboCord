//! The task owning a connection: a small state machine around one socket.

use super::{
    CloseReason, DropReason, GatewayEvent, GatewayOptions, GuildSubscription, Shared, Status, inflate::Inflater,
};
use crate::{
    Direction, Endpoints, Error, Inspector, Record, Result, Token,
    endpoints::{is_encrypted, is_local},
    inspect::{redact, watching},
    jitter,
    ws::{self, Socket},
};
use futures::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, atomic::Ordering},
    time::{Duration, SystemTime},
};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout},
};
use tokio_tungstenite::tungstenite::Message;
use turbocord_model::{
    Event, Opcode, Snowflake,
    gateway::{Frame, RawFrame, close},
};
use url::Url;

/// In order of preference. Falls back when the server fails before its first frame.
const COMPRESSIONS: [&str; 3] = ["zstd-stream", "zlib-stream", ""];

/// Lists the parts of the protocol this client understands:
/// deduplicated users, a first payload in two parts, versioned lists, calls
/// already going on, and periodic summaries rather than every event of guilds nobody looks at.
const CAPABILITIES: u32 =
    1 | 1 << 1 | 1 << 2 | 1 << 3 | 1 << 4 | 1 << 5 | 1 << 8 | 1 << 9 | 1 << 10 | 1 << 12 | 1 << 13 | 1 << 14;

/// The server closes connections sending 120 frames in a minute. The rest is for heartbeats.
const FRAMES_PER_MINUTE: usize = 110;
/// The server refuses more than 15 KiB.
const MAX_PAYLOAD: usize = 14 * 1024;
const SEND_TIMEOUT: Duration = Duration::from_secs(15);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(60);
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// A connection lasting less than this counts as a failure.
const STABLE: Duration = Duration::from_secs(30);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// Any code but 1000 and 1001, which would end the session.
const RESUMABLE: u16 = 4000;

pub(super) struct Driver {
    shared: Arc<Shared>,
    events: mpsc::Sender<GatewayEvent>,
    gateway: Url,
    official: bool,
    bulk_subscriptions: bool,
    token: Token,
    locale: Option<String>,
    inspector: Option<Arc<dyn Inspector>>,
    session: Option<Session>,
    sequence: Option<u64>,
    compression: usize,
}

struct Session {
    id: String,
    url: Option<Url>,
}

/// How a connection ended.
enum End {
    Stop(CloseReason),
    Retry(DropReason),
}

impl From<Error> for End {
    fn from(e: Error) -> Self {
        Self::Retry(if matches!(e, Error::Protocol(_)) { DropReason::Protocol } else { DropReason::Network })
    }
}

/// The state of one connection.
struct Link {
    /// Not received by the application yet. Nothing is read meanwhile.
    pending: VecDeque<GatewayEvent>,
    interval: Duration,
    next_beat: Instant,
    /// When the last heartbeat left, until it is acknowledged.
    unanswered: Option<Instant>,
    /// Reading waited for the application: an answer may be there, only unread.
    stalled: bool,
    /// A heartbeat was sent to check the connection and must be answered quickly.
    probing: bool,
    greeted: bool,
    online: Option<Instant>,
    /// When to identify or resume.
    login_at: Option<Instant>,
    resuming: bool,
    /// By when the handshake must be over.
    deadline: Option<Instant>,
    /// When frames were sent during the last minute.
    sent: VecDeque<Instant>,
}

impl Driver {
    pub fn new(
        endpoints: &Endpoints,
        token: Token,
        options: GatewayOptions,
        shared: Arc<Shared>,
        events: mpsc::Sender<GatewayEvent>,
    ) -> Self {
        Self {
            shared,
            events,
            gateway: endpoints.gateway.clone(),
            official: endpoints.quirks.official,
            bulk_subscriptions: endpoints.quirks.bulk_subscriptions,
            token,
            locale: options.locale,
            inspector: options.inspector,
            session: None,
            sequence: None,
            compression: 0,
        }
    }

    pub async fn run(mut self) {
        let mut failures = 0;
        let reason = loop {
            if !self.emit(GatewayEvent::Status(Status::Connecting)).await {
                return;
            }
            let end = self.connect(&mut failures).await;
            self.shared.latency.store(0, Ordering::Relaxed);
            match end {
                End::Stop(reason) => break reason,
                End::Retry(reason) => {
                    if failures == 3 {
                        // The address given for resuming may be the problem, not the session.
                        if let Some(session) = &mut self.session {
                            session.url = None;
                        }
                    }
                    let retry_in = backoff(failures);
                    tracing::debug!(?reason, failures, ?retry_in, "gateway connection lost");
                    let status = Status::Waiting { retry_in, failures, reason };
                    if !self.emit(GatewayEvent::Status(status)).await || !self.wait(retry_in).await {
                        break CloseReason::Requested;
                    }
                    failures += 1;
                }
            }
        };
        *self.shared.session.lock() = None;
        self.emit(GatewayEvent::Status(Status::Closed(reason))).await;
    }

    /// Whether the application still listens.
    async fn emit(&self, event: GatewayEvent) -> bool {
        self.events.send(event).await.is_ok()
    }

    /// Whether to try again. Stops early when poked.
    async fn wait(&self, delay: Duration) -> bool {
        let until = Instant::now() + delay;
        loop {
            {
                let mut outbox = self.shared.outbox.lock();
                if outbox.closed {
                    return false;
                }
                if std::mem::take(&mut outbox.poked) {
                    return true;
                }
            }
            tokio::select! {
                () = sleep_until(until) => return true,
                () = self.shared.wake.notified() => {}
                () = self.events.closed() => return false,
            }
        }
    }

    fn forget_session(&mut self) {
        self.session = None;
        self.sequence = None;
        *self.shared.session.lock() = None;
    }

    /// Where to connect: sessions are resumed at the address given for that.
    fn address(&self) -> Url {
        let mut url = self.session.as_ref().and_then(|s| s.url.clone()).unwrap_or_else(|| self.gateway.clone());
        url.set_query(None);
        url.query_pairs_mut().append_pair("v", "9").append_pair("encoding", "json");
        if !COMPRESSIONS[self.compression].is_empty() {
            url.query_pairs_mut().append_pair("compress", COMPRESSIONS[self.compression]);
        }
        url
    }

    async fn connect(&mut self, failures: &mut u32) -> End {
        let address = self.address();
        let connected = tokio::select! {
            connected = ws::connect(&address, None, ws::MAX_MESSAGE) => connected,
            () = self.events.closed() => return End::Stop(CloseReason::Requested),
        };
        let mut socket = match connected {
            Ok(socket) => socket,
            Err(e) => {
                tracing::debug!(error = %e, "gateway connection failed");
                // A server being restarted has nothing against the compression.
                if matches!(e, Error::Api { status: 400..=499, .. }) {
                    self.next_compression();
                }
                return e.into();
            }
        };
        let mut link = Link::new();
        let end = self.exchange(&mut socket, &mut link).await;
        if link.online.is_some_and(|since| since.elapsed() > STABLE) {
            *failures = 0;
        }
        if !link.greeted && matches!(end, End::Retry(DropReason::Protocol | DropReason::Closed(4000..))) {
            self.next_compression();
        }
        let code = if matches!(end, End::Stop(CloseReason::Requested)) { 1000 } else { RESUMABLE };
        ws::close(socket, code).await;
        end
    }

    fn next_compression(&mut self) {
        self.compression = (self.compression + 1) % COMPRESSIONS.len();
    }

    /// Runs a connection until its end.
    async fn exchange(&mut self, socket: &mut Socket, link: &mut Link) -> End {
        let (events, shared) = (self.events.clone(), self.shared.clone());
        let mut inflater = Inflater::new();
        // Looked at once, as what was asked while offline woke nobody up.
        let mut flush = true;
        loop {
            if flush {
                match self.flush(socket, link).await {
                    Ok(blocked) => flush = blocked,
                    Err(end) => return end,
                }
            }
            link.stalled |= !link.pending.is_empty() && events.capacity() == 0;
            let result: Result<(), End> = tokio::select! {
                biased;
                permit = events.reserve(), if !link.pending.is_empty() => match permit {
                    Ok(permit) => {
                        if let Some(event) = link.pending.pop_front() {
                            permit.send(event);
                        }
                        Ok(())
                    }
                    Err(_) => Err(End::Stop(CloseReason::Requested)),
                },
                () = events.closed() => Err(End::Stop(CloseReason::Requested)),
                () = sleep_until(link.next_beat) => self.beat(socket, link).await,
                () = at(link.deadline) => Err(End::Retry(DropReason::Silent)),
                () = at(link.login_at) => self.login(socket, link).await,
                () = shared.wake.notified() => {
                    flush = true;
                    Ok(())
                }
                () = at(link.budget()), if flush => Ok(()),
                message = socket.next(), if link.pending.is_empty() => match message {
                    Some(Ok(message)) => {
                        let was_online = link.online.is_some();
                        let result = self.receive(link, &mut inflater, message);
                        flush |= !was_online && link.online.is_some();
                        result
                    }
                    Some(Err(e)) => Err(Error::from(e).into()),
                    None => Err(End::Retry(DropReason::Network)),
                },
            };
            if let Err(end) = result {
                // What was already received is not lost.
                for event in link.pending.drain(..) {
                    if !self.emit(event).await {
                        return End::Stop(CloseReason::Requested);
                    }
                }
                return end;
            }
        }
    }

    // ---- Receiving ----

    fn receive(&mut self, link: &mut Link, inflater: &mut Inflater, message: Message) -> Result<(), End> {
        let wire_size = message.len();
        self.shared.received.fetch_add(wire_size as u64, Ordering::Relaxed);
        match message {
            Message::Text(text) => self.frame(link, text.as_bytes(), wire_size),
            Message::Binary(data) => match inflater.push(&data)? {
                Some(json) => self.frame(link, json, wire_size),
                None => Ok(()),
            },
            Message::Close(frame) => Err(self.refused(frame.map_or(1005, |f| f.code.into()))),
            _ => Ok(()),
        }
    }

    /// What a close code means for the next attempt.
    fn refused(&mut self, code: u16) -> End {
        tracing::debug!(code, "gateway closed the connection");
        match code {
            close::AUTHENTICATION_FAILED => {
                // The session of a token just replaced ended, before the new one was needed.
                let renewed = self.shared.outbox.lock().token.take().filter(|t| *t != self.token);
                let Some(token) = renewed else { return End::Stop(CloseReason::TokenRefused) };
                self.token = token;
                self.forget_session();
            }
            // Sharding, intents and versions: trying again would change nothing.
            4010..=4014 => return End::Stop(CloseReason::Incompatible(code)),
            4015 => return End::Stop(CloseReason::TooManySessions),
            close::NOT_AUTHENTICATED | close::INVALID_SEQ | close::SESSION_TIMED_OUT => self.forget_session(),
            _ => {}
        }
        End::Retry(DropReason::Closed(code))
    }

    fn frame(&mut self, link: &mut Link, json: &[u8], wire_size: usize) -> Result<(), End> {
        self.shared.frames.fetch_add(1, Ordering::Relaxed);
        self.shared.decompressed.fetch_add(json.len() as u64, Ordering::Relaxed);
        let frame: RawFrame = serde_json::from_slice(json).map_err(|_| End::Retry(DropReason::Protocol))?;
        if let Some(inspector) = watching(&self.inspector) {
            inspector.record(Record::Gateway {
                at: SystemTime::now(),
                direction: Direction::Received,
                opcode: frame.op,
                event: frame.t.as_deref().map(str::to_owned),
                sequence: frame.s,
                size: json.len(),
                wire_size,
                payload: frame.d.and_then(|d| redact(d.get().as_bytes())),
            });
        }
        if frame.s.is_some() {
            self.sequence = frame.s;
        }
        let now = Instant::now();
        let data = |default: Value| frame.d.and_then(|d| serde_json::from_str(d.get()).ok()).unwrap_or(default);
        match Opcode::from_code(frame.op) {
            Some(Opcode::Dispatch) => self.dispatch(link, frame.t.as_deref().unwrap_or_default(), &frame),
            Some(Opcode::Hello) => {
                let interval = data(Value::Null)["heartbeat_interval"].as_u64().unwrap_or(41_250);
                link.interval = Duration::from_millis(interval.clamp(100, 600_000));
                link.next_beat = now + link.interval.mul_f64(jitter());
                link.login_at = Some(now);
                link.greeted = true;
            }
            Some(Opcode::HeartbeatAck) => {
                if let Some(sent) = link.unanswered.take() {
                    let latency = (now - sent).as_micros().clamp(1, u128::from(u32::MAX));
                    self.shared.latency.store(latency as u32, Ordering::Relaxed);
                }
                if std::mem::take(&mut link.probing) {
                    link.next_beat = now + link.interval;
                }
            }
            Some(Opcode::Heartbeat) => {
                link.unanswered = None;
                link.next_beat = now;
            }
            Some(Opcode::Reconnect) => return Err(End::Retry(DropReason::Moved)),
            Some(Opcode::InvalidSession) => return self.invalid(link, data(false.into()) == true),
            _ => {}
        }
        Ok(())
    }

    fn invalid(&mut self, link: &mut Link, resumable: bool) -> Result<(), End> {
        let was_resuming = link.resuming;
        if !resumable {
            self.forget_session();
        }
        // Discord asks for a pause; for others a refused resume is routine.
        let pause = if self.official || !was_resuming { 1.0 + 4.0 * jitter() } else { 0.0 };
        if !was_resuming && !resumable && link.online.is_none() {
            // Refusing to identify is not something to insist on.
            return Err(End::Retry(DropReason::SessionRefused));
        }
        if link.online.take().is_some() {
            link.pending.push_back(GatewayEvent::Status(Status::Connecting));
        }
        link.login_at = Some(Instant::now() + Duration::from_secs_f64(pause));
        Ok(())
    }

    fn dispatch(&mut self, link: &mut Link, name: &str, frame: &RawFrame) {
        let mut event = match Event::parse(name, frame.d) {
            Ok(event) => event,
            Err(e) => {
                // One bad event is no reason to lose the connection. The message
                // of the error could quote private data.
                return tracing::warn!(event = name, line = e.line(), column = e.column(), "event not understood");
            }
        };
        match &mut event {
            Event::Ready(ready) => {
                let unread = ready.guilds.iter().filter(|g| g.is_none()).count();
                if unread > 0 {
                    tracing::warn!(unread, "guilds not understood");
                }
                let url = ready.resume_gateway_url.as_deref().and_then(|raw| self.resume_address(raw));
                *self.shared.session.lock() = Some(ready.session_id.clone());
                self.session = Some(Session { id: ready.session_id.clone(), url });
                // Taken out, so that it stays away from everything handling events.
                if let Some(token) = ready.auth_token.take().and_then(|t| Token::new(&t).ok())
                    && token != self.token
                {
                    self.token = token.clone();
                    link.pending.push_back(GatewayEvent::TokenRotated(token));
                }
                self.online(link, false);
            }
            Event::Resumed => self.online(link, true),
            _ => {}
        }
        link.pending.push_back(GatewayEvent::Event(event));
    }

    fn online(&mut self, link: &mut Link, resumed: bool) {
        link.online = Some(Instant::now());
        link.deadline = None;
        link.pending.push_back(GatewayEvent::Status(Status::Online { resumed }));
        // Sent again even after a resume: the last changes may have been lost on the way.
        let mut outbox = self.shared.outbox.lock();
        let guilds: Vec<_> = outbox.subscriptions.keys().copied().collect();
        outbox.subscriptions_changed.extend(guilds);
        // A new session was given the presence when identifying.
        outbox.presence_changed |= resumed && outbox.presence.is_some();
    }

    /// Given by the server, and about to receive the token.
    fn resume_address(&self, raw: &str) -> Option<Url> {
        let url = Url::parse(raw).ok()?;
        let allowed = url.scheme() == "wss" || (url.scheme() == "ws" && is_local(&url) && !is_encrypted(&self.gateway));
        allowed.then_some(url)
    }

    // ---- Sending ----

    async fn send(&self, socket: &mut Socket, link: &mut Link, op: Opcode, data: &impl Serialize) -> Result<(), End> {
        let frame = Frame { op: op as u8, d: data, s: None, t: None };
        let json = serde_json::to_string(&frame).map_err(|e| Error::decode("command", &e))?;
        let size = json.len();
        if let Some(inspector) = watching(&self.inspector) {
            let data = serde_json::to_vec(data).unwrap_or_default();
            inspector.record(Record::Gateway {
                at: SystemTime::now(),
                direction: Direction::Sent,
                opcode: op as u8,
                event: None,
                sequence: None,
                size,
                wire_size: size,
                payload: redact(&data),
            });
        }
        link.sent.push_back(Instant::now());
        self.shared.sent.fetch_add(size as u64, Ordering::Relaxed);
        match timeout(SEND_TIMEOUT, socket.send(Message::text(json))).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(Error::from(e).into()),
            Err(_) => Err(End::Retry(DropReason::Network)),
        }
    }

    async fn beat(&mut self, socket: &mut Socket, link: &mut Link) -> Result<(), End> {
        let stalled = std::mem::take(&mut link.stalled);
        if link.unanswered.is_some() && !stalled {
            return Err(End::Retry(DropReason::Silent));
        }
        let now = Instant::now();
        link.unanswered = Some(now);
        link.next_beat = now + if link.probing { PROBE_TIMEOUT } else { link.interval };
        self.send(socket, link, Opcode::Heartbeat, &self.sequence).await
    }

    async fn login(&mut self, socket: &mut Socket, link: &mut Link) -> Result<(), End> {
        link.login_at = None;
        link.deadline = Some(Instant::now() + HANDSHAKE_TIMEOUT);
        link.resuming = self.session.is_some();
        if let Some(token) = self.shared.outbox.lock().token.take() {
            self.token = token;
        }
        if let Some(session) = &self.session {
            let resume = json!({ "token": self.token.expose(), "session_id": session.id, "seq": self.sequence });
            return self.send(socket, link, Opcode::Resume, &resume).await;
        }
        let mut identify = json!({
            "token": self.token.expose(),
            "capabilities": CAPABILITIES,
            "properties": {
                "os": std::env::consts::OS,
                "browser": "TurboCord",
                "device": "",
                "client_version": env!("CARGO_PKG_VERSION"),
                "system_locale": self.locale.as_deref().unwrap_or("en-US"),
            },
            "compress": false,
            "client_state": { "guild_versions": {} },
        });
        let presence = {
            let mut outbox = self.shared.outbox.lock();
            outbox.presence_changed = false;
            outbox.streams.clear();
            outbox.guilds.clear();
            outbox.presence.as_ref().map(|p| p.to_value())
        };
        // "unknown" keeps the status of the account. Only Discord knows it.
        let unknown = || json!({ "status": "unknown", "since": 0, "activities": [], "afk": false });
        if let Some(presence) = presence.or_else(|| self.official.then(unknown)) {
            identify["presence"] = presence;
        }
        self.send(socket, link, Opcode::Identify, &identify).await
    }

    /// Sends what the application asked for. Returns whether something is left,
    /// waiting for the rate limit.
    async fn flush(&mut self, socket: &mut Socket, link: &mut Link) -> Result<bool, End> {
        {
            let mut outbox = self.shared.outbox.lock();
            if outbox.closed {
                return Err(End::Stop(CloseReason::Requested));
            }
            if std::mem::take(&mut outbox.poked) && link.online.is_some() {
                link.probing = true;
                link.unanswered = None;
                link.next_beat = Instant::now();
            }
        }
        while link.online.is_some() {
            if link.budget().is_some() {
                return Ok(true);
            }
            let Some((op, data)) = self.next_command() else { break };
            self.send(socket, link, op, &data).await?;
        }
        Ok(false)
    }

    fn next_command(&self) -> Option<(Opcode, Value)> {
        let mut outbox = self.shared.outbox.lock();
        // Before the rest: people wait for it.
        if let Some(voice) = outbox.voice.take() {
            return Some((Opcode::VoiceStateUpdate, json!(voice)));
        }
        if let Some(stream) = outbox.streams.pop_front() {
            return Some(stream);
        }
        if std::mem::take(&mut outbox.presence_changed)
            && let Some(presence) = &outbox.presence
        {
            return Some((Opcode::PresenceUpdate, presence.to_value()));
        }
        if !outbox.subscriptions_changed.is_empty() {
            let mut batch: BTreeMap<Snowflake, Value> = BTreeMap::new();
            let mut size = 0;
            while let Some(&guild) = outbox.subscriptions_changed.first() {
                let wanted = outbox.subscriptions.get(&guild);
                let value = json!(wanted.unwrap_or(&GuildSubscription::default()));
                size += value.to_string().len() + 32;
                if !batch.is_empty() && (size > MAX_PAYLOAD || !self.bulk_subscriptions) {
                    break;
                }
                outbox.subscriptions_changed.remove(&guild);
                batch.insert(guild, value);
            }
            if self.bulk_subscriptions {
                return Some((Opcode::GuildSubscriptionsBulk, json!({ "subscriptions": batch })));
            }
            return batch.pop_first().map(|(guild, mut value)| {
                value["guild_id"] = json!(guild);
                (Opcode::GuildSubscriptions, value)
            });
        }
        if let Some(asked) = outbox.guilds.pop_front() {
            return Some(asked);
        }
        outbox.members.pop_front().map(|request| (Opcode::RequestGuildMembers, json!(request)))
    }
}

impl Link {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            pending: VecDeque::new(),
            interval: HANDSHAKE_TIMEOUT,
            // Set by the first frame of the server.
            next_beat: now + 2 * HANDSHAKE_TIMEOUT,
            unanswered: None,
            stalled: false,
            probing: false,
            greeted: false,
            online: None,
            login_at: None,
            resuming: false,
            deadline: Some(now + HANDSHAKE_TIMEOUT),
            sent: VecDeque::new(),
        }
    }

    /// When a command may be sent, `None` meaning now.
    fn budget(&mut self) -> Option<Instant> {
        const MINUTE: Duration = Duration::from_secs(60);
        let now = Instant::now();
        while self.sent.front().is_some_and(|sent| *sent + MINUTE <= now) {
            self.sent.pop_front();
        }
        (self.sent.len() >= FRAMES_PER_MINUTE).then(|| self.sent[0] + MINUTE)
    }
}

async fn at(instant: Option<Instant>) {
    match instant {
        Some(instant) => sleep_until(instant).await,
        None => std::future::pending().await,
    }
}

/// Doubles up to a minute, spread so that clients do not all come back at once.
fn backoff(failures: u32) -> Duration {
    if failures == 0 {
        return Duration::from_secs_f64(jitter());
    }
    let full = Duration::from_secs(1 << failures.min(6)).min(MAX_BACKOFF);
    full.mul_f64(0.5 + 0.5 * jitter())
}
