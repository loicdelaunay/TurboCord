//! The videos of the calls, for the relay: who sends which quality, who watches it, what their
//! network carries. The pictures stay encrypted: of a packet, only what the encryption leaves
//! in clear is looked at, to know where a whole picture begins.
//!
//! Each side of the relay repairs its own losses. A packet that is missing is asked from its author
//! once, whatever the number of viewers, then kept a few seconds for those who ask for it. Numbers
//! are written again for each viewer, so that what was not sent on purpose is not taken for a loss.
//!
//! What cannot be sent in time waits in a queue for each viewer, that is thrown away when it is
//! too long: they go on from the next whole picture. Sound never waits here.

use super::relay::{Outbox, Peer, Place};
use crate::voice::relay::Budget;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    time::{Duration, Instant},
};
use turbocord_model::{
    Snowflake,
    voice::{ServerMessage, Wants},
};
use turbocord_rtp::{
    Arrivals, Came, Estimator, Extensions, H264, H264_REPAIR, Header, Holes, MAX_LAYERS, OVERHEAD, Pacer, Packet,
    REPORT_EVERY, Recent, Role, Rtcp, Ssrcs, h264, read_repair, write_repair,
};

const LAYERS: usize = MAX_LAYERS as usize;
/// Packets kept of each quality: two seconds in good quality, or one very large picture.
const KEPT: usize = 1024;
/// A quality of which nothing came for that long takes no memory.
const IDLE: Duration = Duration::from_secs(5);
/// A packet that its author did not send again by then is lost for everybody.
const PATIENCE: Duration = Duration::from_millis(600);
/// How far people are, before knowing: only decides how often a packet is asked for again.
const ROUND_TRIP: Duration = Duration::from_millis(60);
/// Whole pictures asked from someone: one costs as much as many others.
const WHOLE_EVERY: Duration = Duration::from_secs(1);
/// One that is not older is sent again to those who arrive, instead of asking for another.
const FRESH: Duration = Duration::from_millis(500);
/// What waited for more is not worth sending.
const STALE: Duration = Duration::from_secs(1);
const MOST_WAITING: usize = 2 * KEPT;
/// Without anything behind, the last packet of a picture leaves twice.
const TAIL: Duration = Duration::from_millis(100);
/// Someone who cannot follow does not cost whole pictures to the others too often.
const RECOVER_EVERY: Duration = Duration::from_secs(3);
/// Between two looks at who receives what.
const ROUND: Duration = Duration::from_millis(500);
/// Between two messages to someone about which of their qualities are watched.
const TELL_EVERY: Duration = Duration::from_millis(250);
/// While packets wait to leave, and while some come.
const TICK: Duration = Duration::from_millis(10);
const WATCH: Duration = Duration::from_millis(20);
/// Before trying again a better quality that did not pass: twice as long each time.
const FIRST_TRIAL: Duration = Duration::from_secs(10);
const LAST_TRIAL: Duration = Duration::from_secs(160);

/// Of one viewer, in bits per second: the least worth sending, where to begin, and the most.
const LEAST: u32 = 100_000;
const FIRST: u32 = 2_000_000;
const MOST: u32 = 60_000_000;
/// Through a tunnel: every packet goes through HTTPS and whatever stands on the way, in order, one
/// late packet delaying the sound behind it. Enough for a readable screen.
pub const THROUGH_TUNNEL: u32 = 1_500_000;
/// When nothing was measured nor announced.
const UNKNOWN: u32 = 1_500_000;
/// Under this, for each viewer, another one is one too many.
const WORTHWHILE: u64 = 600_000;

/// The SSRC of the reports that the relay makes itself.
const RELAY: u32 = 1;

/// One quality that someone announced.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Offer {
    /// Width times height, 0 when they do not say.
    pub pixels: u32,
    pub bitrate: u32,
}

/// Where everybody is, as the relay knows it.
pub struct Cx<'a> {
    pub peers: &'a mut HashMap<u32, Peer>,
    pub rooms: &'a HashMap<Snowflake, Vec<u32>>,
    pub total: &'a mut Budget,
    pub out: &'a mut Outbox,
    pub now: Instant,
}

/// The types of the packets of video, that each client chooses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Types {
    pub video: u8,
    pub repair: u8,
}

impl Default for Types {
    fn default() -> Self {
        Self { video: H264, repair: H264_REPAIR }
    }
}

pub struct Videos {
    /// What people send, and what they receive, by the SSRC of their sound.
    sources: HashMap<u32, Source>,
    viewers: HashMap<u32, Viewer>,
    /// Bits per second of one video, all qualities together.
    most: u32,
    round: Instant,
    /// When [`Self::tick`] has something to do. Never while nobody sends any video.
    pub deadline: Option<Instant>,
    /// It is sooner than it was, and the thread does not know it.
    pub urgent: bool,
}

/// The video of someone.
struct Source {
    room: Snowflake,
    /// `None` until they say it.
    offers: Option<[Option<Offer>; LAYERS]>,
    layers: [Option<Box<Layer>>; LAYERS],
    arrivals: Arrivals,
    report: Instant,
    /// What they were told of who watches, and when.
    told: Option<([bool; LAYERS], Instant)>,
}

struct Layer {
    holes: Holes,
    packets: Recent<Kept>,
    whole: Option<Whole>,
    rate: Meter,
    last: Instant,
    /// Somebody cannot go on without a whole picture.
    awaited: bool,
    asked: Option<Instant>,
}

struct Kept {
    marker: bool,
    timestamp: u32,
    extensions: Extensions,
    payload: Vec<u8>,
}

/// The newest whole picture, received in full or not.
#[derive(Clone, Copy)]
struct Whole {
    first: u64,
    timestamp: u32,
    at: Instant,
}

/// Bits per second, over the last half second.
struct Meter {
    bytes: u64,
    since: Instant,
    rate: u32,
}

/// Someone who watches.
struct Viewer {
    estimator: Estimator,
    pacer: Pacer,
    queue: VecDeque<Waiting>,
    feeds: BTreeMap<u32, Feed>,
    repairs: Budget,
    /// Their part of what the server may send.
    share: u32,
    trial: (Instant, Duration),
}

/// A packet to send, still in the memory of its quality.
#[derive(Clone, Copy)]
struct Waiting {
    source: u32,
    layer: u8,
    number: u64,
    /// Its number for this viewer.
    sent_as: u16,
    repair: bool,
    since: Instant,
}

/// One person seen by another.
struct Feed {
    /// The quality to send, and the one being sent: it changes at a whole picture.
    target: Option<u8>,
    live: Option<u8>,
    /// The whole pictures from which they last went on.
    begun: [Option<u64>; LAYERS],
    replayed: Option<Instant>,
    /// No whole picture is asked for them before.
    recover: Instant,
    tracks: [Track; LAYERS],
    /// The last packet and when it left, until it did twice: with nothing behind, nobody would know
    /// that it was lost.
    tail: Option<Waiting>,
}

/// How the numbers of the author become those of the viewer.
#[derive(Default)]
struct Track {
    next: u64,
    /// For each run without a break, its first number on both sides.
    runs: VecDeque<(u64, u64)>,
    repairs: u16,
}

impl Meter {
    fn new(now: Instant) -> Self {
        Self { bytes: 0, since: now, rate: 0 }
    }

    fn add(&mut self, bytes: usize, now: Instant) {
        let elapsed = now.saturating_duration_since(self.since);
        if elapsed >= ROUND {
            self.rate = (self.bytes as f64 * 8. / elapsed.as_secs_f64()) as u32;
            (self.bytes, self.since) = (0, now);
        }
        self.bytes += bytes as u64;
    }
}

impl Layer {
    fn new(now: Instant) -> Box<Self> {
        Box::new(Self {
            holes: Holes::new(PATIENCE),
            packets: Recent::new(KEPT),
            whole: None,
            rate: Meter::new(now),
            last: now,
            awaited: false,
            asked: None,
        })
    }

    /// Whether someone can go on from this whole picture: all that came since is still here, and what
    /// was before it does not come any more. One may be very old: a picture is said to end by whoever
    /// sends it.
    fn holds(&self, whole: &Whole) -> bool {
        let held = self.holes.highest().is_some_and(|highest| highest - whole.first < KEPT as u64);
        held && !self.holes.awaits(whole.first - 1)
    }

    /// Whether to ask its author now for a whole picture.
    fn want_whole(&mut self, now: Instant) -> bool {
        self.awaited = true;
        let due = self.asked.is_none_or(|at| now.saturating_duration_since(at) >= WHOLE_EVERY);
        if due {
            self.asked = Some(now);
        }
        due
    }
}

impl Source {
    fn new(room: Snowflake, now: Instant) -> Self {
        Self { room, offers: None, layers: [None, None], arrivals: Arrivals::new(now), report: now, told: None }
    }

    fn offers(&self, layer: usize) -> bool {
        match &self.offers {
            Some(offers) => offers[layer].is_some(),
            None => self.layers[layer].is_some(),
        }
    }

    /// Bits per second, as measured or else as announced.
    fn rate(&self, layer: usize, now: Instant) -> u32 {
        let measured = self.layers[layer].as_ref().filter(|l| now.saturating_duration_since(l.last) < 2 * ROUND);
        let announced = self.offers.and_then(|offers| offers[layer]).map(|o| o.bitrate).filter(|rate| *rate > 0);
        let measured = measured.map(|l| l.rate.rate).filter(|rate| *rate > 0);
        measured.or(announced).unwrap_or(if layer == 0 { UNKNOWN } else { UNKNOWN / 4 })
    }
}

impl Track {
    fn begin(&mut self, first: u64) {
        if self.runs.len() >= 4 {
            self.runs.pop_front();
        }
        self.runs.push_back((first, self.next));
    }

    /// The number to send this one as. `None` for what is before the beginning.
    fn number(&mut self, number: u64) -> Option<u16> {
        let (first, sent_as) = *self.runs.back()?;
        let own = sent_as + number.checked_sub(first)?;
        self.next = self.next.max(own + 1);
        Some(own as u16)
    }

    /// The other way round, for what was sent already.
    fn original(&self, sent_as: u16) -> Option<u64> {
        let behind = (self.next as u16).wrapping_sub(sent_as);
        let own = self.next.checked_sub(behind.into()).filter(|_| behind != 0)?;
        let (first, start) = self.runs.iter().rfind(|(_, start)| *start <= own)?;
        Some(first + (own - start))
    }
}

impl Feed {
    fn new(now: Instant) -> Self {
        Self {
            target: None,
            live: None,
            begun: [None; LAYERS],
            replayed: None,
            recover: now,
            tracks: Default::default(),
            tail: None,
        }
    }
}

impl Viewer {
    fn new(first: u32, now: Instant) -> Self {
        Self {
            estimator: Estimator::new(first.max(FIRST), LEAST, MOST, now),
            pacer: Pacer::new(now),
            queue: VecDeque::new(),
            feeds: BTreeMap::new(),
            repairs: Budget::new(u64::from(FIRST) / 8, now),
            share: u32::MAX,
            trial: (now + FIRST_TRIAL, FIRST_TRIAL),
        }
    }

    /// What may be sent to them, in bits per second. Nothing limits it until the network shows that
    /// something does.
    fn carries(&self) -> u32 {
        if self.estimator.is_limited() { self.estimator.rate().min(self.share) } else { self.share }
    }

    fn pace(&self) -> u32 {
        let rate = self.estimator.rate();
        if self.estimator.is_limited() { rate / 4 * 5 } else { rate.saturating_mul(5) / 2 }
    }

    fn push(&mut self, waiting: Waiting) {
        self.queue.push_back(waiting);
        let late = |w: &Waiting| waiting.since.saturating_duration_since(w.since) > STALE;
        if self.queue.len() <= MOST_WAITING && !self.queue.front().is_some_and(late) {
            return;
        }
        // Too late for all of it. Each one goes on from another whole picture.
        self.queue.clear();
        for feed in self.feeds.values_mut() {
            feed.live = None;
            feed.recover = waiting.since + RECOVER_EVERY;
        }
    }

    /// Goes on from the newest whole picture of a quality, with all that followed.
    fn begin(&mut self, source: u32, index: u8, layer: &Layer, whole: Whole, now: Instant) {
        // What waited of the pictures before, in this quality or another, is of no use any more.
        self.queue.retain(|w| w.source != source);
        let Some(feed) = self.feeds.get_mut(&source) else { return };
        let layer_index = usize::from(index);
        feed.live = Some(index);
        feed.begun[layer_index] = Some(whole.first);
        feed.tracks[layer_index].begin(whole.first);
        for number in whole.first..=layer.holes.highest().unwrap_or(whole.first) {
            if layer.packets.get(number).is_some() {
                self.offer(source, index, number, now);
            }
        }
    }

    fn offer(&mut self, source: u32, layer: u8, number: u64, now: Instant) {
        let Some(feed) = self.feeds.get_mut(&source).filter(|feed| feed.live == Some(layer)) else { return };
        if let Some(sent_as) = feed.tracks[usize::from(layer)].number(number) {
            self.push(Waiting { source, layer, number, sent_as, repair: false, since: now });
        }
    }
}

impl Videos {
    pub fn new(most: u32, now: Instant) -> Self {
        Self { sources: HashMap::new(), viewers: HashMap::new(), most, round: now, deadline: None, urgent: false }
    }

    /// What someone announces, or the end of it.
    pub fn show(&mut self, cx: &mut Cx, id: u32, offers: [Option<Offer>; LAYERS]) {
        let Some(room) = cx.peers.get(&id).map(|peer| peer.room) else { return };
        let now = cx.now;
        let source = self.sources.entry(id).or_insert_with(|| Source::new(room, now));
        source.offers = Some(offers);
        for (layer, _) in source.layers.iter_mut().zip(offers).filter(|(_, offer)| offer.is_none()) {
            *layer = None;
        }
        self.allocate_room(cx, room);
    }

    /// Someone may not show anything any more. What they said of it is forgotten.
    pub fn hide(&mut self, cx: &mut Cx, id: u32) {
        if let Some(source) = self.sources.remove(&id) {
            self.allocate_room(cx, source.room);
        }
    }

    /// Someone left.
    pub fn leave(&mut self, cx: &mut Cx, id: u32, room: Snowflake) {
        let sent = self.sources.remove(&id).is_some();
        for viewer in self.viewers.values_mut().filter(|_| sent) {
            viewer.feeds.remove(&id);
            viewer.queue.retain(|w| w.source != id);
        }
        if self.viewers.remove(&id).is_some() {
            self.tell_room(cx, room);
        }
    }

    /// Something changed about what someone wants, or may receive.
    pub fn refresh(&mut self, cx: &mut Cx, id: u32) {
        let Some(room) = cx.peers.get(&id).map(|peer| peer.room) else { return };
        self.allocate(cx, id);
        self.tell_room(cx, room);
    }

    /// Whether the server can take one more viewer without everybody seeing worse.
    pub fn has_room(&self, total: u64) -> bool {
        let watching = self.viewers.values().filter(|v| v.feeds.values().any(|f| f.target.is_some())).count();
        (watching as u64 + 1) * WORTHWHILE <= total
    }

    #[cfg(test)]
    pub fn waiting(&self, id: u32) -> usize {
        self.viewers.get(&id).map_or(0, |viewer| viewer.queue.len())
    }

    // ---- What comes -------------------------------------------------------

    /// A packet of video, from someone who may send some.
    pub fn receive(&mut self, cx: &mut Cx, id: u32, role: Role, packet: &Packet) -> Option<()> {
        let now = cx.now;
        let peer = cx.peers.get(&id)?;
        let (room, types) = (peer.room, peer.types);
        let (Role::Video(index) | Role::Repair(index)) = role else { return None };
        let layer_index = usize::from(index);
        // Only what they announced, once they did.
        let source = self.sources.entry(id).or_insert_with(|| Source::new(room, now));
        (layer_index < LAYERS && (source.offers.is_none() || source.offers(layer_index))).then_some(())?;
        if let Some(sequence) = packet.extensions.transport_sequence {
            source.arrivals.receive(sequence, now);
        }
        let expected = if matches!(role, Role::Video(_)) { types.video } else { types.repair };
        (packet.header.payload_type == expected).then_some(())?;
        let (sequence, payload) = match role {
            Role::Repair(_) => read_repair(packet.payload)?,
            _ => (packet.header.sequence, packet.payload),
        };
        self.wake(now + WATCH);
        // A packet without content only measures the network.
        if payload.is_empty() {
            return Some(());
        }
        let source = self.sources.get_mut(&id)?;
        let is_new = source.layers[layer_index].is_none();
        let layer = source.layers[layer_index].get_or_insert_with(|| Layer::new(now));
        layer.last = now;
        layer.rate.add(packet.payload.len(), now);
        let came = match role {
            Role::Repair(_) => layer.holes.repair(sequence, now)?,
            _ => layer.holes.receive(sequence, now)?,
        };
        if came.restarted {
            layer.whole = None;
        }
        let timestamp = packet.header.timestamp;
        if h264::begins_whole(payload) {
            match &mut layer.whole {
                Some(whole) if whole.timestamp == timestamp => whole.first = whole.first.min(came.number),
                // One that came late, after a newer one.
                Some(whole) if whole.first > came.number => {}
                whole => {
                    *whole = Some(Whole { first: came.number, timestamp, at: now });
                    layer.awaited = false;
                }
            }
        }
        let mut kept = layer.packets.take_room(came.number).map(|former| former.payload).unwrap_or_default();
        kept.clear();
        kept.extend(payload);
        // These measure the way to us.
        let extensions = Extensions { send_time: None, transport_sequence: None, ..packet.extensions };
        // They would name another stream than the one it is sent in.
        let extensions = Extensions { rid: None, repaired_rid: None, speaking: None, audio_level: None, ..extensions };
        layer.packets.put(came.number, Kept { marker: packet.header.marker, timestamp, extensions, payload: kept });
        let lost = layer.holes.due(now, ROUND_TRIP);
        if !lost.is_empty() {
            let nack = Rtcp::Nack { sender: RELAY, media: Ssrcs::of(id).video(index), lost };
            cx.peers.get_mut(&id)?.report(&[nack], cx.out);
        }
        if is_new {
            // Which begins with this very packet for those who can.
            self.allocate_room(cx, room);
            return Some(());
        }
        self.pass(cx, id, room, index, came, timestamp)
    }

    /// Gives a packet to those who watch this quality.
    fn pass(&mut self, cx: &mut Cx, id: u32, room: Snowflake, index: u8, came: Came, timestamp: u32) -> Option<()> {
        let layer = self.sources.get(&id)?.layers[usize::from(index)].as_ref()?;
        // Not from its middle: what is before may still come.
        let arriving = layer.whole.filter(|w| w.timestamp == timestamp && layer.holds(w));
        for viewer_id in cx.rooms.get(&room)?.iter().filter(|other| **other != id) {
            let Some(viewer) = self.viewers.get_mut(viewer_id) else { continue };
            let Some(feed) = viewer.feeds.get_mut(&id) else { continue };
            if came.restarted {
                feed.live = feed.live.filter(|live| *live != index);
            }
            if feed.live == Some(index) {
                viewer.offer(id, index, came.number, cx.now);
            } else if let Some(whole) = arriving
                && feed.target == Some(index)
                && feed.begun[usize::from(index)] != Some(whole.first)
            {
                viewer.begin(id, index, layer, whole, cx.now);
            }
        }
        for viewer_id in cx.rooms.get(&room)?.iter().filter(|other| **other != id) {
            self.drain(cx, *viewer_id);
        }
        Some(())
    }

    /// What someone says of what they receive, or of what they send.
    pub fn hear(&mut self, cx: &mut Cx, id: u32, message: &Rtcp) -> Option<()> {
        let now = cx.now;
        let viewer = self.viewers.get_mut(&id)?;
        match message {
            Rtcp::Feedback(feedback) => viewer.estimator.hear(feedback, now),
            Rtcp::Nack { media, lost, .. } => {
                let (source, index) = seen(*media)?;
                let feed = viewer.feeds.get(&source)?;
                let layer = self.sources.get(&source)?.layers[usize::from(index)].as_ref()?;
                let track = &feed.tracks[usize::from(index)];
                for sent_as in lost.iter().take(KEPT / 4).rev() {
                    let Some(number) = track.original(*sent_as) else { continue };
                    let Some(kept) = layer.packets.get(number) else { continue };
                    // The queue also stands still while the server sends all that it may.
                    let full = viewer.queue.len() >= MOST_WAITING;
                    if full || !viewer.repairs.take(kept.payload.len() + 80, now) {
                        break;
                    }
                    // Before the rest: it is the oldest.
                    let waiting = Waiting { source, layer: index, number, sent_as: *sent_as, repair: true, since: now };
                    let since = viewer.queue.front().map_or(now, |w| w.since);
                    viewer.queue.push_front(Waiting { since, ..waiting });
                }
                self.drain(cx, id);
            }
            Rtcp::Pli { media, .. } => {
                let (source, _) = seen(*media)?;
                viewer.feeds.get_mut(&source)?.live = None;
                self.start(cx, id, source);
                self.drain(cx, id);
            }
            _ => {}
        }
        Some(())
    }

    // ---- What leaves ------------------------------------------------------

    fn wake(&mut self, at: Instant) {
        if self.deadline.is_none_or(|deadline| at < deadline) {
            self.deadline = Some(at);
            self.urgent = true;
        }
    }

    /// Looks again at who receives what, without waiting.
    pub fn look_soon(&mut self) {
        if !self.sources.is_empty() {
            let now = Instant::now();
            self.round = now;
            self.wake(now);
        }
    }

    /// Sends to someone what their network can take now.
    fn drain(&mut self, cx: &mut Cx, id: u32) {
        let (Some(viewer), Some(peer)) = (self.viewers.get_mut(&id), cx.peers.get_mut(&id)) else { return };
        let pace = viewer.pace();
        while !viewer.queue.is_empty() && viewer.pacer.may(pace, cx.now) {
            let Some(next) = viewer.queue.front().copied() else { break };
            let kept =
                self.sources.get(&next.source).and_then(|source| source.layers[usize::from(next.layer)].as_ref());
            let Some(kept) = kept.and_then(|layer| layer.packets.get(next.number)) else {
                viewer.queue.pop_front();
                continue;
            };
            let size = kept.payload.len() + 12 + 16 + OVERHEAD;
            // What is left belongs to the sound.
            if !cx.total.take_above(size, cx.now) {
                break;
            }
            viewer.queue.pop_front();
            if let Some(feed) = viewer.feeds.get_mut(&next.source).filter(|_| !next.repair) {
                feed.tail = Some(Waiting { since: cx.now, repair: true, ..next });
            }
            let ssrcs = Ssrcs::of(next.source);
            let again = next.repair.then(|| write_repair(next.sent_as, &kept.payload));
            let (ssrc, payload_type, sequence) = if next.repair {
                let track = viewer.feeds.get_mut(&next.source).map(|feed| &mut feed.tracks[usize::from(next.layer)]);
                let Some(track) = track else { continue };
                track.repairs = track.repairs.wrapping_add(1);
                (ssrcs.repair(next.layer), peer.types.repair, track.repairs)
            } else {
                (ssrcs.video(next.layer), peer.types.video, next.sent_as)
            };
            viewer.pacer.spend(size);
            let transport_sequence = Some(viewer.estimator.send(size, cx.now));
            let packet = Packet {
                header: Header { marker: kept.marker, payload_type, sequence, timestamp: kept.timestamp, ssrc },
                extensions: Extensions { transport_sequence, ..kept.extensions },
                payload: again.as_ref().unwrap_or(&kept.payload),
            };
            peer.send(cx.out, |out| packet.write(out));
        }
        if !viewer.queue.is_empty() {
            self.wake(cx.now + TICK);
        }
    }

    /// Has someone go on from a whole picture of the quality meant for them: the last one if it is
    /// recent, else one that has to be asked for.
    fn start(&mut self, cx: &mut Cx, id: u32, source_id: u32) -> Option<()> {
        let now = cx.now;
        let viewer = self.viewers.get_mut(&id)?;
        let feed = viewer.feeds.get_mut(&source_id)?;
        let index = feed.target?;
        let source = self.sources.get_mut(&source_id)?;
        let layer = source.layers[usize::from(index)].get_or_insert_with(|| Layer::new(now));
        let whole = layer.whole.filter(|whole| {
            let fresh = now.saturating_duration_since(whole.at) < FRESH;
            let first_time = feed.begun[usize::from(index)] != Some(whole.first);
            // The same one twice only once in a while: it is a thousand times what was asked.
            let again = feed.replayed.is_none_or(|at| now.saturating_duration_since(at) >= WHOLE_EVERY);
            // Whoever sees the other quality would go back in time.
            feed.live.is_none() && fresh && (first_time || again) && layer.holds(whole)
        });
        if let Some(whole) = whole {
            feed.replayed = Some(now);
            viewer.begin(source_id, index, layer, whole, now);
            return Some(());
        }
        if feed.recover <= now && layer.want_whole(now) {
            let pli = Rtcp::Pli { sender: RELAY, media: Ssrcs::of(source_id).video(index) };
            cx.peers.get_mut(&source_id)?.report(&[pli], cx.out);
        }
        self.wake(now + WATCH);
        Some(())
    }

    // ---- Who receives what ------------------------------------------------

    fn allocate_room(&mut self, cx: &mut Cx, room: Snowflake) {
        for id in cx.rooms.get(&room).into_iter().flatten() {
            self.allocate(cx, *id);
        }
        self.tell_room(cx, room);
    }

    /// Decides which videos someone receives, and in which quality.
    fn allocate(&mut self, cx: &mut Cx, id: u32) {
        struct Wish {
            source: u32,
            pixels: u32,
            small: bool,
            rates: [Option<u32>; LAYERS],
        }
        let now = cx.now;
        let Some(peer) = cx.peers.get(&id) else { return };
        let receives = peer.watches && peer.equipped && peer.place.is_some();
        let tunneled = matches!(peer.place, Some(Place::Tunnel(_)));
        let mut wishes = Vec::new();
        for other in cx.rooms.get(&peer.room).into_iter().flatten().filter(|other| receives && **other != id) {
            let Some(source) = self.sources.get(other) else { continue };
            let ssrcs = Ssrcs::of(*other);
            let offered = |layer: &usize| source.offers(*layer);
            let quality = (0..LAYERS).filter(offered).map(|l| peer.wants.video_quality(ssrcs.video(l as u8))).max();
            let Some(quality @ 1..) = quality else { continue };
            let pixels = (0..MAX_LAYERS).filter_map(|l| peer.wants.pixels.get(&ssrcs.video(l))).max();
            let pixels = pixels.copied().unwrap_or(u32::MAX);
            let of_small = source.offers.and_then(|offers| offers[LAYERS - 1]).map_or(0, |offer| offer.pixels);
            let rates = [0, 1].map(|layer| source.offers(layer).then(|| source.rate(layer, now)));
            wishes.push(Wish { source: *other, pixels, small: quality <= 50 || pixels <= of_small, rates });
        }
        if wishes.is_empty() && !self.viewers.contains_key(&id) {
            return;
        }
        // The largest first.
        wishes.sort_by_key(|wish| (std::cmp::Reverse(wish.pixels), wish.source));
        let everything: u32 = wishes.iter().filter_map(|w| w.rates.iter().flatten().max()).sum();
        let viewer = self.viewers.entry(id).or_insert_with(|| Viewer::new(everything / 4 * 5, now));
        viewer.estimator.set_most(if tunneled { THROUGH_TUNNEL } else { MOST });
        if !viewer.estimator.is_limited() {
            viewer.trial = (now + FIRST_TRIAL, FIRST_TRIAL);
        }
        // Half of what they watch, whatever they say of their line: it is they who measure it.
        viewer.repairs.set(u64::from(viewer.estimator.rate().min(everything.max(FIRST))) / 8 / 2);
        let carries = if tunneled { viewer.estimator.rate().min(viewer.share) } else { viewer.carries() };
        let mut used: u32 = wishes.iter().filter_map(|w| w.rates.iter().rev().flatten().next()).sum();
        let mut starting = Vec::new();
        for wish in &wishes {
            let feed = viewer.feeds.entry(wish.source).or_insert_with(|| Feed::new(now));
            let target = match wish.rates {
                [Some(large), Some(small)] if !wish.small => {
                    let with = u64::from(used - small.min(used)) + u64::from(large);
                    // Not back and forth around the limit.
                    let fits = if feed.target == Some(0) { with * 9 / 10 } else { with * 6 / 5 } <= u64::from(carries);
                    // What was never sent is never measured: tried from time to time.
                    let tries = !fits && feed.target != Some(0) && viewer.trial.0 <= now && viewer.share >= large;
                    if tries && !tunneled {
                        viewer.trial.1 = (viewer.trial.1 * 2).min(LAST_TRIAL);
                        viewer.trial.0 = now + viewer.trial.1;
                        viewer.estimator.raise(with.min(MOST.into()) as u32);
                    }
                    if fits || (tries && !tunneled) {
                        used = with.min(u32::MAX.into()) as u32;
                        0
                    } else {
                        if feed.target == Some(0) {
                            viewer.trial.0 = viewer.trial.0.max(now + viewer.trial.1);
                        }
                        1
                    }
                }
                [_, Some(_)] => 1,
                [Some(_), None] => 0,
                [None, None] => continue,
            };
            if feed.target != Some(target) {
                // It is not the quality that did not pass.
                feed.recover = now;
            }
            if feed.target != Some(target) || (feed.live != Some(target) && feed.recover <= now) {
                feed.target = Some(target);
                starting.push(wish.source);
            }
        }
        let wished = |source: &u32| wishes.iter().any(|wish| wish.source == *source);
        for (_, feed) in viewer.feeds.iter_mut().filter(|(source, _)| !wished(source)) {
            (feed.target, feed.live) = (None, None);
        }
        viewer.queue.retain(|waiting| wished(&waiting.source));
        for source in starting {
            self.start(cx, id, source);
        }
        self.drain(cx, id);
    }

    /// Tells people which of their qualities somebody receives, when that changes.
    fn tell_room(&mut self, cx: &mut Cx, room: Snowflake) {
        for id in cx.rooms.get(&room).into_iter().flatten() {
            let Some(source) = self.sources.get_mut(id).filter(|source| source.offers.is_some()) else { continue };
            let watched = [0, 1].map(|layer| {
                self.viewers.values().any(|viewer| viewer.feeds.get(id).is_some_and(|f| f.target == Some(layer)))
            });
            let told = source.told;
            let soon = told.is_some_and(|(_, at)| cx.now.saturating_duration_since(at) < TELL_EVERY);
            if told.is_some_and(|(told, _)| told == watched) {
                continue;
            }
            if soon {
                self.round = self.round.min(cx.now + TELL_EVERY);
                self.wake(self.round);
                continue;
            }
            source.told = Some((watched, cx.now));
            let ssrcs = Ssrcs::of(*id);
            let qualities = (0..MAX_LAYERS).map(|l| (ssrcs.video(l), if watched[usize::from(l)] { 100 } else { 0 }));
            let wants = Wants { any: Some(100), streams: qualities.collect(), ..Default::default() };
            if let Some(peer) = cx.peers.get(id)
                && let Err(e) = peer.session.say(ServerMessage::Wants(wants))
            {
                tracing::error!("voice: {e:?}");
            }
        }
    }

    // ---- Time -------------------------------------------------------------

    /// Does what is due, for the thread of the videos. Sets when to come back.
    pub fn tick(&mut self, cx: &mut Cx) {
        let now = cx.now;
        self.deadline = None;
        let mut next = None::<Instant>;
        let mut again = |at: Instant| next = Some(next.map_or(at, |next| next.min(at)));
        for (id, source) in &mut self.sources {
            let mut messages = Vec::new();
            if !source.arrivals.is_empty() && source.report <= now {
                source.report = now + REPORT_EVERY;
                messages = source.arrivals.report(RELAY, Ssrcs::of(*id).video(0));
            }
            for (index, slot) in source.layers.iter_mut().enumerate() {
                let Some(layer) = slot else { continue };
                let media = Ssrcs::of(*id).video(index as u8);
                let lost = layer.holes.due(now, ROUND_TRIP);
                if !lost.is_empty() {
                    messages.push(Rtcp::Nack { sender: RELAY, media, lost });
                }
                if layer.awaited && layer.want_whole(now) {
                    messages.push(Rtcp::Pli { sender: RELAY, media });
                }
                if now.saturating_duration_since(layer.last) < IDLE {
                    again(now + WATCH);
                    continue;
                }
                layer.packets.clear();
                layer.whole = None;
                if layer.awaited {
                    again(now + WHOLE_EVERY);
                }
            }
            if !messages.is_empty()
                && let Some(peer) = cx.peers.get_mut(id)
            {
                messages.iter().for_each(|message| peer.report(std::slice::from_ref(message), cx.out));
            }
        }
        if self.round <= now {
            self.round = now + ROUND;
            self.look_around(cx);
        }
        for viewer in self.viewers.values_mut() {
            for feed in viewer.feeds.values_mut() {
                let last = feed.tail.take_if(|last| now.saturating_duration_since(last.since) >= TAIL);
                viewer
                    .queue
                    .extend(last.filter(|last| feed.live == Some(last.layer)).map(|w| Waiting { since: now, ..w }));
            }
        }
        let waiting: Vec<u32> = self.viewers.iter().filter(|(_, v)| !v.queue.is_empty()).map(|(id, _)| *id).collect();
        for id in waiting {
            self.drain(cx, id);
        }
        if let Some(next) = next {
            self.wake(next);
        }
    }

    /// Twice a second: shares the network of the server, chooses the qualities again, and tells
    /// people how much is worth sending.
    fn look_around(&mut self, cx: &mut Cx) {
        let now = cx.now;
        self.share(cx.total.rate() * 8 / 10 * 9);
        let mut rooms: Vec<Snowflake> = self.sources.values().map(|source| source.room).collect();
        rooms.sort_unstable();
        rooms.dedup();
        rooms.into_iter().for_each(|room| self.allocate_room(cx, room));
        for (id, source) in &mut self.sources {
            let feeds = || self.viewers.values().filter_map(|viewer| Some((viewer, viewer.feeds.get(id)?)));
            for (index, layer) in source.layers.iter_mut().enumerate() {
                let Some(layer) = layer else { continue };
                // Those who waited may have left.
                layer.awaited &= feeds().any(|(_, feed)| feed.target == Some(index as u8) && feed.live.is_none());
            }
            // Someone who sends two qualities has a small one for those who cannot follow.
            let alone = source.offers(0) && !source.offers(1);
            let live = source.layers[0].as_ref().is_some_and(|layer| now.saturating_duration_since(layer.last) < IDLE);
            if !alone || !live {
                continue;
            }
            let carried = |viewer: &Viewer| viewer.carries().min(self.most);
            let of_all = || feeds().filter(|(_, feed)| feed.target.is_some()).map(|(viewer, _)| carried(viewer));
            let (Some(least), Some(most)) = (of_all().min(), of_all().max()) else { continue };
            // The slowest decides, unless the others would see less than half of what they can.
            let limit = Rtcp::Limit {
                sender: RELAY,
                bitrate: least.max(most / 2).into(),
                media: vec![Ssrcs::of(*id).video(0)],
            };
            if let Some(peer) = cx.peers.get_mut(id) {
                peer.report(&[limit], cx.out);
            }
        }
    }

    /// Shares `total` bits per second: whoever needs less than their part leaves the rest to the
    /// others.
    fn share(&mut self, total: u64) {
        let now = self.round;
        let sources = &self.sources;
        let needs = |viewer: &Viewer| {
            let of = |(id, feed): (&u32, &Feed)| {
                feed.target?;
                let source = sources.get(id)?;
                (0..LAYERS).find(|layer| source.offers(*layer)).map(|layer| u64::from(source.rate(layer, now)))
            };
            viewer.feeds.iter().filter_map(of).sum::<u64>() * 5 / 4
        };
        let mut all: Vec<(u64, u32)> = self.viewers.iter().map(|(id, viewer)| (needs(viewer), *id)).collect();
        all.retain(|(need, _)| *need > 0);
        all.sort_unstable();
        let (mut left, mut count) = (total, all.len() as u64);
        for (need, id) in all {
            let part = left / count.max(1);
            count -= 1;
            left -= need.min(part);
            if let Some(viewer) = self.viewers.get_mut(&id) {
                viewer.share = if need <= part { u32::MAX } else { part.min(MOST.into()) as u32 };
            }
        }
    }
}

/// Whose video this is, and in which quality.
fn seen(media: u32) -> Option<(u32, u8)> {
    let owner = Ssrcs::of(media);
    match owner.role(media)? {
        Role::Video(layer) => Some((owner.sound(), layer)),
        _ => None,
    }
}
