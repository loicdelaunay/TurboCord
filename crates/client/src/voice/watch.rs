//! The videos of the others: packets put back in order, what is missing asked for again, pictures
//! made whole. Still encrypted: [`super::driver`] has the keys, and the network.
//!
//! A picture is only given after all those before it. When one is lost for good, the next one given
//! is a whole one, which is asked for until it comes.

use super::MAX_PICTURE;
use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant},
};
use turbocord_model::{Snowflake, voice::Video};
use turbocord_rtp::{
    Arrivals, H264, H264_REPAIR, Holes, MAX_LAYERS, Packet, REPORT_EVERY, Rtcp, VIDEO_CLOCK, h264, read_repair, rtcp,
};

/// A picture waits for its packets that long: beyond, a whole one comes sooner.
const PATIENCE: Duration = Duration::from_millis(450);
/// What one video may keep: several very large pictures.
const MOST_BYTES: usize = 3 * MAX_PICTURE;
const MOST_PACKETS: usize = 4096;
/// Numbers of one person, and people who show something.
const MOST_LAYERS: usize = MAX_LAYERS as usize + 1;
const MOST_PEOPLE: usize = 256;
/// Between two requests for a whole picture, the first ones, then for someone who sends nothing.
const ASK_EVERY: Duration = Duration::from_millis(500);
const ASK_RARELY: Duration = Duration::from_secs(3);
const SOON: u32 = 6;
/// A new video begins with a whole picture by itself.
const FIRST_ASK: Duration = Duration::from_millis(250);
/// While one is arriving there is nothing to ask for, unless it takes for ever.
const WHOLE_WITHIN: Duration = Duration::from_secs(2);
const STILL: Duration = Duration::from_millis(150);
/// The end of a picture that does not come, with nothing behind to show that it is missing.
const TAIL: Duration = Duration::from_millis(60);
const TAILS: u32 = 5;
/// About how packets arrive.
const RECEPTION_EVERY: Duration = Duration::from_secs(1);
/// What encryption adds to the largest picture.
const EXTRA: usize = 1024;

pub(super) struct Watch {
    people: BTreeMap<Snowflake, Person>,
    layers: HashMap<u32, Layer>,
    /// The numbers of the packets sent again, and what they repair.
    repairs: HashMap<u32, u32>,
    arrivals: Arrivals,
    report: Instant,
    start: Instant,
    /// When to report on each video. `None` when nothing came since.
    reception: Option<Instant>,
    /// In the feedback, which has to name one.
    media: u32,
}

struct Person {
    size: (u32, u32),
    ssrcs: Vec<u32>,
    wanted: bool,
    /// The one whose pictures are given. Another one takes over at a whole picture.
    current: Option<u32>,
    last: Option<u32>,
    /// Since when a whole picture is awaited, when to ask for it, and how many times it was.
    awaiting: Option<(Instant, u32)>,
    /// Newer pictures come in this other quality, since then, and none was whole so far: what is
    /// shown may never go on.
    turning: Option<(Instant, u32)>,
}

struct Layer {
    user: Snowflake,
    holes: Holes,
    packets: BTreeMap<u64, Piece>,
    bytes: usize,
    /// The first packet of the next picture. `None` until a whole one comes.
    next: Option<u64>,
    tail: Option<(Instant, u32)>,
    /// A whole picture is arriving: since when, and its last packet so far.
    coming: Option<(Instant, Instant)>,
    count: Count,
}

struct Piece {
    timestamp: u32,
    marker: bool,
    payload: Vec<u8>,
}

/// For the reports that other clients expect.
#[derive(Default)]
struct Count {
    first: Option<u64>,
    received: u64,
    before: (u64, u64),
    transit: Option<i64>,
    jitter: f64,
    sent: Option<(u32, Instant)>,
}

/// A picture, encrypted as it was sent.
pub(super) struct Complete {
    pub user: Snowflake,
    pub timestamp: u32,
    pub data: Vec<u8>,
}

impl Layer {
    fn new(user: Snowflake) -> Self {
        Self {
            user,
            holes: Holes::new(PATIENCE),
            packets: BTreeMap::new(),
            bytes: 0,
            next: None,
            tail: None,
            coming: None,
            count: Count::default(),
        }
    }

    fn forget_before(&mut self, number: u64) {
        while let Some(first) = self.packets.first_entry().filter(|first| *first.key() < number) {
            self.bytes -= first.remove().payload.len();
        }
        self.holes.forget(number);
    }

    fn empty(&mut self) {
        self.packets.clear();
        self.holes.forget(u64::MAX);
        (self.bytes, self.next, self.tail, self.coming) = (0, None, None, None);
    }

    /// The end of the picture that begins there, if it is all here.
    fn end(&self, first: u64) -> End {
        let mut timestamp = None;
        let mut expected = first;
        for (number, piece) in self.packets.range(first..) {
            if *number != expected {
                break;
            }
            if *timestamp.get_or_insert(piece.timestamp) != piece.timestamp {
                // Another one begins, and this one was never finished.
                return End::Broken;
            }
            if piece.marker {
                return End::At(expected);
            }
            expected += 1;
        }
        let may_come = self.holes.highest().is_none_or(|highest| expected > highest) || self.holes.awaits(expected);
        if may_come { End::Waiting } else { End::Broken }
    }

    fn picture(&self, first: u64, last: u64) -> Option<Complete> {
        let pieces = || self.packets.range(first..=last).map(|(_, piece)| piece);
        let data = h264::join(pieces().map(|piece| piece.payload.as_slice()), MAX_PICTURE + EXTRA)?;
        Some(Complete { user: self.user, timestamp: pieces().next()?.timestamp, data })
    }

    /// The first whole picture that is all here, from `from` on.
    fn whole(&self, from: u64) -> Option<(u64, u64)> {
        let mut last = None;
        for (number, piece) in self.packets.range(from..) {
            if last != Some(piece.timestamp) && h264::begins_whole(&piece.payload) {
                last = Some(piece.timestamp);
                if let End::At(end) = self.end(*number) {
                    return Some((*number, end));
                }
            }
        }
        None
    }
}

enum End {
    At(u64),
    Waiting,
    /// It will never be there.
    Broken,
}

impl Count {
    fn receive(&mut self, number: u64, timestamp: u32, at: i64) {
        self.first = Some(self.first.map_or(number, |first| first.min(number)));
        self.received += 1;
        let transit = at * i64::from(VIDEO_CLOCK) / 1_000_000 - i64::from(timestamp);
        if let Some(before) = self.transit.replace(transit) {
            let shift = f64::from((transit - before) as i32).abs();
            if shift < f64::from(VIDEO_CLOCK) {
                self.jitter += (shift - self.jitter) / 16.;
            }
        }
    }

    fn report(&mut self, ssrc: u32, highest: Option<u64>, now: Instant) -> Option<rtcp::Report> {
        let (first, highest) = (self.first?, highest?);
        let expected = highest.saturating_sub(first) + 1;
        let (before, received) = std::mem::replace(&mut self.before, (expected, self.received));
        if self.received == received {
            return None;
        }
        let (asked, came) = (expected.saturating_sub(before), self.received - received);
        let lost_now = (asked.saturating_sub(came) * 256).checked_div(asked).unwrap_or_default().min(255) as u8;
        let (last_sent, delay) = self
            .sent
            .map_or((0, 0), |(sent, at)| (sent, (now.saturating_duration_since(at).as_secs_f64() * 65_536.) as u32));
        Some(rtcp::Report {
            ssrc,
            lost_now,
            lost: (expected as i64 - self.received as i64).clamp(-0x80_0000, 0x7F_FFFF) as i32,
            highest: highest.wrapping_sub(0x1_0000) as u32,
            jitter: self.jitter as u32,
            last_sent,
            delay,
        })
    }
}

impl Watch {
    pub fn new(now: Instant) -> Self {
        Self {
            people: BTreeMap::new(),
            layers: HashMap::new(),
            repairs: HashMap::new(),
            arrivals: Arrivals::new(now),
            report: now,
            start: now,
            reception: None,
            media: 0,
        }
    }

    /// Operation 12: what someone shows, or that they do not any more. `wanted` is what we asked
    /// for so far.
    pub fn announce(&mut self, user: Snowflake, video: &Video, wanted: bool, now: Instant) {
        let shown = video.streams.iter().filter(|stream| stream.active != Some(false));
        let all = shown.clone().filter_map(|stream| Some((stream.ssrc?, stream.rtx_ssrc)));
        let all = all.chain((video.video_ssrc != 0).then_some((video.video_ssrc, video.rtx_ssrc)));
        let mut ssrcs: Vec<(u32, u32)> = Vec::new();
        for (ssrc, repair) in all.filter(|(ssrc, _)| *ssrc != 0) {
            if ssrcs.len() < MOST_LAYERS && !ssrcs.iter().any(|(known, _)| *known == ssrc) {
                ssrcs.push((ssrc, repair.unwrap_or(ssrc.wrapping_add(1))));
            }
        }
        // The number of someone else is not theirs to take.
        ssrcs.retain(|(ssrc, _)| self.layers.get(ssrc).is_none_or(|layer| layer.user == user));
        if ssrcs.is_empty() {
            return self.forget(user);
        }
        if self.people.len() >= MOST_PEOPLE && !self.people.contains_key(&user) {
            return;
        }
        let size =
            |s: &turbocord_model::voice::Stream| s.max_resolution.as_ref().map_or((0, 0), |r| (r.width, r.height));
        let size = shown.map(size).max().unwrap_or_default();
        let ssrcs_only: Vec<u32> = ssrcs.iter().map(|(ssrc, _)| *ssrc).collect();
        self.layers.retain(|ssrc, layer| layer.user != user || ssrcs_only.contains(ssrc));
        self.repairs.retain(|_, ssrc| self.layers.contains_key(ssrc));
        for (ssrc, repair) in ssrcs {
            self.layers.entry(ssrc).or_insert_with(|| Layer::new(user));
            self.repairs.insert(repair, ssrc);
        }
        let new =
            Person { size, ssrcs: Vec::new(), wanted: false, current: None, last: None, awaiting: None, turning: None };
        let person = self.people.entry(user).or_insert(new);
        person.size = size;
        person.current = person.current.filter(|ssrc| ssrcs_only.contains(ssrc));
        person.turning = person.turning.filter(|(_, ssrc)| ssrcs_only.contains(ssrc));
        person.ssrcs = ssrcs_only;
        self.want(user, wanted, now);
    }

    pub fn forget(&mut self, user: Snowflake) {
        self.people.remove(&user);
        self.layers.retain(|_, layer| layer.user != user);
        self.repairs.retain(|_, ssrc| self.layers.contains_key(ssrc));
    }

    /// Whether we asked for the video of someone.
    pub fn want(&mut self, user: Snowflake, wanted: bool, now: Instant) {
        let Some(person) = self.people.get_mut(&user) else { return };
        if std::mem::replace(&mut person.wanted, wanted) == wanted {
            return;
        }
        (person.current, person.last, person.turning) = (None, None, None);
        person.awaiting = wanted.then_some((now + FIRST_ASK, 0));
        for ssrc in &person.ssrcs {
            if let Some(layer) = self.layers.get_mut(ssrc) {
                layer.empty();
            }
        }
    }

    /// The size of the video of someone, once they show one.
    pub fn size(&self, user: Snowflake) -> Option<(u32, u32)> {
        self.people.get(&user).map(|person| person.size)
    }

    /// Their numbers: `(ssrc, whose)`.
    pub fn ssrcs(&self) -> impl Iterator<Item = (u32, Snowflake)> {
        self.people.iter().flat_map(|(user, person)| person.ssrcs.iter().map(|ssrc| (*ssrc, *user)))
    }

    /// Their pictures cannot be shown any more: goes on from a whole one.
    pub fn broken(&mut self, user: Snowflake, now: Instant) {
        let Some(person) = self.people.get_mut(&user).filter(|person| person.wanted) else { return };
        for ssrc in &person.ssrcs {
            if let Some(layer) = self.layers.get_mut(ssrc) {
                layer.next = None;
            }
        }
        // As often as they say, which may be for each picture.
        if person.awaiting.is_none() {
            person.awaiting = Some((now, 0));
        }
    }

    /// A packet. Returns whether [`Self::take`] may have something new to give, and of which video.
    pub fn receive(&mut self, packet: &Packet, now: Instant) -> Option<u32> {
        let header = packet.header;
        let repaired = self.repairs.get(&header.ssrc).copied().filter(|_| header.payload_type == H264_REPAIR);
        let ssrc = repaired.unwrap_or(header.ssrc);
        let layer = self.layers.get_mut(&ssrc).filter(|_| repaired.is_some() || header.payload_type == H264)?;
        if let Some(sequence) = packet.extensions.transport_sequence {
            self.arrivals.receive(sequence, now);
            self.media = ssrc;
        }
        let person = self.people.get_mut(&layer.user).filter(|person| person.wanted)?;
        let (sequence, payload) =
            if repaired.is_some() { read_repair(packet.payload)? } else { (header.sequence, packet.payload) };
        if payload.is_empty() {
            return None;
        }
        let highest = layer.holes.highest();
        let came =
            if repaired.is_some() { layer.holes.repair(sequence, now)? } else { layer.holes.receive(sequence, now)? };
        if came.restarted && highest.is_some() {
            layer.empty();
        }
        if came.restarted {
            layer.count = Count::default();
        }
        let at = now.saturating_duration_since(self.start).as_micros() as i64;
        self.reception.get_or_insert(now + RECEPTION_EVERY);
        layer.count.receive(came.number, header.timestamp, at);
        if layer.next.is_some_and(|next| came.number < next) {
            return None;
        }
        let newer = |last: u32| header.timestamp.wrapping_sub(last).cast_signed() > 0;
        if person.current.is_some_and(|current| current != ssrc) && person.last.is_some_and(newer) {
            person.turning.get_or_insert((now, ssrc));
        }
        layer.bytes += payload.len();
        if h264::begins_whole(payload) {
            layer.coming.get_or_insert((now, now));
        }
        if let Some((_, last)) = &mut layer.coming {
            *last = now;
        }
        let piece = Piece { timestamp: header.timestamp, marker: header.marker, payload: payload.to_vec() };
        layer.packets.insert(came.number, piece);
        if layer.bytes > MOST_BYTES || layer.packets.len() > MOST_PACKETS {
            // Nobody honest keeps so much waiting.
            layer.empty();
            person.awaiting.get_or_insert((now, 0));
            return None;
        }
        let last = highest.is_none_or(|highest| came.number > highest);
        if last {
            layer.tail = (!header.marker).then_some((now + TAIL, 0));
        }
        // Nothing can be complete otherwise.
        (header.marker || !last).then_some(ssrc)
    }

    /// The next picture of a video, once it is all here and those before it were given.
    pub fn take(&mut self, ssrc: u32, now: Instant) -> Option<Complete> {
        let layer = self.layers.get_mut(&ssrc)?;
        let person = self.people.get_mut(&layer.user)?;
        let is_current = person.current == Some(ssrc);
        if let Some(first) = layer.next.filter(|_| is_current) {
            match layer.end(first) {
                End::At(last) => {
                    let made = layer.picture(first, last);
                    layer.forget_before(last + 1);
                    layer.next = Some(last + 1);
                    if let Some(made) = made {
                        person.last = Some(made.timestamp);
                        // It goes on after all.
                        (person.awaiting, person.turning) = (None, None);
                        return Some(made);
                    }
                    layer.next = None;
                }
                End::Waiting => {}
                End::Broken => layer.next = None,
            }
        }
        // A whole one further on is as good, and here already.
        let from = layer.next.map_or(0, |next| next + 1);
        let found = layer.whole(from);
        let newer = |timestamp: u32| {
            is_current || person.last.is_none_or(|last| timestamp.wrapping_sub(last).cast_signed() > 0)
        };
        if let Some((first, last)) = found {
            let made = layer.picture(first, last).filter(|made| h264::is_whole(&made.data) && newer(made.timestamp));
            layer.forget_before(last + 1);
            if let Some(made) = made {
                (layer.next, layer.coming) = (Some(last + 1), None);
                person.last = Some(made.timestamp);
                (person.awaiting, person.turning) = (None, None);
                if let Some(former) = person.current.replace(ssrc).filter(|former| *former != ssrc)
                    && let Some(former) = self.layers.get_mut(&former)
                {
                    former.empty();
                }
                return Some(made);
            }
        }
        if layer.next.is_none() && is_current && person.wanted {
            person.awaiting.get_or_insert((now, 0));
        }
        None
    }

    pub fn hear(&mut self, message: &Rtcp, now: Instant) {
        if let Rtcp::SenderReport { ssrc, sent, .. } = message
            && let Some(layer) = self.layers.get_mut(ssrc)
        {
            layer.count.sent = Some(((sent.ntp >> 16) as u32, now));
        }
    }

    /// What to tell the server now, as from `sender`. `lost` receives the videos where something was
    /// given up, for [`Self::take`] to look further.
    pub fn tick(&mut self, sender: u32, round_trip: Duration, now: Instant, lost: &mut Vec<u32>) -> Vec<Rtcp> {
        let mut out = Vec::new();
        for person in self.people.values_mut().filter(|person| person.wanted) {
            for ssrc in &person.ssrcs {
                let Some(layer) = self.layers.get_mut(ssrc) else { continue };
                // Only of the one shown, or of the one that may be.
                if person.current.is_some_and(|current| current != *ssrc) {
                    layer.holes.forget(layer.packets.keys().next().copied().unwrap_or(u64::MAX));
                }
                let had = layer.holes.next().is_some_and(|at| at <= now);
                let mut missing = layer.holes.due(now, round_trip);
                if had && layer.next.is_some_and(|next| matches!(layer.end(next), End::Broken)) {
                    lost.push(*ssrc);
                }
                if let Some((at, count)) = layer.tail.filter(|(at, _)| *at <= now) {
                    layer.tail = (count + 1 < TAILS).then_some((at.max(now) + 2 * TAIL, count + 1));
                    missing.extend(layer.holes.highest().map(|highest| (highest + 1) as u16));
                }
                if !missing.is_empty() {
                    out.push(Rtcp::Nack { sender, media: *ssrc, lost: missing });
                }
            }
            if person.turning.is_some_and(|(since, _)| since + PATIENCE <= now) {
                person.awaiting.get_or_insert((now, 0));
            }
            let coming = |ssrc: &u32| self.layers.get(ssrc).and_then(|layer| layer.coming);
            let arrives = person.ssrcs.iter().filter_map(coming).any(|(since, last)| {
                now.saturating_duration_since(since) < WHOLE_WITHIN && now.saturating_duration_since(last) < STILL
            });
            if let Some((at, _)) = person.awaiting.as_mut().filter(|(at, _)| arrives && *at <= now) {
                *at = now + STILL;
            }
            if let Some((at, count)) = person.awaiting.filter(|(at, _)| *at <= now) {
                person.awaiting = Some((at.max(now) + if count < SOON { ASK_EVERY } else { ASK_RARELY }, count + 1));
                let turning = person.turning.map(|(_, ssrc)| ssrc);
                let media = turning.or(person.current).or(person.ssrcs.first().copied());
                out.extend(media.map(|media| Rtcp::Pli { sender, media }));
            }
        }
        if !self.arrivals.is_empty() && self.report <= now {
            self.report = now + REPORT_EVERY;
            out.extend(self.arrivals.report(sender, self.media));
        }
        if self.reception.take_if(|at| *at <= now).is_some() {
            let report = |(ssrc, layer): (&u32, &mut Layer)| layer.count.report(*ssrc, layer.holes.highest(), now);
            let reports: Vec<_> = self.layers.iter_mut().filter_map(report).collect();
            if !reports.is_empty() {
                out.push(Rtcp::ReceiverReport { ssrc: sender, reports });
            }
        }
        out
    }

    /// When [`Self::tick`] will have something to do. `None` while nothing is watched.
    pub fn deadline(&self) -> Option<Instant> {
        let mut next = self.reception;
        let mut at = |instant: Option<Instant>| next = [next, instant].into_iter().flatten().min();
        at((!self.arrivals.is_empty()).then_some(self.report));
        for person in self.people.values().filter(|person| person.wanted) {
            at(person.awaiting.map(|(at, _)| at));
            at(person.turning.filter(|_| person.awaiting.is_none()).map(|(since, _)| since + PATIENCE));
            for layer in person.ssrcs.iter().filter_map(|ssrc| self.layers.get(ssrc)) {
                at(layer.holes.next());
                at(layer.tail.map(|(at, _)| at));
            }
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::{super::show::Show, *};
    use crate::voice::{VideoFormat, VoiceEvent};
    use turbocord_model::voice::Stream;
    use turbocord_rtp::Header;

    const FORMAT: VideoFormat = VideoFormat { width: 1280, height: 720, framerate: 30, bitrate: 2_000_000 };
    const THEM: Snowflake = Snowflake(7);

    struct Draws(u32);

    impl Draws {
        fn next(&mut self, below: u32) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) % below
        }
    }

    fn picture(number: u32, whole: bool, size: usize) -> Vec<u8> {
        let mut out = Vec::new();
        if whole {
            out.extend([0, 0, 0, 1, 0x67, 1, 2, 3, 0, 0, 0, 1, 0x68, 4]);
        }
        out.extend([0, 0, 0, 1, if whole { 0x65 } else { 0x41 }]);
        out.extend(number.to_be_bytes().map(|b| b | 0x80));
        out.extend((0..size).map(|i| (i as u32 * number) as u8 | 1));
        out
    }

    /// What someone films on one side of a line and what is given on the other, without a clock.
    struct Trial {
        given: Vec<(u32, bool)>,
        made: u32,
        /// The longest time without a new picture, in milliseconds.
        frozen: u64,
        packets: u32,
        /// The last thing said of how they arrive, to other clients.
        report: rtcp::Report,
    }

    /// Pictures for so many seconds, on a line that loses `lost` packets in a hundred each way and
    /// takes from 20 to 40 ms.
    fn film(seconds: u64, lost: u32, seed: u32) -> Trial {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let given = [Stream { rid: "100".into(), ssrc: Some(1000), rtx_ssrc: Some(1001), ..Default::default() }];
        let (mut show, mut watch) = (Show::new(&given, true, start).unwrap(), Watch::new(start));
        show.publish(&[FORMAT]);
        watch.announce(THEM, &show.announcement(999), true, start);
        assert_eq!(watch.size(THEM), Some((1280, 720)));
        let mut draws = Draws(seed);
        let mut line = |now: u64| (draws.next(100) >= lost).then(|| now + 20 + u64::from(draws.next(20)));
        let (mut down, mut up) = (Vec::<(u64, Vec<u8>)>::new(), Vec::<(u64, Vec<u8>)>::new());
        let mut trial = Trial { given: Vec::new(), made: 0, frozen: 0, packets: 0, report: rtcp::Report::default() };
        let (mut whole, mut last, mut buffer) = (true, 0, Vec::new());
        for ms in 0..seconds * 1000 {
            let now = at(ms);
            if ms % 33 == 0 {
                trial.made += 1;
                let whole = std::mem::take(&mut whole);
                if show.takes(0, whole, now) {
                    let data = picture(trial.made, whole, if whole { 60_000 } else { 7000 });
                    show.add(0, trial.made * 3000, h264::split(&data, h264::MAX_PAYLOAD), whole);
                }
            }
            for message in show.tick(now) {
                let mut bytes = Vec::new();
                message.write(&mut bytes);
                down.extend(line(ms).map(|arrival| (arrival, bytes)));
            }
            while show.next(now, &mut buffer) {
                trial.packets += 1;
                down.extend(line(ms).map(|arrival| (arrival, buffer.clone())));
            }
            whole |= show.events(now).iter().any(|e| matches!(e, VoiceEvent::KeyframeWanted { .. }));
            let mut ready = Vec::new();
            down.extract_if(.., |(arrival, _)| *arrival <= ms).for_each(|(_, packet)| {
                if packet[1] == 200 {
                    return rtcp::read(&packet).for_each(|message| watch.hear(&message, now));
                }
                ready.extend(watch.receive(&Packet::read(&packet).unwrap(), now));
            });
            for message in watch.tick(5, Duration::from_millis(60), now, &mut ready) {
                if let Rtcp::ReceiverReport { reports, .. } = &message {
                    trial.report = reports[0];
                }
                let mut bytes = Vec::new();
                message.write(&mut bytes);
                up.extend(line(ms).map(|arrival| (arrival, bytes)));
            }
            for ssrc in ready {
                while let Some(complete) = watch.take(ssrc, now) {
                    let number = complete.timestamp / 3000;
                    let is_whole = h264::is_whole(&complete.data);
                    let size = if is_whole { 60_000 } else { 7000 };
                    assert!(complete.data == picture(number, is_whole, size), "picture {number} is damaged");
                    trial.given.push((number, is_whole));
                    if trial.given.len() > 1 {
                        trial.frozen = trial.frozen.max(ms - last);
                    }
                    last = ms;
                }
            }
            up.extract_if(.., |(arrival, _)| *arrival <= ms).for_each(|(_, packet)| {
                rtcp::read(&packet).for_each(|message| show.hear(&message, now));
            });
        }
        let all = &trial.given;
        assert!(all[0].1 && all.windows(2).all(|w| w[0].0 < w[1].0 && (w[0].0 + 1 == w[1].0 || w[1].1)));
        trial
    }

    #[test]
    fn everything_arrives_on_a_good_line() {
        let trial = film(20, 0, 1);
        // The last ones are still on their way.
        assert!(trial.given.len() as u32 >= trial.made - 3, "{} of {}", trial.given.len(), trial.made);
        assert!(trial.frozen < 150, "{} ms", trial.frozen);
        let rtcp::Report { ssrc, lost, highest, jitter, last_sent, .. } = trial.report;
        // The last packet of a pause leaves twice, and does not count.
        assert!((trial.packets - 200..=trial.packets).contains(&highest), "{highest} of {}", trial.packets);
        // Those overtaken when it was written are not there yet.
        assert!(ssrc == 1000 && lost.abs() <= 8 && last_sent != 0 && jitter < 90 * 25, "{:?}", trial.report);
    }

    #[test]
    fn losses_freeze_the_picture_for_a_moment_at_most() {
        for seed in 1..=5 {
            let trial = film(20, 2, seed);
            let skipped = trial.made - trial.given.len() as u32;
            println!("2 %: {skipped} skipped of {}, frozen {} ms", trial.made, trial.frozen);
            assert!(skipped <= 6 && trial.frozen < 400, "{skipped} skipped, frozen {} ms", trial.frozen);
        }
        for seed in 1..=3 {
            let trial = film(20, 10, seed);
            println!("10 %: {} given of {}, frozen {} ms", trial.given.len(), trial.made, trial.frozen);
            assert!(trial.given.len() as u32 > trial.made / 3 && trial.frozen < 3000);
        }
    }

    /// Nothing follows the last picture of a screen that stands still: its end must arrive all the same.
    #[test]
    fn the_last_packet_is_not_lost_for_ever() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let given = [Stream { rid: "100".into(), ssrc: Some(1000), ..Default::default() }];
        let (mut show, mut watch) = (Show::new(&given, true, start).unwrap(), Watch::new(start));
        show.publish(&[FORMAT]);
        watch.announce(THEM, &show.announcement(999), true, start);
        let data = picture(1, true, 5000);
        assert!(show.takes(0, true, start));
        show.add(0, 3000, h264::split(&data, h264::MAX_PAYLOAD), true);
        let (mut buffer, mut lost, mut seen) = (Vec::new(), 0, 0);
        for ms in 0..2000 {
            let mut ready = Vec::new();
            show.tick(at(ms));
            while show.next(at(ms), &mut buffer) {
                let packet = Packet::read(&buffer).unwrap();
                if packet.header.marker && lost == 0 {
                    lost += 1;
                    continue;
                }
                ready.extend(watch.receive(&packet, at(ms)));
            }
            for message in watch.tick(5, Duration::from_millis(60), at(ms), &mut ready) {
                show.hear(&message, at(ms));
            }
            for ssrc in ready {
                seen += u32::from(watch.take(ssrc, at(ms)).is_some());
            }
        }
        assert_eq!((lost, seen), (1, 1));
        // Then there is nothing to do any more, on either side.
        assert_eq!((show.deadline(), watch.deadline()), (None, None));
    }

    /// The server goes on with the other quality, and the beginning of its first picture is lost: what
    /// was shown will never go on, and nothing of the other can be shown.
    #[test]
    fn a_change_of_quality_that_goes_wrong_freezes_nothing() {
        for lost in [false, true] {
            let start = Instant::now();
            let mut watch = Watch::new(start);
            let stream = |ssrc| Stream { ssrc: Some(ssrc), rtx_ssrc: Some(ssrc + 1), ..Default::default() };
            let video = Video { streams: vec![stream(10), stream(20)], ..Default::default() };
            watch.announce(THEM, &video, true, start);
            let (mut sequences, mut asked, mut given) = ([0u16; 2], Vec::new(), Vec::new());
            let mut due = false;
            for ms in 0..4000 {
                let now = start + Duration::from_millis(ms);
                let mut ready = Vec::new();
                if ms % 33 == 0 {
                    let number = ms as u32 / 33 + 1;
                    // The other quality comes after half a second.
                    let layer = usize::from(number > 15);
                    let whole = number == 1 || number == 16 || std::mem::take(&mut due);
                    let packets = h264::split(&picture(number, whole, 3000), h264::MAX_PAYLOAD);
                    let last = packets.len() - 1;
                    for (i, payload) in packets.iter().enumerate() {
                        let sequence = sequences[layer];
                        sequences[layer] += 1;
                        if lost && number == 16 && i == 0 {
                            continue;
                        }
                        let ssrc = [10, 20][layer];
                        let header =
                            Header { marker: i == last, payload_type: H264, sequence, timestamp: number * 3000, ssrc };
                        ready.extend(watch.receive(&Packet { header, payload, ..Default::default() }, now));
                    }
                }
                for message in watch.tick(5, Duration::from_millis(60), now, &mut ready) {
                    if let Rtcp::Pli { media, .. } = message {
                        asked.push((ms, media));
                        due = true;
                    }
                }
                for ssrc in ready {
                    while let Some(complete) = watch.take(ssrc, now) {
                        given.push((ms, complete.timestamp / 3000));
                    }
                }
            }
            let frozen = given.windows(2).map(|w| w[1].0 - w[0].0).max().unwrap();
            if lost {
                assert!(asked.len() == 1 && asked[0].1 == 20 && frozen < 800, "{asked:?}, frozen {frozen} ms");
            } else {
                assert!(asked.is_empty() && frozen < 50, "{asked:?}, frozen {frozen} ms");
            }
            assert_eq!(given.last().unwrap().1, 122, "{lost}");
        }
    }

    #[test]
    fn nothing_is_kept_of_what_nobody_wants_nor_too_much_of_the_rest() {
        let now = Instant::now();
        let mut watch = Watch::new(now);
        let stream = |ssrc| Stream { ssrc: Some(ssrc), rtx_ssrc: Some(ssrc + 1), ..Default::default() };
        let video = |ssrcs: &[u32]| Video { streams: ssrcs.iter().map(|s| stream(*s)).collect(), ..Default::default() };
        watch.announce(THEM, &video(&[10, 20, 30, 40, 50]), false, now);
        assert!(watch.ssrcs().count() <= MOST_LAYERS);
        let mut state = Draws(9);
        let mut receive = |watch: &mut Watch, ssrc: u32, payload: &[u8]| {
            let header = Header {
                payload_type: [H264, H264_REPAIR][state.next(2) as usize],
                sequence: state.next(3000) as u16,
                timestamp: state.next(5),
                marker: state.next(9) == 0,
                ssrc,
            };
            let ready = watch.receive(&Packet { header, payload, ..Default::default() }, now);
            ready.map(|ssrc| watch.take(ssrc, now).is_some())
        };
        assert_eq!(receive(&mut watch, 10, &[0x65, 1]), None);
        assert!(watch.layers.values().all(|layer| layer.packets.is_empty()));
        // The numbers of someone cannot be taken by someone else.
        watch.announce(Snowflake(8), &video(&[10, 11]), true, now);
        assert_eq!(watch.layers[&10].user, THEM);
        watch.want(THEM, true, now);
        let noise = [&[0x65; 1100][..], &[0x1C, 0x85, 1], &[0x1C, 5, 1], &[0x1C, 0x45, 1], &[24, 0, 1, 0x67], &[0; 9]];
        for i in 0..60_000 {
            receive(&mut watch, 10 + i as u32 % 3 * 10, noise[i % noise.len()]);
            let layer = &watch.layers[&10];
            assert!(layer.bytes <= MOST_BYTES + 1100 && layer.packets.len() <= MOST_PACKETS);
        }
        // The end of it forgets everything.
        watch.announce(THEM, &Video::default(), true, now);
        assert!(watch.size(THEM).is_none() && watch.layers.values().all(|layer| layer.user != THEM));
    }
}
