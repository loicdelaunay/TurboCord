//! How much a network carries, worked out by the one who sends from what the other side says of
//! each packet. No clock, no network.
//!
//! A queue that fills up on the way shows before anything is lost: packets take longer and longer.
//! What is looked at is the shortest delay of each report, not the average: a thread woken up late
//! or a disordered network delays some packets, a queue delays them all.

use crate::rtcp::Feedback;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Packets whose arrival was not told yet: more than any network holds.
const MOST: usize = 8192;
/// A queue of that long is one too many, and under this one there is none.
const FULL: i64 = 50_000;
const EMPTY: i64 = 25_000;
/// The usual delay is the shortest one of this window and of the one before: a path changes.
const WINDOW: Duration = Duration::from_secs(10);
/// Of what arrives, to know the rate.
const SECOND_HALF: i64 = 500_000;
/// Packets may overtake one another by so many before being counted as lost.
const DISORDER: u64 = 32;
/// Lost packets in a hundred: some are always, on a radio, and lowering the rate changes nothing.
const FEW: f64 = 0.05;
const MANY: f64 = 0.1;
/// After a decrease, time for the queue to empty.
const PAUSE: Duration = Duration::from_millis(400);
/// Growth in a second, and near the rate that was too much last time.
const FAST: f64 = 0.35;
const SLOW: f64 = 0.06;
const KNEE_FOR: Duration = Duration::from_secs(15);
/// Decreases in a row that change nothing: the delay is that of another path.
const STUBBORN: u32 = 8;
/// Without a word about what was sent.
const SILENCE: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub struct Estimator {
    start: Instant,
    rate: f64,
    bounds: (f64, f64),
    /// The number of the next packet, and those sent since the oldest whose fate is not known.
    next: u64,
    sent: VecDeque<Sent>,
    /// The number that follows the last one spoken of, and that of the message which did.
    spoken: Option<(u64, u8)>,
    /// Arrived last: when, and how large. By the clock of the other side.
    arrived: VecDeque<(i64, u32)>,
    first_arrival: Option<i64>,
    /// The shortest delays, in this window and in the one before, in microseconds.
    base: [Option<i64>; 2],
    window: Instant,
    told: Option<Instant>,
    pause: Instant,
    /// The rate that was too much, and when.
    knee: Option<(f64, Instant)>,
    stubborn: u32,
    lost: (u32, u32),
    limited: bool,
}

#[derive(Debug)]
struct Sent {
    /// Since `start`, in microseconds.
    at: i64,
    bytes: u32,
    fate: Fate,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fate {
    /// Nothing was said of it: what tells may have been lost too.
    Unknown,
    Missing,
    Arrived,
}

impl Estimator {
    /// In bits per second: where to begin, and the bounds.
    pub fn new(first: u32, least: u32, most: u32, now: Instant) -> Self {
        let bounds = (least.into(), most.max(least).into());
        Self {
            start: now,
            rate: f64::from(first).clamp(bounds.0, bounds.1),
            bounds,
            next: 0x1_0000,
            sent: VecDeque::new(),
            spoken: None,
            arrived: VecDeque::new(),
            first_arrival: None,
            base: [None; 2],
            window: now,
            told: None,
            pause: now,
            knee: None,
            stubborn: 0,
            lost: (0, 0),
            limited: false,
        }
    }

    /// Bits per second.
    pub fn rate(&self) -> u32 {
        self.rate as u32
    }

    /// Whether the network showed a limit below the highest rate allowed. Until then the rate is
    /// only what was tried so far.
    pub fn is_limited(&self) -> bool {
        self.limited
    }

    pub fn set_most(&mut self, most: u32) {
        self.bounds.1 = f64::from(most).max(self.bounds.0);
        self.rate = self.rate.min(self.bounds.1);
    }

    /// Tries a higher rate at once, instead of getting there little by little.
    pub fn raise(&mut self, rate: u32) {
        self.rate = self.rate.max(rate.into()).min(self.bounds.1);
        self.knee = None;
    }

    fn since(&self, now: Instant) -> i64 {
        now.saturating_duration_since(self.start).as_micros() as i64
    }

    /// Counts a packet that leaves now. Returns its number, for it to carry.
    pub fn send(&mut self, bytes: usize, now: Instant) -> u16 {
        let at = self.since(now);
        if self.told.is_some_and(|told| {
            let waiting = self.sent.front().is_some_and(|first| at - first.at > SILENCE.as_micros() as i64);
            waiting && now.saturating_duration_since(told) > SILENCE
        }) {
            // Nothing comes back: whatever still passes must not be filled up.
            self.rate = (self.rate / 2.).max(self.bounds.0);
            self.limited = true;
            self.told = Some(now);
        }
        if self.sent.len() >= MOST {
            self.sent.pop_front();
        }
        self.sent.push_back(Sent { at, bytes: bytes as u32, fate: Fate::Unknown });
        self.next += 1;
        (self.next - 1) as u16
    }

    /// What the other side says of them.
    pub fn hear(&mut self, feedback: &Feedback, now: Instant) {
        let oldest = self.next - self.sent.len() as u64;
        let (mut shortest, mut highest) = (None::<i64>, None::<u64>);
        // One of the last 65536 that left.
        let behind = u64::from((self.next as u16).wrapping_sub(feedback.first));
        let Some(first) = self.next.checked_sub(behind).filter(|_| behind != 0) else { return };
        // Those skipped between two messages did not come, unless a message is missing in between.
        let follows = self.spoken.filter(|(_, count)| count.wrapping_add(1) == feedback.count);
        let skipped = follows.map_or(first, |(end, _)| end).max(oldest)..first;
        for number in skipped {
            self.miss(number, oldest);
        }
        self.spoken = Some((first + feedback.packets.len() as u64, feedback.count));
        for i in 0..feedback.packets.len() {
            let number = first + i as u64;
            let Some(arrival) = feedback.micros(i) else {
                self.miss(number, oldest);
                continue;
            };
            let Some(place) = number.checked_sub(oldest) else { continue };
            let sent = self.sent.get_mut(place as usize).filter(|sent| sent.fate != Fate::Arrived);
            let Some(sent) = sent else { continue };
            sent.fate = Fate::Arrived;
            let delay = arrival - sent.at;
            shortest = Some(shortest.map_or(delay, |d| d.min(delay)));
            highest = highest.max(Some(number));
            self.arrived.push_back((arrival, sent.bytes));
            self.first_arrival.get_or_insert(arrival);
        }
        let (Some(delay), Some(highest)) = (shortest, highest) else { return };
        // Those before the last one had their time to come.
        while let Some(sent) = self.sent.front() {
            let number = self.next - self.sent.len() as u64;
            if sent.fate != Fate::Arrived && number + DISORDER > highest {
                break;
            }
            self.lost.0 += u32::from(sent.fate == Fate::Missing);
            self.lost.1 += u32::from(sent.fate != Fate::Unknown);
            self.sent.pop_front();
        }
        self.decide(delay, now);
    }

    fn miss(&mut self, number: u64, oldest: u64) {
        let sent = number.checked_sub(oldest).and_then(|place| self.sent.get_mut(place as usize));
        if let Some(sent) = sent.filter(|sent| sent.fate == Fate::Unknown) {
            sent.fate = Fate::Missing;
        }
    }

    /// Bits per second that arrived lately.
    fn arrival_rate(&mut self) -> f64 {
        let last = self.arrived.iter().map(|(at, _)| *at).max().unwrap_or_default();
        // Another clock, after 12 days: counted from there.
        self.arrived.retain(|(at, _)| (0..SECOND_HALF).contains(&(last - at)));
        // A clock that stands still would keep them all.
        let extra = self.arrived.len().saturating_sub(MOST / 2);
        self.arrived.drain(..extra);
        let known = (last - self.first_arrival.unwrap_or(last)).clamp(100_000, SECOND_HALF);
        let bytes: u64 = self.arrived.iter().map(|(_, bytes)| u64::from(*bytes)).sum();
        bytes as f64 * 8e6 / known as f64
    }

    /// `delay` is that of the fastest packet, clocks included: only what it adds to the shortest
    /// one matters.
    fn decide(&mut self, delay: i64, now: Instant) {
        if now.saturating_duration_since(self.window) >= WINDOW {
            self.base = [None, self.base[0]];
            self.window = now;
        }
        if self.base.iter().flatten().any(|base| (delay - base).abs() > 10_000_000) {
            self.base = [None; 2];
        }
        self.base[0] = Some(self.base[0].map_or(delay, |base| base.min(delay)));
        let queue = delay - self.base.iter().flatten().min().copied().unwrap_or(delay);
        let arriving = self.arrival_rate();
        let elapsed = self.told.replace(now).map_or(Duration::ZERO, |told| now.saturating_duration_since(told));
        let (lost, all) = self.lost;
        // Two lost out of twenty are bad luck.
        let loss = if all >= 100 || lost >= 12 { f64::from(lost) / f64::from(all) } else { 0. };
        if all >= 300 {
            self.lost = (lost / 2, all / 2);
        }
        let paused = now < self.pause;
        if queue > FULL && !paused {
            self.knee = Some((arriving, now));
            self.lower(arriving.min(self.rate) * 0.85, now);
            self.stubborn += 1;
            if self.stubborn >= STUBBORN {
                (self.stubborn, self.base) = (0, [None; 2]);
            }
        } else if loss > MANY && !paused {
            self.lower(self.rate * (1. - loss / 2.), now);
            self.lost = (0, 0);
        } else if queue < EMPTY {
            self.stubborn = 0;
            // What was not tried is not known: a still screen proves nothing.
            if loss <= FEW && !paused && arriving > self.rate * 0.6 {
                let near = |(knee, at): (f64, Instant)| {
                    now.saturating_duration_since(at) < KNEE_FOR && (0.8..1.1).contains(&(self.rate / knee.max(1.)))
                };
                let growth = if self.knee.is_some_and(near) { SLOW } else { FAST };
                self.rate *= 1. + growth * elapsed.min(Duration::from_millis(300)).as_secs_f64();
            }
        }
        self.rate = self.rate.clamp(self.bounds.0, self.bounds.1);
        self.limited &= self.rate < self.bounds.1;
    }

    fn lower(&mut self, rate: f64, now: Instant) {
        self.rate = rate;
        self.pause = now + PAUSE;
        self.limited = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arrivals, Pacer, rtcp};

    /// A line that carries `rate` bits per second, and holds 300 ms of them.
    struct Line {
        rate: f64,
        free: Duration,
        lost: u32,
        noise: u32,
    }

    impl Line {
        fn draw(&mut self) -> u32 {
            self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.noise >> 8
        }

        fn carry(&mut self, bytes: usize, at: Duration) -> Option<Duration> {
            if self.draw() % 100 < self.lost {
                return None;
            }
            let begin = self.free.max(at);
            if begin - at > Duration::from_millis(300) {
                return None;
            }
            self.free = begin + Duration::from_secs_f64(bytes as f64 * 8. / self.rate);
            // Some disorder, and a thread that is late from time to time.
            let late = self.draw() % 10 + if self.draw().is_multiple_of(20) { 15 } else { 0 };
            Some(self.free + Duration::from_millis(20 + u64::from(late)))
        }
    }

    /// Sends what the estimate allows for some seconds, and returns the average rate of each one.
    fn run(e: &mut Estimator, line: &mut Line, from: u64, seconds: u64, start: Instant) -> Vec<u32> {
        let mut arrivals = Arrivals::new(start);
        let mut pacer = Pacer::new(start + Duration::from_secs(from));
        let mut coming: Vec<(Duration, u16)> = Vec::new();
        let mut rates = Vec::new();
        let mut sum = 0u64;
        for ms in from * 1000..(from + seconds) * 1000 {
            let at = Duration::from_millis(ms);
            while pacer.may(e.rate(), start + at) {
                pacer.spend(1200);
                let number = e.send(1200, start + at);
                coming.extend(line.carry(1200, at).map(|arrival| (arrival, number)));
            }
            coming.extract_if(.., |(arrival, _)| *arrival <= at).for_each(|(at, n)| arrivals.receive(n, start + at));
            if ms % 100 == 0 {
                for told in arrivals.report(1, 2) {
                    let mut bytes = Vec::new();
                    told.write(&mut bytes);
                    let Some(rtcp::Rtcp::Feedback(f)) = rtcp::read(&bytes).next() else { panic!() };
                    e.hear(&f, start + at);
                }
            }
            sum += u64::from(e.rate());
            if ms % 1000 == 999 {
                rates.push((sum / 1000) as u32);
                sum = 0;
            }
        }
        rates
    }

    #[test]
    fn the_rate_follows_a_line_that_narrows_then_widens() {
        let start = Instant::now();
        let mut e = Estimator::new(1_000_000, 100_000, 6_000_000, start);
        let mut line = Line { rate: 50e6, free: Duration::ZERO, lost: 0, noise: 1 };
        let wide = run(&mut e, &mut line, 0, 12, start);
        assert!(!e.is_limited() && wide[11] == 6_000_000, "{wide:?}");
        line.rate = 1.5e6;
        let narrow = run(&mut e, &mut line, 12, 20, start);
        assert!(e.is_limited() && narrow[2..].iter().all(|r| (800_000..1_700_000).contains(r)), "{narrow:?}");
        line.rate = 50e6;
        let again = run(&mut e, &mut line, 32, 15, start);
        assert!(again[14] == 6_000_000 && !e.is_limited(), "{again:?}");
    }

    #[test]
    fn a_few_losses_change_nothing_and_many_do() {
        for (lost, expected) in [(2, 5_000_000..6_000_001), (30, 100_000..1_000_000)] {
            let start = Instant::now();
            let mut e = Estimator::new(1_000_000, 100_000, 6_000_000, start);
            let mut line = Line { rate: 50e6, free: Duration::ZERO, lost, noise: 1 };
            let rates = run(&mut e, &mut line, 0, 15, start);
            assert!(expected.contains(&rates[14]), "{lost} %: {rates:?}");
        }
    }

    #[test]
    fn a_longer_path_is_not_a_queue_for_ever() {
        let start = Instant::now();
        let mut e = Estimator::new(2_000_000, 100_000, 3_000_000, start);
        let mut line = Line { rate: 50e6, free: Duration::ZERO, lost: 0, noise: 1 };
        run(&mut e, &mut line, 0, 10, start);
        // As if the clock of the other side had jumped, or the path were 200 ms longer.
        e.base = e.base.map(|base| base.map(|base| base - 200_000));
        let rates = run(&mut e, &mut line, 10, 25, start);
        assert!(rates[24] > 2_500_000, "{rates:?}");
    }

    #[test]
    fn lies_and_silence_are_survived() {
        let start = Instant::now();
        let mut e = Estimator::new(2_000_000, 100_000, 3_000_000, start);
        let mut state = 7u32;
        let mut draw = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state >> 8
        };
        for i in 0..5000u64 {
            let now = start + Duration::from_millis(i);
            e.send(1200, now);
            let packets = (0..draw() % 50).map(|_| (draw() % 3 > 0).then_some(draw() as i32 - 4_000_000)).collect();
            let first = draw() as u16;
            let reference = draw() as i32 - 8_000_000;
            e.hear(&Feedback { first, reference, packets, ..Default::default() }, now);
            assert!((100_000..=3_000_000).contains(&e.rate()));
            assert!(e.sent.len() <= MOST && e.arrived.len() <= MOST);
        }
        let mut e = Estimator::new(2_000_000, 100_000, 3_000_000, start);
        run(&mut e, &mut Line { rate: 50e6, free: Duration::ZERO, lost: 0, noise: 1 }, 0, 2, start);
        let before = e.rate();
        // A minute of packets of which nobody says anything.
        (0..6000).for_each(|i| _ = e.send(1200, start + Duration::from_millis(2000 + i * 10)));
        assert!(before > 1_900_000 && e.rate() == 100_000);
    }
}
