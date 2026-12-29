//! Our video on its way out: cut into packets, spread over time, sent again when it was lost, and
//! how much of it the network carries. No network and no key here: [`super::driver`] has them.

use super::{MAX_LAYERS, VideoFormat, VoiceEvent};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use turbocord_model::voice::{Resolution, Stream, Video, Wants};
use turbocord_rtp::{
    Estimator, Extensions, H264, H264_REPAIR, Header, OVERHEAD, Pacer, Packet, PlayoutDelay, Recent, Rid, Rtcp, rtcp,
    write_repair,
};

/// Names of the qualities, as everywhere on Discord (U).
pub(super) const NAMES: [&str; MAX_LAYERS] = ["100", "50"];

/// Packets kept to be sent again: two seconds in good quality, or one very large picture.
const KEPT: usize = 1024;
/// A picture that would wait longer behind the others is not sent at all.
const LATE: Duration = Duration::from_millis(400);
/// While a whole one is leaving, which takes longer: to drop what follows would ask for another one.
const LATE_BEHIND_WHOLE: Duration = Duration::from_millis(1500);
/// Asked of the encoder no more often than this, for each quality.
const WHOLE_EVERY: Duration = Duration::from_secs(1);
/// Where to begin, before knowing anything of the network, and the least worth sending.
const FIRST: u32 = 1_000_000;
const LEAST: u32 = 100_000;
/// Through a tunnel, where every packet goes in order through HTTPS, and one late packet delays the
/// sound behind it. The server has the same limit in the other direction.
const THROUGH_TUNNEL: u32 = 1_500_000;
/// Of what is sent, what is not picture: headers, seal, packets sent again.
const OVERHEAD_PART: f64 = 0.92;
/// A change of rate worth telling.
const NOTABLE: f64 = 0.06;
/// The same packet again, no more often than this.
const AGAIN: Duration = Duration::from_millis(30);
/// Nothing follows the last packet of a picture: nobody would know that it was lost.
const TAIL: Duration = Duration::from_millis(100);
const REPORT_EVERY: Duration = Duration::from_secs(1);

pub(super) struct Show {
    layers: Vec<Layer>,
    formats: Vec<VideoFormat>,
    /// A shared screen, as opposed to a camera.
    screen: bool,
    queue: VecDeque<(usize, u64, bool)>,
    /// Bytes in `queue`.
    waiting: usize,
    /// The last packet of the last whole picture, until it leaves.
    whole: Option<(usize, u64)>,
    pacer: Pacer,
    repairs: Pacer,
    estimator: Estimator,
    tunneled: bool,
    /// What the server says that the others can receive.
    limit: Option<u32>,
    told: Option<u32>,
    /// Whether anything was said of what the network carries.
    informed: bool,
    wanted: [bool; MAX_LAYERS],
    wanted_told: bool,
    report: Instant,
}

/// One quality.
struct Layer {
    ssrc: u32,
    repair: u32,
    next: u64,
    repairs: u16,
    recent: Recent<Kept>,
    /// Nothing can be shown before the next whole picture.
    broken: bool,
    /// One was asked for: by whoever watches, or because of that.
    asked: bool,
    told: Option<Instant>,
    /// The last packet and when it left, until it did twice.
    tail: Option<(Instant, u64)>,
    sent: rtcp::Sent,
}

struct Kept {
    marker: bool,
    timestamp: u32,
    payload: Vec<u8>,
    left: Option<Instant>,
}

impl Show {
    /// With the numbers that the server gave. `None` when it gave none: no video may be sent.
    pub fn new(given: &[Stream], screen: bool, now: Instant) -> Option<Self> {
        let layer = |stream: &Stream| {
            let ssrc = stream.ssrc.filter(|ssrc| *ssrc != 0)?;
            Some(Layer {
                ssrc,
                repair: stream.rtx_ssrc.unwrap_or(ssrc.wrapping_add(1)),
                next: 0x1_0000,
                repairs: 0,
                recent: Recent::new(KEPT),
                broken: true,
                asked: false,
                told: None,
                tail: None,
                sent: rtcp::Sent::default(),
            })
        };
        // In the order of our offer, whatever that of the answer.
        let named =
            |name: &&str| given.iter().find(|s| s.rid == **name).or(given.first().filter(|_| *name == NAMES[0]));
        let count = if screen { 1 } else { MAX_LAYERS };
        let layers: Vec<Layer> = NAMES[..count].iter().map_while(|name| named(name).and_then(layer)).collect();
        (!layers.is_empty()).then(|| Self {
            layers,
            formats: Vec::new(),
            screen,
            queue: VecDeque::new(),
            waiting: 0,
            whole: None,
            pacer: Pacer::new(now),
            repairs: Pacer::new(now),
            estimator: Estimator::new(FIRST, LEAST, FIRST, now),
            tunneled: false,
            limit: None,
            told: None,
            informed: false,
            wanted: [true; MAX_LAYERS],
            wanted_told: true,
            report: now,
        })
    }

    /// Begins, changes or ends, with no format at all.
    pub fn publish(&mut self, formats: &[VideoFormat]) {
        self.formats = formats.iter().copied().take(self.layers.len()).collect();
        for layer in self.layers.iter_mut().skip(self.formats.len()) {
            (layer.broken, layer.asked, layer.tail) = (true, false, None);
            layer.recent.clear();
        }
        if self.formats.is_empty() {
            self.queue.clear();
            (self.waiting, self.whole) = (0, None);
        }
        self.bound();
    }

    /// The most the network is worth trying.
    fn bound(&mut self) {
        if self.formats.is_empty() {
            return;
        }
        let most: u32 = self.formats.iter().map(|f| f.bitrate).fold(0, u32::saturating_add);
        let most = (f64::from(most) / OVERHEAD_PART) as u32;
        self.estimator.set_most(if self.tunneled { most.min(THROUGH_TUNNEL) } else { most });
    }

    pub fn set_tunneled(&mut self, tunneled: bool) {
        if std::mem::replace(&mut self.tunneled, tunneled) != tunneled {
            self.bound();
        }
    }

    /// Operation 12: what we show right now, even if that is nothing.
    pub fn announcement(&self, sound: u32) -> Video {
        let streams = self.layers.iter().zip(&self.formats).zip(NAMES).map(|((layer, format), name)| Stream {
            kind: Some("video".into()),
            rid: name.into(),
            quality: name.parse().unwrap_or(100),
            active: Some(true),
            ssrc: Some(layer.ssrc),
            rtx_ssrc: Some(layer.repair),
            max_bitrate: Some(format.bitrate),
            max_framerate: Some(format.framerate),
            max_resolution: Some(Resolution { kind: "fixed".into(), width: format.width, height: format.height }),
        });
        let streams: Vec<_> = streams.collect();
        let first = self.layers.first().filter(|_| !streams.is_empty());
        Video {
            user_id: None,
            audio_ssrc: sound,
            video_ssrc: first.map_or(0, |layer| layer.ssrc),
            rtx_ssrc: Some(first.map_or(0, |layer| layer.repair)),
            streams,
        }
    }

    /// The qualities that are worth encoding, one bit for each.
    pub fn taken(&self) -> u8 {
        (0..self.formats.len()).filter(|index| self.wanted[*index]).fold(0, |all, index| all | 1 << index)
    }

    /// Whether a picture may leave: of a quality that was announced and that somebody watches, not
    /// too late, and not after a hole. Asks for a whole one otherwise.
    pub fn takes(&mut self, index: usize, whole: bool, now: Instant) -> bool {
        if index >= self.formats.len() || !self.wanted[index] {
            return false;
        }
        let patience = if self.whole.is_some() { LATE_BEHIND_WHOLE } else { LATE };
        let late = now + patience < self.pacer.when(self.pace()) + self.time(self.waiting);
        let layer = &mut self.layers[index];
        if late || (layer.broken && !whole) {
            (layer.broken, layer.asked) = (true, true);
            return false;
        }
        true
    }

    /// A picture, encrypted and cut.
    pub fn add(&mut self, index: usize, timestamp: u32, payloads: Vec<Vec<u8>>, whole: bool) {
        let Some(layer) = self.layers.get_mut(index) else { return };
        if whole {
            (layer.broken, layer.asked) = (false, false);
        }
        let count = payloads.len();
        for (i, payload) in payloads.into_iter().enumerate() {
            self.waiting += payload.len();
            self.queue.push_back((index, layer.next, false));
            layer.recent.put(layer.next, Kept { marker: i + 1 == count, timestamp, payload, left: None });
            layer.next += 1;
        }
        if whole {
            self.whole = Some((index, layer.next - 1));
        }
    }

    /// One could not be made: those that follow need it.
    pub fn failed(&mut self, index: usize) {
        if let Some(layer) = self.layers.get_mut(index) {
            (layer.broken, layer.asked) = (true, true);
        }
    }

    /// Above what the encoder is told, for a whole picture not to take a second.
    fn pace(&self) -> u32 {
        self.estimator.rate().saturating_mul(5) / 2
    }

    fn time(&self, bytes: usize) -> Duration {
        Duration::from_secs_f64(bytes as f64 * 8. / f64::from(self.pace().max(LEAST)))
    }

    /// Writes the next packet that may leave now, not sealed yet.
    pub fn next(&mut self, now: Instant, out: &mut Vec<u8>) -> bool {
        let pace = self.pace();
        while !self.queue.is_empty() && self.pacer.may(pace, now) {
            let Some((index, number, repair)) = self.queue.pop_front() else { return false };
            let count = self.formats.len();
            let Some(layer) = self.layers.get_mut(index) else { continue };
            let Some(kept) = layer.recent.get_mut(number) else { continue };
            self.whole.take_if(|last| *last == (index, number));
            if !repair {
                self.waiting = self.waiting.saturating_sub(kept.payload.len());
            }
            kept.left = Some(now);
            let size = kept.payload.len() + 40 + OVERHEAD;
            let again = repair.then(|| write_repair(number as u16, &kept.payload));
            let rid = (count > 1).then(|| Rid::new(NAMES[index])).flatten();
            let extensions = Extensions {
                transport_sequence: Some(self.estimator.send(size, now)),
                // Without it, Discord drops the packet (U).
                playout_delay: Some(PlayoutDelay::default()),
                content_type: self.screen.then_some(1),
                rid: rid.filter(|_| !repair),
                repaired_rid: rid.filter(|_| repair),
                ..Default::default()
            };
            let (ssrc, payload_type, sequence) = if repair {
                layer.repairs = layer.repairs.wrapping_add(1);
                (layer.repair, H264_REPAIR, layer.repairs)
            } else {
                layer.tail = Some((now, number));
                layer.sent.packets = layer.sent.packets.wrapping_add(1);
                layer.sent.bytes = layer.sent.bytes.wrapping_add(kept.payload.len() as u32);
                layer.sent.rtp = kept.timestamp;
                (layer.ssrc, H264, number as u16)
            };
            let header = Header { marker: kept.marker, payload_type, sequence, timestamp: kept.timestamp, ssrc };
            self.pacer.spend(size);
            out.clear();
            Packet { header, extensions, payload: again.as_ref().unwrap_or(&kept.payload) }.write(out);
            return true;
        }
        false
    }

    /// What the server says of our packets.
    pub fn hear(&mut self, message: &Rtcp, now: Instant) {
        match message {
            Rtcp::Feedback(feedback) => {
                self.estimator.hear(feedback, now);
                self.informed = true;
            }
            Rtcp::Limit { bitrate, .. } => self.limit = Some((*bitrate).clamp(LEAST.into(), u32::MAX.into()) as u32),
            Rtcp::Nack { media, lost, .. } => {
                let rate = self.estimator.rate() / 2;
                let Some(index) = self.layers.iter().position(|layer| layer.ssrc == *media) else { return };
                for sequence in lost.iter().take(KEPT / 4).rev() {
                    self.again(index, *sequence, rate, now);
                }
            }
            Rtcp::Pli { media, .. } => {
                if let Some(layer) = self.layers.iter_mut().take(self.formats.len()).find(|layer| layer.ssrc == *media)
                {
                    layer.asked = true;
                }
            }
            _ => {}
        }
    }

    fn again(&mut self, index: usize, sequence: u16, rate: u32, now: Instant) {
        let Some(layer) = self.layers.get_mut(index) else { return };
        let behind = (layer.next as u16).wrapping_sub(sequence);
        let Some(number) = layer.next.checked_sub(behind.into()).filter(|_| behind != 0) else { return };
        let Some(kept) = layer.recent.get_mut(number) else { return };
        // Not one that did not leave yet, nor one that just did.
        if kept.left.is_none_or(|at| now.saturating_duration_since(at) < AGAIN) || !self.repairs.may(rate, now) {
            return;
        }
        kept.left = Some(now);
        self.repairs.spend(kept.payload.len());
        self.queue.push_front((index, number, true));
    }

    /// Which qualities somebody watches.
    pub fn want(&mut self, wants: &Wants) {
        let mut wanted = [false; MAX_LAYERS];
        for (index, layer) in self.layers.iter_mut().enumerate() {
            wanted[index] = wants.video_quality(layer.ssrc) > 0;
            // What it missed meanwhile cannot be made up for.
            layer.broken |= !wanted[index];
        }
        self.wanted_told &= wanted == self.wanted;
        self.wanted = wanted;
    }

    /// What the application has to know, each thing once.
    pub fn events(&mut self, now: Instant) -> Vec<VoiceEvent> {
        let mut events = Vec::new();
        if !std::mem::replace(&mut self.wanted_told, true) {
            events.push(VoiceEvent::Wanted(self.wanted));
        }
        for (index, layer) in self.layers.iter_mut().enumerate().take(self.formats.len()) {
            let due = layer.told.is_none_or(|at| now.saturating_duration_since(at) >= WHOLE_EVERY);
            if layer.asked && due && self.wanted[index] {
                (layer.asked, layer.told) = (false, Some(now));
                events.push(VoiceEvent::KeyframeWanted { layer: index as u8 });
            }
        }
        if (self.informed || self.tunneled || self.limit.is_some()) && !self.formats.is_empty() {
            let rate = self.estimator.rate().min(self.limit.unwrap_or(u32::MAX));
            let rate = f64::from(rate) * OVERHEAD_PART;
            let changed = |told: u32| (rate / f64::from(told.max(1)) - 1.).abs() > NOTABLE;
            if self.told.is_none_or(changed) {
                self.told = Some(rate as u32);
                events.push(VoiceEvent::Bitrate(rate as u32));
            }
        }
        events
    }

    /// Does what is due when nothing comes: the last packet again, and a report now and then.
    pub fn tick(&mut self, now: Instant) -> Vec<Rtcp> {
        let mut last = Vec::new();
        for (index, layer) in self.layers.iter_mut().enumerate() {
            if let Some((_, number)) = layer.tail.take_if(|(at, _)| now.saturating_duration_since(*at) >= TAIL) {
                last.push((index, number, true));
            }
        }
        self.queue.extend(last);
        if self.report > now {
            return Vec::new();
        }
        self.report = now + REPORT_EVERY;
        let ntp = ntp();
        let recently = |layer: &&Layer| layer.sent.packets > 0 && !self.formats.is_empty();
        let reports = self.layers.iter().filter(recently).map(|layer| Rtcp::SenderReport {
            ssrc: layer.ssrc,
            sent: rtcp::Sent { ntp, ..layer.sent },
            reports: Vec::new(),
        });
        reports.collect()
    }

    /// When [`Self::next`], [`Self::tick`] or [`Self::events`] will have something to do.
    pub fn deadline(&self) -> Option<Instant> {
        let mut next = None::<Instant>;
        let mut at = |instant: Instant| next = Some(next.map_or(instant, |next| next.min(instant)));
        if !self.queue.is_empty() {
            at(self.pacer.when(self.pace()));
        }
        for (index, layer) in self.layers.iter().enumerate().take(self.formats.len()) {
            if let Some((left, _)) = layer.tail {
                at(left + TAIL);
                at(self.report);
            }
            if let (true, true, Some(told)) = (layer.asked, self.wanted[index], layer.told) {
                at(told + WHOLE_EVERY);
            }
        }
        next
    }
}

/// The date, in 1/2³² of a second since 1900. Only differences matter.
fn ntp() -> u64 {
    const TO_1970: u64 = 2_208_988_800;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    ((since.as_secs() + TO_1970) << 32) + (u64::from(since.subsec_nanos()) << 32) / 1_000_000_000
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_rtp::h264;

    const FORMAT: VideoFormat = VideoFormat { width: 1280, height: 720, framerate: 30, bitrate: 2_000_000 };

    fn show(now: Instant) -> Show {
        let given = NAMES.iter().zip([10, 20]).map(|(name, ssrc)| Stream {
            rid: (*name).into(),
            ssrc: Some(ssrc),
            rtx_ssrc: Some(ssrc + 1),
            ..Default::default()
        });
        let mut show = Show::new(&given.collect::<Vec<_>>(), false, now).unwrap();
        show.publish(&[FORMAT; 2]);
        show
    }

    fn leaving(show: &mut Show, now: Instant) -> usize {
        let mut out = Vec::new();
        std::iter::from_fn(|| show.next(now, &mut out).then_some(out.len())).sum()
    }

    fn payloads(size: usize) -> Vec<Vec<u8>> {
        h264::split(&[&[0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x65][..], &vec![9; size]].concat(), h264::MAX_PAYLOAD)
    }

    #[test]
    fn whatever_the_server_asks_our_line_is_not_filled() {
        let start = Instant::now();
        let mut show = show(start);
        show.add(0, 1, payloads(100_000), true);
        let (mut sent, mut told) = (0, 0);
        for ms in 0..5000 {
            let now = start + Duration::from_millis(ms);
            for _ in 0..5 {
                show.hear(&Rtcp::Nack { sender: 1, media: 10, lost: (0..1000).collect() }, now);
                show.hear(&Rtcp::Pli { sender: 1, media: 10 }, now);
                show.hear(&Rtcp::Limit { sender: 1, bitrate: ms, media: vec![] }, now);
            }
            show.tick(now);
            sent += leaving(&mut show, now);
            told += show.events(now).iter().filter(|e| matches!(e, VoiceEvent::KeyframeWanted { .. })).count();
        }
        // The picture, and half a megabit each second at most of what is asked again.
        assert!(sent < 110_000 + 5 * 1_000_000 / 8 && told <= 5, "{sent} bytes, {told} times");
    }

    #[test]
    fn nothing_leaves_that_nobody_can_use() {
        let now = Instant::now();
        let mut show = show(now);
        assert!(!show.takes(0, false, now), "nothing whole left yet");
        assert_eq!(show.events(now), [VoiceEvent::KeyframeWanted { layer: 0 }]);
        assert!(show.takes(0, true, now));
        show.add(0, 1, payloads(3000), true);
        assert!(show.takes(0, false, now) && !show.takes(1, false, now) && !show.takes(2, true, now));
        // Only the small one is watched.
        show.want(&Wants { any: Some(100), streams: [(10, 0)].into(), ..Default::default() });
        assert_eq!(show.taken(), 0b10);
        assert!(show.events(now).contains(&VoiceEvent::Wanted([false, true])) && !show.takes(0, true, now));
        show.want(&Wants::default());
        assert!(!show.takes(0, false, now) && show.takes(0, true, now));
        // Too much waits: what comes next would be late, except behind a whole picture.
        show.add(0, 2, payloads(400_000), true);
        assert!(show.takes(0, false, now));
        show.add(0, 3, payloads(100_000), false);
        assert!(!show.takes(0, false, now));
        assert!(leaving(&mut show, now) < 20_000);
        show.publish(&[]);
        assert_eq!((show.taken(), leaving(&mut show, now), show.deadline()), (0, 0, None));
        assert!(show.announcement(5).streams.is_empty() && show.announcement(5).video_ssrc == 0);
        // A server that gives no number takes no video.
        assert!(Show::new(&[], true, now).is_none() && Show::new(&[Stream::default()], true, now).is_none());
    }
}
