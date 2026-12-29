//! The task that owns a connection: a state machine around a WebSocket and the way of the packets.
//!
//! The two are cut and repaired apart from one another: a WebSocket that is being resumed does not
//! stop the sound.

use super::{
    Frame, Options, Person, PersonState, Reason, Route, Shared, Shown, SoundFrame, Status, Target, VideoFormat,
    VideoFrame, VideoUse, VoiceEvent, Want,
    group::{Change, Group},
    link::{Link, LinkEvent},
    path::{self, Arrival, MAX_DATAGRAM, Path, Track},
    show::{NAMES, Show},
    tunnel::Way,
    watch::{Complete, Watch},
};
use crate::{Direction, Endpoints, Inspector, Record, inspect::watching, jitter};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    sync::{Arc, atomic::Ordering},
    time::{Duration, SystemTime},
};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until},
};
use tokio_tungstenite::tungstenite::Message;
use turbocord_model::{
    Snowflake,
    voice::{
        ClientMessage, Codec, DAVE_VERSION, DaveCommand, DaveEvent, Heartbeat, Identify, PrepareEpoch, ProtocolData,
        Ready, Resume, SelectProtocol, ServerMessage, SessionDescription, Speaking, SpeakingFlags, Stream, Transition,
        Wants, close,
    },
};
use turbocord_rtp::{
    AUDIO_CLOCK, H264, H264_REPAIR, Header, Kind, Mode, OPUS, Opener, Packet, RENEW_BELOW, Rtcp, SILENCE, Sealer,
    SessionKey, Side, discovery, h264, is_newer, rtcp,
};
use url::Url;

/// More than any channel holds. Those beyond are ignored.
const MAX_PEOPLE: usize = 4096;
/// SSRCs of one person: their voice, the sound of their screen, and one to change.
const MAX_SOURCES: usize = 3;
/// Datagrams read in a row before looking at the rest.
const BATCH: usize = 32;
/// Reports read in one packet: the largest one is about thousands of packets.
const MAX_REPORTS: usize = 8;
/// Between two messages about what we want to see, or about the size of what we show: a window
/// being resized changes both sixty times a second, and servers close on that.
const SAY_EVERY: Duration = Duration::from_millis(400);
/// A few at once are the usual beginning.
const SAY_AT_ONCE: u32 = 3;
/// Before the first measure.
const ROUND_TRIP: Duration = Duration::from_millis(80);

const DEFAULT_BEAT: Duration = Duration::from_millis(13_750);
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// For the server to say what comes next.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// A WebSocket lasting less than this counts as a failure.
const STABLE: Duration = Duration::from_secs(10);
const MAX_BACKOFF: Duration = Duration::from_secs(8);
/// Without a session yet, then with one.
const GIVE_UP: [Duration; 2] = [Duration::from_secs(30), Duration::from_secs(120)];
/// Questions about our address, further and further apart.
const DISCOVERIES: u32 = 5;
const FIRST_DISCOVERY: Duration = Duration::from_millis(200);
/// Of those questions, how many go without an answer before a tunnel is opened: 1.4 s.
const PATIENCE: u32 = 3;
/// For the search as a whole where there is a tunnel. Our server waits 20 s.
const FIND_WITHIN: Duration = Duration::from_secs(15);
/// Packets that do not come back for this long call for another session.
const NO_ANSWER: Duration = Duration::from_secs(30);

/// What someone sends counts as unreadable after this long, and this many frames.
const UNREADABLE: (Duration, u32) = (Duration::from_secs(1), 10);
/// A key takes less than three seconds to come, even when someone never answers.
const KEY_TIMEOUT: Duration = Duration::from_secs(10);
/// Between two repairs of the group, twice as long each time: anybody can send noise.
const FIRST_REPAIR: Duration = Duration::from_secs(10);
const LAST_REPAIR: Duration = Duration::from_secs(600);

/// How a connection ends for good.
type Outcome<T = ()> = Result<T, Reason>;

pub(super) struct Driver {
    shared: Arc<Shared>,
    events: mpsc::Sender<VoiceEvent>,
    frames: mpsc::Receiver<Frame>,
    pictures: mpsc::Receiver<Shown>,
    target: Target,
    options: Options,
    official: bool,

    /// Not received by the application yet. Nothing is read from the WebSocket meanwhile.
    pending: VecDeque<VoiceEvent>,
    /// Reading waited for the application: an answer may be there, only unread.
    stalled: bool,
    status: Status,
    people_shown: Vec<Person>,
    /// Something changed that `people_shown` does not say yet.
    people_changed: bool,

    phase: Phase,
    people: BTreeMap<Snowflake, Somebody>,
    /// Everybody the server announced, those who left included: the group may lag behind. Whoever
    /// is in it is shown anyway.
    announced: BTreeSet<Snowflake>,
    sources: HashMap<u32, Source>,
    line: Line,
    /// What of [`super::Asked`] the server does not know yet.
    speaking: Option<SpeakingFlags>,
    speaking_sent: bool,
    /// Some kind of sound was announced: ours is accepted.
    spoken: bool,
    wants: BTreeMap<Snowflake, Want>,
    /// `None` when the last ones may not have arrived.
    wants_sent: Option<Wants>,
    formats: Vec<VideoFormat>,
    /// The server knows what we show, or that we show nothing.
    shown_sent: bool,
    /// The last thing said was that we show something: pictures may leave.
    shown: bool,
    /// See [`SAY_EVERY`]: for each of the two, when all that was said will have been paid for.
    said: [Instant; 2],
    /// Something waits for its turn.
    say_later: Option<Instant>,
    show: Option<Show>,
    watch: Watch,

    next_repair: Instant,
    repair_gap: Duration,
    started: Instant,
    /// Smoothed, in units of the clock of sound.
    jitter: f64,
    /// Reused.
    clear: Vec<u8>,
    sealed: Vec<u8>,
}

/// How far the session is.
enum Phase {
    /// There is none.
    New,
    /// Looking for a path, and for our own address on it.
    Finding(Finding),
    /// The address was given. It can only be once: a cut here loses the session.
    Choosing {
        path: Box<Path>,
        mode: Mode,
        ours: bool,
    },
    Talking(Box<Call>),
}

struct Finding {
    path: Box<Path>,
    begun: Instant,
    mode: Mode,
    /// The server is one of ours, which counts its packets in its own half.
    ours: bool,
    prove: bool,
    asked: u32,
    next: Instant,
    /// The way that answered, and what to send once the WebSocket is there.
    found: Option<(Route, ProtocolData)>,
}

struct Call {
    path: Box<Path>,
    /// As in [`Finding`].
    ours: bool,
    sealer: Sealer,
    opener: Opener,
    /// `None` on a stage, where Discord may do without.
    group: Option<Group>,
    sequence: u16,
}

struct Somebody {
    /// Since when they have no key.
    keyless: Option<Instant>,
    trouble: Option<Trouble>,
}

/// Frames that cannot be read, since the last one that could.
struct Trouble {
    since: Instant,
    frames: u32,
    lasting: bool,
}

struct Source {
    user: Snowflake,
    flags: SpeakingFlags,
    track: Track,
}

/// The WebSocket, whether there is one or not.
struct Line {
    address: Url,
    link: Option<Link>,
    /// Identified or resumed.
    online: Option<Instant>,
    /// Without a WebSocket that works, since when, or `None`.
    down: Option<Instant>,
    failures: u32,
    retry: Instant,
    /// By when the server must have answered.
    deadline: Option<Instant>,
    /// The last sequence number received.
    sequence: Option<u32>,
    interval: Duration,
    next_beat: Option<Instant>,
    beats: u64,
    /// When the last heartbeat left, until it is acknowledged.
    unanswered: Option<Instant>,
    /// Something came since then: the answer is behind it.
    alive: bool,
    probing: bool,
    /// Something could not leave: nothing holds after that.
    stuck: bool,
    inspector: Option<Arc<dyn Inspector>>,
}

impl Line {
    fn record(&self, direction: Direction, op: u8, sequence: Option<u32>, size: usize) {
        if let Some(inspector) = watching(&self.inspector) {
            inspector.record(Record::Gateway {
                at: SystemTime::now(),
                direction,
                opcode: op,
                event: Some(operation(op).to_owned()),
                sequence: sequence.map(u64::from),
                size,
                wire_size: size,
                // Keys and tokens are everywhere in there: nothing is shown.
                payload: None,
            });
        }
    }

    fn send(&mut self, message: &ClientMessage) {
        if let Ok(json) = message.to_json() {
            self.leave(message.op(), json.len(), Message::text(json));
        }
    }

    fn send_dave(&mut self, command: &DaveCommand) {
        let bytes = command.to_bytes();
        self.leave(bytes.first().copied().unwrap_or_default(), bytes.len(), Message::binary(bytes));
    }

    fn leave(&mut self, op: u8, size: usize, message: Message) {
        if let Some(link) = &self.link {
            self.record(Direction::Sent, op, None, size);
            self.stuck |= !link.send(message);
        }
    }

    /// Counts a message of the server. `false` when it was already received: after a resume, some
    /// come twice.
    fn count(&mut self, sequence: Option<u32>) -> bool {
        let Some(sequence) = sequence else { return true };
        if self.sequence.is_some_and(|last| !is_newer(sequence as u16, last as u16)) {
            return false;
        }
        self.sequence = Some(sequence);
        true
    }

    fn seq_ack(&self) -> Option<i64> {
        Some(self.sequence.map_or(-1, i64::from))
    }

    fn beat(&mut self, now: Instant) {
        self.unanswered = Some(now);
        self.alive = false;
        self.beats += 1;
        self.next_beat = Some(now + if self.probing { PROBE_TIMEOUT } else { self.interval });
        self.send(&ClientMessage::Heartbeat(Heartbeat { t: self.beats, seq_ack: self.seq_ack() }));
    }
}

/// Names for the inspector.
const fn operation(op: u8) -> &'static str {
    match op {
        0 => "Voice: identify",
        1 => "Voice: select protocol",
        2 => "Voice: ready",
        3 => "Voice: heartbeat",
        4 => "Voice: session description",
        5 => "Voice: speaking",
        6 => "Voice: heartbeat ACK",
        7 => "Voice: resume",
        8 => "Voice: hello",
        9 => "Voice: resumed",
        11 => "Voice: clients connect",
        12 => "Voice: video",
        13 => "Voice: client disconnect",
        14 => "Voice: codecs",
        15 => "Voice: wants",
        21 => "Voice: prepare transition",
        22 => "Voice: execute transition",
        23 => "Voice: transition ready",
        24 => "Voice: prepare epoch",
        25 => "Voice: external sender",
        26 => "Voice: key package",
        27 => "Voice: proposals",
        28 => "Voice: commit and welcome",
        29 => "Voice: commit",
        30 => "Voice: welcome",
        31 => "Voice: invalid commit",
        _ => "Voice",
    }
}

/// What woke the task up.
enum Wake {
    Taken,
    Asked,
    Time,
    Link(LinkEvent),
    Frame(Frame),
    Picture(Shown),
    Path(Arrival),
}

impl Driver {
    pub fn new(
        endpoints: &Endpoints,
        address: Url,
        target: Target,
        options: Options,
        shared: Arc<Shared>,
        events: mpsc::Sender<VoiceEvent>,
        (frames, pictures): (mpsc::Receiver<Frame>, mpsc::Receiver<Shown>),
    ) -> Self {
        let now = Instant::now();
        let line = Line {
            address,
            link: None,
            online: None,
            down: Some(now),
            failures: 0,
            retry: now,
            deadline: None,
            sequence: None,
            interval: DEFAULT_BEAT,
            next_beat: None,
            beats: 0,
            unanswered: None,
            alive: false,
            probing: false,
            stuck: false,
            inspector: options.inspector.clone(),
        };
        let silent = options.video == VideoUse::None;
        Self {
            shared,
            events,
            frames,
            pictures,
            target,
            options,
            official: endpoints.quirks.official,
            pending: VecDeque::from([VoiceEvent::Status(Status::Connecting)]),
            stalled: false,
            status: Status::Connecting,
            people_shown: Vec::new(),
            people_changed: false,
            phase: Phase::New,
            people: BTreeMap::new(),
            announced: BTreeSet::new(),
            sources: HashMap::new(),
            line,
            speaking: None,
            speaking_sent: false,
            spoken: false,
            wants: BTreeMap::new(),
            // Everything is sent by default, which is said again where there may be video.
            wants_sent: silent.then(|| everything(None)),
            formats: Vec::new(),
            shown_sent: false,
            shown: false,
            said: [now; 2],
            say_later: None,
            show: None,
            watch: Watch::new(now.into_std()),
            next_repair: now,
            repair_gap: FIRST_REPAIR,
            started: now,
            jitter: 0.,
            clear: Vec::new(),
            sealed: Vec::new(),
        }
    }

    pub async fn run(mut self) {
        let reason = match self.exchange().await {
            Ok(()) => Reason::Requested,
            Err(reason) => reason,
        };
        tracing::debug!(?reason, "voice connection over");
        self.shared.sending.store(false, Ordering::Relaxed);
        self.shared.showing.store(0, Ordering::Relaxed);
        if let Some(link) = self.line.link.take() {
            link.leave();
        }
        // The keys go now, whatever the application does with the last events.
        self.phase = Phase::New;
        for event in self.pending.drain(..).chain([VoiceEvent::Closed(reason)]) {
            if self.events.send(event).await.is_err() {
                return;
            }
        }
    }

    /// Runs until the application leaves, or until there is a reason to stop.
    async fn exchange(&mut self) -> Outcome {
        let mut buffer = [0; MAX_DATAGRAM];
        let events = self.events.clone();
        let shared = self.shared.clone();
        loop {
            if self.line.stuck {
                self.cut(None)?;
            }
            self.show();
            self.stalled |= !self.pending.is_empty() && events.capacity() == 0;
            let deadline = self.deadline();
            let path = match &mut self.phase {
                Phase::New => None,
                Phase::Finding(Finding { path, .. }) | Phase::Choosing { path, .. } => Some(path),
                Phase::Talking(call) => Some(&mut call.path),
            };
            let wake = tokio::select! {
                biased;
                permit = events.reserve(), if !self.pending.is_empty() => match permit {
                    Ok(permit) => {
                        if let Some(event) = self.pending.pop_front() {
                            permit.send(event);
                        }
                        Wake::Taken
                    }
                    Err(_) => return Ok(()),
                },
                () = events.closed() => return Ok(()),
                () = shared.wake.notified() => Wake::Asked,
                () = sleep_until(deadline) => Wake::Time,
                event = next(&mut self.line.link), if self.pending.is_empty() => Wake::Link(event),
                Some(frame) = self.frames.recv() => Wake::Frame(frame),
                Some(picture) = self.pictures.recv() => Wake::Picture(picture),
                arrival = receive(path, &mut buffer) => Wake::Path(arrival),
            };
            match wake {
                Wake::Taken => {}
                Wake::Asked => {
                    if self.asked() {
                        return Ok(());
                    }
                }
                Wake::Time => self.tick().await?,
                Wake::Link(event) => self.link_event(event).await?,
                Wake::Frame(frame) => self.send_sound(frame).await?,
                Wake::Picture(picture) => self.add_picture(&picture),
                Wake::Path(arrival) => {
                    self.arrival(arrival, &mut buffer).await?;
                    // Those that came with it, without going round for each.
                    for _ in 1..BATCH {
                        let Phase::Talking(call) = &mut self.phase else { break };
                        let Some(arrival) = call.path.receive_now(&mut buffer) else { break };
                        self.arrival(arrival, &mut buffer).await?;
                    }
                }
            }
            self.videos().await?;
        }
    }

    // ---- Time ----

    fn deadline(&self) -> Instant {
        let line = &self.line;
        let mut next = Instant::now() + Duration::from_secs(3600);
        let mut at = |instant: Option<Instant>| next = next.min(instant.unwrap_or(next));
        at(line.next_beat);
        at(line.deadline);
        if line.link.is_none() {
            at(Some(line.retry));
        }
        match &self.phase {
            Phase::Finding(finding) if finding.found.is_none() => at(Some(finding.next)),
            Phase::Talking(call) => {
                at(Some(call.path.deadline()));
                at(self.people.values().filter_map(|p| p.keyless).min().map(|since| since + KEY_TIMEOUT));
                at(self.say_later);
                at(self.watch.deadline().map(Instant::from_std));
                at(self.show.as_ref().and_then(Show::deadline).map(Instant::from_std));
            }
            _ => {}
        }
        next
    }

    async fn tick(&mut self) -> Outcome {
        let now = Instant::now();
        if self.line.deadline.is_some_and(|deadline| deadline <= now) {
            tracing::debug!("the voice server does not go on");
            self.cut(None)?;
        }
        if self.line.link.is_none() && self.line.retry <= now {
            let had_session = !matches!(self.phase, Phase::New);
            if self.line.down.is_some_and(|since| now - since > GIVE_UP[usize::from(had_session)]) {
                return Err(Reason::Unreachable);
            }
            self.line.link = Some(Link::open(self.line.address.clone()));
        }
        if self.line.next_beat.is_some_and(|at| at <= now) {
            let stalled = std::mem::take(&mut self.stalled);
            if self.line.unanswered.is_some() && !self.line.alive && !stalled {
                self.cut(None)?;
            } else {
                self.line.beat(now);
            }
        }
        match &mut self.phase {
            Phase::Finding(finding) if finding.found.is_none() && finding.next <= now => {
                let other_way = finding.path.has_tunnel();
                if if other_way { now - finding.begun >= FIND_WITHIN } else { finding.asked == DISCOVERIES } {
                    return Err(Reason::NoRoute);
                }
                if other_way && (finding.asked >= PATIENCE || !finding.path.has_udp()) {
                    finding.path.open_tunnel(now);
                }
                finding.next = now + FIRST_DISCOVERY * 2u32.pow(finding.asked.min(if other_way { 3 } else { 4 }));
                finding.asked += 1;
                finding.path.discover(Route::Udp, finding.prove).await;
            }
            Phase::Talking(call) if call.path.deadline() <= now => {
                let report = if call.ours && call.path.is_lost() { call.report() } else { None };
                call.path.tick(now, report.as_deref()).await;
                // Without a WebSocket either, it is for the WebSocket to say when it is over.
                let silent = call.path.silent_since().is_some_and(|since| now - since > NO_ANSWER);
                if silent && self.line.online.is_some() {
                    return Err(Reason::SessionLost);
                }
            }
            _ => {}
        }
        if self.say_later.is_some_and(|at| at <= now) {
            self.announce();
        }
        let talking = matches!(self.phase, Phase::Talking(_));
        let mut late = false;
        for person in self.people.values_mut().filter(|_| talking) {
            if person.keyless.is_some_and(|since| since + KEY_TIMEOUT <= now) {
                person.keyless = None;
                person.trouble = Some(Trouble { since: now, frames: 0, lasting: true });
                late = true;
            }
        }
        self.people_changed |= late;
        // It is us who have none: what lets the others add us may have been lost in a cut.
        if late && self.group().is_some_and(|group| !group.is_ready()) && self.may_repair(now) {
            self.restart();
        }
        Ok(())
    }

    // ---- What the application asks ----

    /// Whether to leave.
    fn asked(&mut self) -> bool {
        let now = std::time::Instant::now();
        let (speaking, wants, formats, broken, dropped, poked) = {
            let mut asked = self.shared.asked.lock();
            if asked.closed {
                return true;
            }
            let wants = std::mem::take(&mut asked.wants_changed).then(|| asked.wants.clone());
            (
                asked.speaking,
                wants,
                (asked.formats != self.formats).then(|| asked.formats.clone()),
                std::mem::take(&mut asked.broken),
                std::mem::take(&mut asked.dropped),
                std::mem::take(&mut asked.poked),
            )
        };
        if speaking != self.speaking {
            self.speaking = speaking;
            self.speaking_sent = false;
        }
        if let Some(wants) = wants {
            // What was not sent on purpose is not a loss.
            for source in self.sources.values_mut() {
                source.track.pause();
            }
            self.wants = wants;
            for user in self.people.keys() {
                self.watch.want(*user, wants_video(&self.wants, *user), now);
            }
        }
        broken.into_iter().for_each(|user| self.watch.broken(user, now));
        if let Some(formats) = formats {
            self.formats = formats;
            self.shown_sent = false;
            if let Some(show) = &mut self.show {
                show.publish(&self.formats);
            }
        }
        if let Some(show) = &mut self.show {
            (0..dropped.len()).filter(|layer| dropped[*layer]).for_each(|layer| show.failed(layer));
        }
        if poked {
            let now = Instant::now();
            if self.line.link.is_none() {
                self.line.retry = now;
            } else if self.line.online.is_some() {
                self.line.probing = true;
                self.line.unanswered = None;
                self.line.next_beat = Some(now);
            }
            if let Phase::Talking(call) = &mut self.phase {
                call.path.doubt();
            }
        }
        self.announce();
        false
    }

    /// Tells the server what it does not know yet about us.
    fn announce(&mut self) {
        let Phase::Talking(call) = &self.phase else { return };
        if self.line.online.is_none() {
            return;
        }
        if let (false, Some(flags)) = (self.speaking_sent, self.speaking) {
            let speaking = Speaking { speaking: flags, ssrc: call.path.ssrc, user_id: None, delay: Some(0) };
            self.line.send(&ClientMessage::Speaking(speaking));
            self.speaking_sent = true;
            self.spoken = true;
        }
        self.say_later = None;
        let now = Instant::now();
        let mut may_say = |which: usize| {
            let turn = self.said[which].max(now) - now;
            let wait = turn.saturating_sub(SAY_EVERY * (SAY_AT_ONCE - 1));
            if wait.is_zero() {
                self.said[which] = now + turn + SAY_EVERY;
                return true;
            }
            let at = now + wait;
            self.say_later = Some(self.say_later.map_or(at, |other| other.min(at)));
            false
        };
        // Even with nothing to show, and before anything is received (U).
        if !self.shown_sent && self.options.video != VideoUse::None && may_say(0) {
            let video = self.show.as_ref().map_or_else(Default::default, |show| show.announcement(call.path.ssrc));
            self.shown = video.video_ssrc != 0;
            self.line.send(&ClientMessage::Video(video));
            self.shown_sent = true;
        }
        let unwanted = |source: &Source| self.wants.get(&source.user).is_some_and(|want| !want.sound);
        let mut wants = everything((self.options.video != VideoUse::None && call.ours).then_some(0));
        let silent = self.sources.iter().filter(|(_, source)| unwanted(source)).map(|(ssrc, _)| (*ssrc, 0));
        wants.streams = silent.take(Wants::MAX / 2).collect();
        for (ssrc, user) in self.watch.ssrcs().take(Wants::MAX / 2) {
            let want = self.wants.get(&user).copied().unwrap_or_default();
            wants.streams.insert(ssrc, want.video.min(100));
            if want.video > 0 && want.pixels > 0 {
                wants.pixels.insert(ssrc, want.pixels);
            }
        }
        if self.wants_sent.as_ref() != Some(&wants) && (self.options.video == VideoUse::None || may_say(1)) {
            self.line.send(&ClientMessage::Wants(wants.clone()));
            self.wants_sent = Some(wants);
        }
    }

    // ---- The WebSocket ----

    /// The connection is gone. Decides whether to make another one, and when.
    fn cut(&mut self, code: Option<u16>) -> Outcome {
        match code {
            Some(close::SESSION_INVALID | close::SESSION_TIMED_OUT) => return Err(Reason::SessionLost),
            // An attempt before may have made a session, whose answer was lost: the token has served.
            Some(close::AUTHENTICATION_FAILED) if self.line.failures > 0 => return Err(Reason::SessionLost),
            Some(close::DISCONNECTED) => return Err(Reason::Disconnected),
            Some(close::CALL_ENDED) => return Err(Reason::Ended),
            Some(
                code @ (close::AUTHENTICATION_FAILED
                | close::SERVER_NOT_FOUND
                | close::UNKNOWN_PROTOCOL
                | close::UNKNOWN_MODE
                | close::ENCRYPTION_REQUIRED
                | close::BAD_REQUEST
                | close::RATE_LIMITED),
            ) => return Err(Reason::Refused(code)),
            _ => {}
        }
        if matches!(self.phase, Phase::Choosing { .. }) {
            return Err(Reason::SessionLost);
        }
        let now = Instant::now();
        let line = &mut self.line;
        if line.online.take().is_some_and(|since| now - since > STABLE) {
            line.failures = 0;
        }
        tracing::debug!(code, failures = line.failures, "voice connection cut");
        line.link = None;
        line.deadline = None;
        line.next_beat = None;
        line.unanswered = None;
        line.probing = false;
        line.stuck = false;
        line.down.get_or_insert(now);
        line.retry = now + backoff(line.failures);
        line.failures = line.failures.saturating_add(1);
        Ok(())
    }

    async fn link_event(&mut self, event: LinkEvent) -> Outcome {
        match event {
            LinkEvent::Open => {
                self.line.deadline = Some(Instant::now() + HANDSHAKE_TIMEOUT);
                let access = &self.target.access;
                let hello = if matches!(self.phase, Phase::New) {
                    self.line.sequence = None;
                    ClientMessage::Identify(Identify {
                        server_id: self.target.server,
                        user_id: access.user,
                        session_id: access.session.clone(),
                        token: access.token.clone(),
                        max_dave_protocol_version: DAVE_VERSION,
                        video: self.options.video != VideoUse::None,
                        streams: offered(self.options.video),
                        ..Default::default()
                    })
                } else {
                    ClientMessage::Resume(Resume {
                        server_id: self.target.server,
                        channel_id: None,
                        session_id: access.session.clone(),
                        token: access.token.clone(),
                        seq_ack: self.line.seq_ack(),
                    })
                };
                self.line.send(&hello);
                Ok(())
            }
            LinkEvent::Closed(code) => self.cut(code),
            LinkEvent::Message(message) => {
                self.line.alive = true;
                match message {
                    Message::Text(text) => self.json(&text).await,
                    Message::Binary(bytes) => self.dave(&bytes),
                    _ => Ok(()),
                }
            }
        }
    }

    async fn json(&mut self, text: &str) -> Outcome {
        let (message, sequence) = match ServerMessage::parse(text) {
            Ok(read) => read,
            Err(error) => {
                // The message of the error could quote a key.
                tracing::debug!(line = error.line(), column = error.column(), "voice message not understood");
                #[derive(serde::Deserialize)]
                struct Operation {
                    op: u8,
                }
                let op = serde_json::from_str(text).ok().map(|Operation { op }| op);
                // Nothing goes on without the two messages that open a session.
                return match (&self.phase, op) {
                    (Phase::New, Some(2)) | (Phase::Choosing { .. }, Some(4)) => Err(Reason::Incompatible),
                    _ => Ok(()),
                };
            }
        };
        self.line.record(Direction::Received, message.op(), sequence, text.len());
        if !self.line.count(sequence) {
            return Ok(());
        }
        let now = Instant::now();
        match message {
            ServerMessage::Hello(hello) => {
                let interval = match hello.heartbeat_interval {
                    0 => DEFAULT_BEAT,
                    given => Duration::from_millis(u64::from(given).clamp(250, 60_000)),
                };
                self.line.interval = interval;
                self.line.next_beat = Some(now + interval.mul_f64(jitter()));
            }
            ServerMessage::HeartbeatAck(_) => {
                let sent = self.line.unanswered.take();
                // Next best thing, for a server that does not answer pings.
                if let (Phase::Talking(call), Some(sent)) = (&self.phase, sent)
                    && !call.path.answers()
                {
                    self.shared.measures.lock().latency = Some(now - sent);
                }
                if std::mem::take(&mut self.line.probing) {
                    self.line.next_beat = Some(now + self.line.interval);
                }
            }
            ServerMessage::HeartbeatNow(_) => self.line.beat(now),
            ServerMessage::Ready(ready) if matches!(self.phase, Phase::New) => self.ready(&ready).await?,
            ServerMessage::Resumed(_) if !matches!(self.phase, Phase::New) => {
                self.online();
                self.line.deadline = None;
                // The last changes may have been lost on the way.
                self.speaking_sent = false;
                self.wants_sent = self.wants_sent.take().filter(|wants| *wants == everything(None));
                self.shown_sent = false;
                self.select();
                if let Phase::Talking(call) = &mut self.phase {
                    call.path.doubt();
                }
            }
            ServerMessage::SessionDescription(session) => self.describe(session)?,
            ServerMessage::Speaking(speaking) => self.speaks(&speaking),
            ServerMessage::ClientsConnect(connected) => {
                for user in connected.user_ids {
                    if user != self.target.access.user && self.people.len() < MAX_PEOPLE {
                        self.people.entry(user).or_insert(Somebody { keyless: Some(now), trouble: None });
                        if self.announced.len() >= 2 * MAX_PEOPLE {
                            self.announced = self.people.keys().copied().collect();
                        }
                        self.announced.insert(user);
                        self.people_changed = true;
                    }
                }
            }
            ServerMessage::ClientDisconnect(gone) => {
                self.people.remove(&gone.user_id);
                self.watch.forget(gone.user_id);
                self.sources.retain(|_, source| source.user != gone.user_id);
                self.people_changed = true;
            }
            ServerMessage::PrepareTransition(prepare) => match prepare.protocol_version {
                DAVE_VERSION if !self.is_plain() => {
                    if let Some(group) = self.group() {
                        let change = group.prepare(prepare.transition_id);
                        self.changed(change);
                    }
                }
                version => return Err(self.other_version(version)),
            },
            ServerMessage::ExecuteTransition(Transition { transition_id }) => {
                if self.group().is_some_and(|group| group.execute(transition_id)) {
                    self.renewed();
                }
            }
            ServerMessage::PrepareEpoch(PrepareEpoch { protocol_version, epoch, .. }) => {
                if protocol_version != DAVE_VERSION || self.is_plain() {
                    return Err(self.other_version(protocol_version));
                }
                if epoch == 1 {
                    self.restart();
                }
            }
            ServerMessage::Video(video) if self.receives_video() => {
                let user = video.user_id.filter(|user| *user != self.target.access.user);
                if let Some(user) = user.filter(|user| self.people.contains_key(user)) {
                    self.watch.announce(user, &video, wants_video(&self.wants, user), now.into_std());
                    self.people_changed = true;
                }
            }
            ServerMessage::Wants(wants) => {
                if let Some(show) = &mut self.show {
                    show.want(&wants);
                }
            }
            // Out of place, or about codecs: ours is always the same.
            _ => {}
        }
        // Someone may have come back with what we do not want of them.
        self.announce();
        Ok(())
    }

    fn online(&mut self) {
        self.line.online = Some(Instant::now());
        self.line.down = None;
    }

    /// The server gave an SSRC, and tells where packets go.
    async fn ready(&mut self, ready: &Ready) -> Outcome {
        self.online();
        // For what is found meanwhile, the search has its own limit.
        self.line.deadline = None;
        let Some(mode) = Mode::choose(&ready.modes) else { return Err(Reason::Incompatible) };
        let Some(server) = path::server(&ready.ip, ready.port, self.official).filter(|_| ready.ssrc != 0) else {
            return Err(Reason::Incompatible);
        };
        if matches!(self.options.video, VideoUse::Camera | VideoUse::Screen) {
            let screen = self.options.video == VideoUse::Screen;
            self.show = Show::new(&ready.streams, screen, std::time::Instant::now());
            match &mut self.show {
                Some(show) => show.publish(&self.formats),
                None => tracing::debug!("the voice server takes no video from us"),
            }
        }
        let extras = ready.turbocord.as_ref().filter(|_| !self.official);
        let token = extras.and_then(|extras| extras.tunnel_token.clone());
        let way = token.and_then(|token| Way::beside(&self.line.address, token));
        let path = Path::open(server, ready.ssrc, self.options.udp, way).await.map_err(|error| {
            tracing::debug!(%error, "no way to the voice server");
            Reason::NoRoute
        })?;
        self.phase = Phase::Finding(Finding {
            path: Box::new(path),
            begun: Instant::now(),
            mode,
            ours: extras.is_some(),
            prove: extras.is_some_and(|extras| extras.proof),
            asked: 0,
            next: Instant::now(),
            found: None,
        });
        Ok(())
    }

    /// Tells our address, once it is known and there is someone to tell.
    fn select(&mut self) {
        let ready = matches!(&self.phase, Phase::Finding(finding) if finding.found.is_some());
        if !ready || self.line.online.is_none() {
            return;
        }
        let Phase::Finding(mut finding) = std::mem::replace(&mut self.phase, Phase::New) else { return };
        let (route, data) = finding.found.unwrap_or((Route::Udp, ProtocolData::default()));
        finding.path.choose(route, Instant::now());
        let codecs = match self.options.video {
            VideoUse::None => Vec::new(),
            _ => Codec::ours(OPUS, H264, H264_REPAIR),
        };
        let select = SelectProtocol { protocol: "udp".into(), data, codecs };
        self.line.send(&ClientMessage::SelectProtocol(select));
        self.line.deadline = Some(Instant::now() + HANDSHAKE_TIMEOUT);
        self.phase = Phase::Choosing { path: finding.path, mode: finding.mode, ours: finding.ours };
    }

    fn describe(&mut self, session: SessionDescription) -> Outcome {
        // Another key for the same session would let counters serve twice.
        if !matches!(self.phase, Phase::Choosing { .. }) {
            return Ok(());
        }
        let Phase::Choosing { path, mode, ours } = std::mem::replace(&mut self.phase, Phase::New) else {
            return Ok(());
        };
        let Some(secret) = session.secret_key.filter(|_| session.mode == mode.name()) else {
            tracing::debug!("the voice server gave no usable key");
            return Err(Reason::Incompatible);
        };
        let group = match session.dave_protocol_version {
            DAVE_VERSION => Some(Group::new(self.target.access.user.0, self.target.group).ok_or(Reason::Incompatible)?),
            0 if self.may_be_plain() => None,
            0 => return Err(Reason::Unencrypted),
            _ => return Err(Reason::Incompatible),
        };
        let key = SessionKey::new(mode, &secret.0);
        self.line.deadline = None;
        self.phase = Phase::Talking(Box::new(Call {
            path,
            ours,
            sealer: Sealer::new(key.clone(), Side::Client),
            // How Discord counts is not known.
            opener: Opener::new(key, ours.then_some(Side::Server)),
            group,
            sequence: (jitter() * 65_536.) as u16,
        }));
        self.people_changed = true;
        if let Some(package) = self.group().and_then(Group::key_package) {
            self.line.send_dave(&package);
        }
        Ok(())
    }

    fn may_be_plain(&self) -> bool {
        self.official && self.target.stage
    }

    fn is_plain(&self) -> bool {
        matches!(&self.phase, Phase::Talking(call) if call.group.is_none())
    }

    /// What to do when the call changes to another version of the encryption. Where it can be
    /// without any, a new session is simpler than going from one to the other.
    fn other_version(&self, version: u16) -> Reason {
        match version {
            0 | DAVE_VERSION if self.may_be_plain() => Reason::SessionLost,
            0 => Reason::Unencrypted,
            _ => Reason::Incompatible,
        }
    }

    fn speaks(&mut self, speaking: &Speaking) {
        let Some(user) = speaking.user_id.filter(|user| *user != self.target.access.user) else { return };
        let ours = matches!(&self.phase, Phase::Talking(call) if call.path.ssrc == speaking.ssrc);
        if ours || speaking.ssrc == 0 {
            return;
        }
        let flags = speaking.speaking;
        match self.sources.get_mut(&speaking.ssrc) {
            Some(source) if source.user == user => {
                if source.flags == flags {
                    return;
                }
                source.flags = flags;
            }
            _ => {
                let theirs = self.sources.iter().filter(|(_, source)| source.user == user).map(|(ssrc, _)| *ssrc);
                let theirs: Vec<u32> = theirs.collect();
                if theirs.len() >= MAX_SOURCES {
                    self.sources.retain(|_, source| source.user != user);
                } else if self.sources.len() >= MAX_PEOPLE {
                    return;
                }
                self.sources.insert(speaking.ssrc, Source { user, flags, track: Track::default() });
            }
        }
        self.pending.push_back(VoiceEvent::Speaking { user, flags });
    }

    // ---- Encryption ----

    fn group(&mut self) -> Option<&mut Group> {
        match &mut self.phase {
            Phase::Talking(call) => call.group.as_mut(),
            _ => None,
        }
    }

    fn dave(&mut self, bytes: &[u8]) -> Outcome {
        let Some((sequence, event)) = DaveEvent::read(bytes) else { return Ok(()) };
        // The same count as the others, on two bytes.
        let sequence = match self.line.sequence {
            Some(last) if last > 0xFFFF => last.wrapping_add(u32::from(sequence.wrapping_sub(last as u16))),
            _ => sequence.into(),
        };
        let op = bytes.get(2).copied().unwrap_or_default();
        self.line.record(Direction::Received, op, Some(sequence), bytes.len());
        if !self.line.count(Some(sequence)) {
            return Ok(());
        }
        let mut known: Vec<u64> = Vec::new();
        if matches!(event, DaveEvent::Proposals { .. } | DaveEvent::Welcome { .. }) {
            known.extend(self.announced.iter().map(|user| user.0));
            known.push(self.target.access.user.0);
        }
        let Some(group) = self.group() else { return Ok(()) };
        let change = match event {
            DaveEvent::ExternalSender(content) => {
                group.external_sender(content);
                return Ok(());
            }
            DaveEvent::Proposals { revoke, list } => {
                match group.proposals(revoke, list, &known) {
                    Ok(Some(commit)) => self.line.send_dave(&commit),
                    Ok(None) => {}
                    Err(()) => return Err(Reason::SessionLost),
                }
                return Ok(());
            }
            DaveEvent::Commit { transition, commit } => group.commit(transition, commit),
            DaveEvent::Welcome { transition, welcome } => group.welcome(transition, welcome, &known),
            DaveEvent::Unknown(_) => return Ok(()),
        };
        self.changed(change);
        Ok(())
    }

    fn changed(&mut self, change: Change) {
        match change {
            Change::Ignored => {}
            Change::Done => self.renewed(),
            Change::Prepared(transition_id) => {
                self.line.send(&ClientMessage::TransitionReady(Transition { transition_id }));
            }
            Change::Refused(transition) => self.report(transition),
        }
    }

    /// Tells the server that we cannot follow the group, to be added again.
    fn report(&mut self, transition_id: u16) {
        self.line.send(&ClientMessage::InvalidCommit(Transition { transition_id }));
        self.restart();
    }

    fn restart(&mut self) {
        if let Some(package) = self.group().and_then(Group::restart) {
            self.line.send_dave(&package);
        }
    }

    /// Other keys are in use.
    fn renewed(&mut self) {
        let Phase::Talking(call) = &self.phase else { return };
        let Some(group) = &call.group else { return };
        let code = group.code();
        self.people_changed = true;
        // Whoever could not be read deserves another try.
        self.people.values_mut().for_each(|person| person.trouble = None);
        // One that was not taken yet is no longer true.
        self.pending.retain(|event| !matches!(event, VoiceEvent::Code(_)));
        self.pending.push_back(VoiceEvent::Code(code));
    }

    // ---- Packets ----

    async fn send_sound(&mut self, frame: Frame) -> Outcome {
        let Phase::Talking(call) = &mut self.phase else { return Ok(()) };
        if !self.spoken {
            return Ok(());
        }
        let payload = match &mut call.group {
            Some(group) => {
                if !group.encrypt(&frame.opus, &mut self.clear) {
                    return Ok(());
                }
                self.clear.as_slice()
            }
            None => &frame.opus,
        };
        let header = Header {
            marker: false,
            payload_type: OPUS,
            sequence: call.sequence,
            timestamp: frame.timestamp,
            ssrc: call.path.ssrc,
        };
        call.sequence = call.sequence.wrapping_add(1);
        self.sealed.clear();
        let packet = Packet { header, payload, ..Default::default() };
        if call.sealer.left() < RENEW_BELOW || call.sealer.append(&mut self.sealed, |out| packet.write(out)).is_err() {
            return Err(Reason::SessionLost);
        }
        if call.path.send(&self.sealed).await {
            let mut measures = self.shared.measures.lock();
            measures.packets_sent += 1;
            measures.bytes_sent += self.sealed.len() as u64;
        }
        Ok(())
    }

    /// Whether any video of the others may come.
    fn receives_video(&self) -> bool {
        matches!(self.options.video, VideoUse::Watch | VideoUse::Camera)
    }

    /// Encrypts a picture of ours, to leave when the network can take it.
    fn add_picture(&mut self, picture: &Shown) {
        let (Phase::Talking(call), Some(show)) = (&mut self.phase, &mut self.show) else { return };
        if !show.takes(picture.layer, picture.keyframe, std::time::Instant::now()) {
            return;
        }
        let data = match &mut call.group {
            Some(group) => {
                if !group.encrypt_picture(&picture.data, &mut self.clear) {
                    return show.failed(picture.layer);
                }
                self.clear.as_slice()
            }
            None => &picture.data,
        };
        let packets = h264::split(data, h264::MAX_PAYLOAD);
        if packets.is_empty() {
            return show.failed(picture.layer);
        }
        show.add(picture.layer, picture.timestamp, packets, picture.keyframe);
    }

    /// What is due about videos: our packets, our requests, what to tell the application.
    async fn videos(&mut self) -> Outcome {
        if self.options.video == VideoUse::None {
            return Ok(());
        }
        let Phase::Talking(call) = &mut self.phase else { return Ok(()) };
        let now = std::time::Instant::now();
        let mut sent = (0, 0);
        let mut reports = Vec::new();
        if let Some(show) = &mut self.show {
            show.set_tunneled(call.path.route() == Route::Tunnel);
            reports = show.tick(now);
            while show.next(now, &mut self.clear) {
                self.sealed.clear();
                let packet = &self.clear;
                if call.sealer.left() < RENEW_BELOW
                    || call.sealer.append(&mut self.sealed, |out| out.extend(packet)).is_err()
                {
                    return Err(Reason::SessionLost);
                }
                if call.path.send(&self.sealed).await {
                    sent = (sent.0 + 1, sent.1 + self.sealed.len() as u64);
                }
            }
            for event in show.events(now) {
                // Only the last rate matters, and the last qualities wanted.
                self.pending.retain(|waiting| {
                    !matches!(
                        (waiting, &event),
                        (VoiceEvent::Bitrate(_), VoiceEvent::Bitrate(_))
                            | (VoiceEvent::Wanted(_), VoiceEvent::Wanted(_))
                    ) && *waiting != event
                });
                self.pending.push_back(event);
            }
        }
        let round_trip = self.shared.measures.lock().latency.unwrap_or(ROUND_TRIP);
        let mut lost = Vec::new();
        reports.extend(self.watch.tick(call.path.ssrc, round_trip, now, &mut lost));
        for report in reports {
            self.sealed.clear();
            if call.sealer.left() >= RENEW_BELOW
                && call.sealer.append(&mut self.sealed, |out| report.write(out)).is_ok()
            {
                call.path.send(&self.sealed).await;
            }
        }
        if sent.0 > 0 {
            let mut measures = self.shared.measures.lock();
            measures.packets_sent += sent.0;
            measures.bytes_sent += sent.1;
        }
        lost.into_iter().for_each(|ssrc| self.give_pictures(ssrc));
        Ok(())
    }

    /// Gives the application the pictures of a video that are ready.
    fn give_pictures(&mut self, ssrc: u32) {
        let now = std::time::Instant::now();
        while let Some(Complete { user, timestamp, data }) = self.watch.take(ssrc, now) {
            let Phase::Talking(call) = &mut self.phase else { return };
            let clear = match &mut call.group {
                Some(group) => group.decrypt_picture(user.0, &data, &mut self.clear),
                None => Some(data.as_slice()),
            };
            let Some(data) = clear.filter(|data| data.len() <= super::MAX_PICTURE) else {
                self.watch.broken(user, now);
                return self.unreadable(user, Instant::now());
            };
            let keyframe = h264::is_whole(data);
            self.options.receiver.video(VideoFrame { user, timestamp, keyframe, data });
            if let Some(person) = self.people.get_mut(&user) {
                self.people_changed |= person.trouble.take().is_some_and(|trouble| trouble.lasting);
            }
        }
    }

    async fn arrival(&mut self, arrival: Arrival, buffer: &mut [u8]) -> Outcome {
        match arrival {
            Arrival::Datagram(length, by) => self.datagram(&mut buffer[..length], by).await,
            Arrival::Tunnel => {
                if let Phase::Finding(finding) = &self.phase
                    && finding.path.tunnel_is_open()
                {
                    // There is no address to learn, but the answer shows that it works.
                    finding.path.discover(Route::Tunnel, false).await;
                }
                Ok(())
            }
        }
    }

    async fn datagram(&mut self, datagram: &mut [u8], by: Route) -> Outcome {
        let now = Instant::now();
        let kind = Kind::of(datagram);
        match &mut self.phase {
            Phase::Finding(finding) if kind == Some(Kind::Discovery) && finding.found.is_none() => {
                let answer = discovery::Response::read(datagram).filter(|answer| answer.ssrc == finding.path.ssrc);
                if let Some(answer) = answer {
                    let data = ProtocolData {
                        address: answer.address.to_string(),
                        port: answer.port,
                        mode: finding.mode.name().into(),
                        proof: answer.proof.filter(|_| finding.prove).map(|proof| proof.to_string()),
                    };
                    finding.found = Some((by, data));
                    self.select();
                }
            }
            Phase::Talking(call) => match kind {
                Some(Kind::Ping) => {
                    if let Some(latency) = call.path.answered(datagram, by, now) {
                        self.shared.measures.lock().latency = Some(latency);
                    }
                }
                Some(Kind::Discovery) => {
                    if discovery::Response::read(datagram).is_some_and(|answer| answer.ssrc == call.path.ssrc) {
                        call.path.found(by, now).await;
                    }
                }
                Some(kind @ (Kind::Rtp | Kind::Rtcp)) => self.packet(kind, datagram, by, now),
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }

    /// A packet that claims to come from someone.
    fn packet(&mut self, kind: Kind, datagram: &mut [u8], by: Route, now: Instant) {
        let Phase::Talking(call) = &mut self.phase else { return };
        let size = datagram.len() as u64;
        let Ok(opened) = call.opener.open(datagram) else { return };
        call.path.heard(by, now);
        {
            let mut measures = self.shared.measures.lock();
            measures.packets_received += 1;
            measures.bytes_received += size;
        }
        if kind != Kind::Rtp {
            for message in rtcp::read(opened.packet).take(MAX_REPORTS) {
                self.watch.hear(&message, now.into_std());
                if let Some(show) = &mut self.show {
                    show.hear(&message, now.into_std());
                }
            }
            return;
        }
        let Some(packet) = Packet::read(opened.packet) else { return };
        let Header { ssrc, sequence, timestamp, payload_type, .. } = packet.header;
        if payload_type != OPUS {
            if let Some(ssrc) = self.watch.receive(&packet, now.into_std()) {
                self.give_pictures(ssrc);
            }
            return;
        }
        // Announced by the server beforehand.
        let Some(source) = self.sources.get_mut(&ssrc) else { return };
        let lost = source.track.lost();
        if !source.track.receive(sequence) {
            return;
        }
        if let Some(shift) = source.track.shift(timestamp, now - self.started) {
            self.jitter += (f64::from(shift) - self.jitter) / 16.;
        }
        {
            let mut measures = self.shared.measures.lock();
            measures.packets_lost = (measures.packets_lost + source.track.lost()).saturating_sub(lost);
            measures.jitter = Some(Duration::from_secs_f64(self.jitter / f64::from(AUDIO_CLOCK)));
        }
        let (user, flags) = (source.user, source.flags);
        if packet.payload.is_empty() || self.wants.get(&user).is_some_and(|want| !want.sound) {
            return;
        }
        let data = match &mut call.group {
            Some(group) => match group.decrypt(user.0, packet.payload, &mut self.clear) {
                Some(data) => data,
                None => return self.unreadable(user, now),
            },
            None => packet.payload,
        };
        let screen = flags.contains(SpeakingFlags::SCREEN);
        self.options.receiver.sound(SoundFrame { user, screen, ssrc, sequence, timestamp, data });
        // Silence is never encrypted, and proves nothing.
        if data != SILENCE
            && let Some(person) = self.people.get_mut(&user)
        {
            self.people_changed |= person.trouble.take().is_some_and(|trouble| trouble.lasting);
        }
    }

    fn unreadable(&mut self, user: Snowflake, now: Instant) {
        self.shared.measures.lock().unreadable += 1;
        let Some(person) = self.people.get_mut(&user) else { return };
        let trouble = person.trouble.get_or_insert(Trouble { since: now, frames: 0, lasting: false });
        trouble.frames = trouble.frames.saturating_add(1);
        if now - trouble.since < UNREADABLE.0 || trouble.frames < UNREADABLE.1 {
            return;
        }
        self.people_changed |= !std::mem::replace(&mut trouble.lasting, true);
        // Someone who is not in the group yet is for the server to bring in.
        let Phase::Talking(call) = &self.phase else { return };
        let Some(group) = call.group.as_ref().filter(|group| group.has(user.0)) else { return };
        let transition = group.last_transition();
        if self.may_repair(now) {
            self.report(transition);
        }
    }

    /// Whether to join the group again. Counts it.
    fn may_repair(&mut self, now: Instant) -> bool {
        if now < self.next_repair || self.line.online.is_none() {
            return false;
        }
        tracing::debug!("a key is missing: joining the encryption group again");
        self.next_repair = now + self.repair_gap;
        self.repair_gap = (self.repair_gap * 2).min(LAST_REPAIR);
        true
    }

    // ---- What is shown ----

    /// Tells the application what changed since the last time.
    fn show(&mut self) {
        let status = match &self.phase {
            Phase::Talking(call) => {
                if self.line.online.is_some() && call.path.silent_since().is_none() {
                    Status::Connected { encrypted: call.group.is_some(), route: call.path.route() }
                } else {
                    Status::Reconnecting
                }
            }
            _ => Status::Connecting,
        };
        if status != self.status {
            self.status = status;
            self.pending.push_back(VoiceEvent::Status(status));
            if let Status::Connected { route, .. } = status {
                self.shared.measures.lock().route = Some(route);
            }
        }
        if std::mem::take(&mut self.people_changed) {
            let now = Instant::now();
            let people = self.list(now);
            if people != self.people_shown {
                self.people_shown.clone_from(&people);
                self.pending.retain(|event| !matches!(event, VoiceEvent::People(_)));
                self.pending.push_back(VoiceEvent::People(people));
            }
        }
        let ready = match &self.phase {
            Phase::Talking(call) => self.spoken && call.group.as_ref().is_none_or(Group::is_ready),
            _ => false,
        };
        self.shared.sending.store(ready, Ordering::Relaxed);
        let showing = match (&self.phase, &self.show) {
            (Phase::Talking(call), Some(show)) if self.shown && call.group.as_ref().is_none_or(Group::is_ready) => {
                show.taken()
            }
            _ => 0,
        };
        self.shared.showing.store(showing, Ordering::Relaxed);
    }

    fn list(&mut self, now: Instant) -> Vec<Person> {
        let group = match &self.phase {
            Phase::Talking(call) => call.group.as_ref(),
            _ => None,
        };
        let plain = matches!(&self.phase, Phase::Talking(call) if call.group.is_none());
        let has_key = |user: Snowflake| plain || group.is_some_and(|group| group.has(user.0));
        for (user, person) in &mut self.people {
            if has_key(*user) {
                person.keyless = None;
            } else if person.trouble.as_ref().is_none_or(|trouble| !trouble.lasting) {
                person.keyless.get_or_insert(now);
            }
        }
        // Whoever can read us is shown, even when the server says that they left.
        let hidden: BTreeSet<Snowflake> = group.into_iter().flat_map(Group::others).map(Snowflake).collect();
        let everyone: BTreeSet<Snowflake> = self.people.keys().copied().chain(hidden).collect();
        let state = |user: Snowflake| {
            if self.people.get(&user).and_then(|p| p.trouble.as_ref()).is_some_and(|trouble| trouble.lasting) {
                PersonState::Unreadable
            } else if has_key(user) {
                PersonState::Ready
            } else {
                PersonState::Arriving
            }
        };
        everyone.into_iter().map(|user| Person { user, state: state(user), video: self.watch.size(user) }).collect()
    }
}

/// Everything is wanted. `video` is for our own server: see [`Wants::any_video`].
fn everything(video: Option<u8>) -> Wants {
    Wants { any: Some(100), any_video: video, ..Default::default() }
}

fn wants_video(wants: &BTreeMap<Snowflake, Want>, user: Snowflake) -> bool {
    wants.get(&user).is_some_and(|want| want.video > 0)
}

/// The qualities we may send, for the server to give them numbers (U).
fn offered(video: VideoUse) -> Vec<Stream> {
    let (kind, count) = match video {
        VideoUse::None | VideoUse::Watch => return Vec::new(),
        VideoUse::Camera => ("video", NAMES.len()),
        VideoUse::Screen => ("screen", 1),
    };
    let stream = |name: &&str| Stream {
        kind: Some(kind.into()),
        rid: (*name).into(),
        quality: name.parse().unwrap_or(100),
        ..Default::default()
    };
    NAMES.iter().take(count).map(stream).collect()
}

async fn next(link: &mut Option<Link>) -> LinkEvent {
    match link {
        Some(link) => link.next().await,
        None => std::future::pending().await,
    }
}

impl Call {
    /// A sealed packet that says nothing: it only proves where we are.
    fn report(&mut self) -> Option<Vec<u8>> {
        let (mut sealed, report) = (Vec::new(), Rtcp::ReceiverReport { ssrc: self.path.ssrc, reports: Vec::new() });
        let left = self.sealer.left() >= RENEW_BELOW;
        (left && self.sealer.append(&mut sealed, |out| report.write(out)).is_ok()).then_some(sealed)
    }
}

async fn receive(path: Option<&mut Box<Path>>, buffer: &mut [u8]) -> Arrival {
    match path {
        Some(path) => path.receive(buffer).await,
        None => std::future::pending().await,
    }
}

/// At once the first time, then up to a few seconds: people are waiting.
fn backoff(failures: u32) -> Duration {
    let full = if failures == 0 { Duration::from_millis(250) } else { Duration::from_secs(1 << (failures - 1).min(4)) };
    full.min(MAX_BACKOFF).mul_f64(0.5 + 0.5 * jitter())
}
