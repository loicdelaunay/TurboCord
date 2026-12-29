//! What did not arrive, on both sides: the one who asks for it, the one who still has it, and the
//! list of what came and when.

use crate::rtcp::{Feedback, MAX_LISTED, Rtcp};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// A jump of more packets than this is another beginning, not a loss.
const MOST: u64 = 512;
/// Behind by more than this, the sender counts from elsewhere.
const FAR: i16 = 4096;
/// For packets that only overtook one another: at first, then at most where they often do.
const FIRST: Duration = Duration::from_millis(10);
const FIRST_AT_MOST: Duration = Duration::from_millis(40);
/// Asked again no more often than this, however near the other side is.
const AGAIN: Duration = Duration::from_millis(40);
/// Numbers asked for at once.
const AT_ONCE: usize = 128;

/// The numbers missing among those of one stream.
#[derive(Debug)]
pub struct Holes {
    /// The lowest one received since the beginning, and the highest.
    first: u64,
    highest: Option<u64>,
    list: VecDeque<Hole>,
    patience: Duration,
    /// How long to wait before asking the first time.
    late: Duration,
}

#[derive(Debug)]
struct Hole {
    number: u64,
    since: Instant,
    next: Instant,
}

/// A packet that had not come yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Came {
    /// Never starts again at 0: a later packet has a higher one.
    pub number: u64,
    /// It does not follow those before: nothing can be asked in between.
    pub restarted: bool,
}

impl Holes {
    /// What did not come after `patience` is lost.
    pub fn new(patience: Duration) -> Self {
        Self { first: 0, highest: None, list: VecDeque::new(), patience, late: FIRST }
    }

    /// A packet sent again. As [`Self::receive`].
    pub fn repair(&mut self, sequence: u16, now: Instant) -> Option<Came> {
        self.late = (self.late * 9 / 10).max(FIRST);
        self.take(sequence, now).map(|(came, _)| came)
    }

    /// `None` for what came twice, or too late.
    pub fn receive(&mut self, sequence: u16, now: Instant) -> Option<Came> {
        let (came, waited) = self.take(sequence, now)?;
        // It was only late: what comes next may be too.
        self.late = self.late.max(waited * 5 / 4).min(FIRST_AT_MOST);
        Some(came)
    }

    /// Also tells for how long it was missing.
    fn take(&mut self, sequence: u16, now: Instant) -> Option<(Came, Duration)> {
        let Some(highest) = self.highest else {
            let number = 0x1_0000 + u64::from(sequence);
            (self.first, self.highest) = (number, Some(number));
            return Some((Came { number, restarted: true }, Duration::ZERO));
        };
        let ahead = sequence.wrapping_sub(highest as u16) as i16;
        if ahead <= 0 && ahead > -FAR {
            let number = highest.checked_add_signed(ahead.into())?;
            if number < self.first && self.first - number <= MOST {
                // Overtaken by the one we took for the first.
                for number in (number + 1..self.first).rev() {
                    self.list.push_front(Hole { number, since: now, next: now + self.late });
                }
                self.list.truncate(MOST as usize);
                self.first = number;
                return Some((Came { number, restarted: false }, Duration::ZERO));
            }
            let place = self.list.iter().position(|hole| hole.number == number)?;
            let since = self.list.remove(place)?.since;
            return Some((Came { number, restarted: false }, now.saturating_duration_since(since)));
        }
        let number = highest + u64::from(sequence.wrapping_sub(highest as u16));
        let restarted = number - highest > MOST;
        if restarted {
            self.list.clear();
            self.first = number;
        }
        for number in highest + 1..if restarted { 0 } else { number } {
            self.list.push_back(Hole { number, since: now, next: now + self.late });
        }
        while self.list.len() > MOST as usize {
            self.list.pop_front();
        }
        self.highest = Some(number);
        Some((Came { number, restarted }, Duration::ZERO))
    }

    pub fn highest(&self) -> Option<u64> {
        self.highest
    }

    /// Whether it may still come.
    pub fn awaits(&self, number: u64) -> bool {
        self.list.iter().any(|hole| hole.number == number)
    }

    /// Nothing before `number` is needed any more.
    pub fn forget(&mut self, number: u64) {
        self.list.retain(|hole| hole.number >= number);
    }

    /// What to ask for now, given the time an answer takes. Gives up what waited too long.
    pub fn due(&mut self, now: Instant, round_trip: Duration) -> Vec<u16> {
        self.list.retain(|hole| now.saturating_duration_since(hole.since) < self.patience);
        let mut due = Vec::new();
        for hole in self.list.iter_mut().filter(|hole| hole.next <= now).take(AT_ONCE) {
            hole.next = now + (round_trip * 3 / 2).max(AGAIN);
            due.push(hole.number as u16);
        }
        due
    }

    /// When [`Self::due`] will have something to do.
    pub fn next(&self) -> Option<Instant> {
        self.list.iter().map(|hole| hole.next.min(hole.since + self.patience)).min()
    }
}

/// The last packets of a stream by their number, for the one who sends them again. Only the last
/// `size`, whatever their numbers.
#[derive(Debug)]
pub struct Recent<T> {
    slots: Vec<Option<(u64, T)>>,
    size: usize,
}

impl<T> Recent<T> {
    pub fn new(size: usize) -> Self {
        Self { slots: Vec::new(), size: size.max(1) }
    }

    fn place(&self, number: u64) -> usize {
        (number % self.size as u64) as usize
    }

    /// Returns what had to make room, for its memory to serve again.
    pub fn put(&mut self, number: u64, packet: T) -> Option<T> {
        if self.slots.is_empty() {
            self.slots.resize_with(self.size, || None);
        }
        let place = self.place(number);
        self.slots.get_mut(place)?.replace((number, packet)).map(|(_, former)| former)
    }

    /// What `number` would take the place of.
    pub fn take_room(&mut self, number: u64) -> Option<T> {
        let place = self.place(number);
        self.slots.get_mut(place)?.take().map(|(_, former)| former)
    }

    pub fn get(&self, number: u64) -> Option<&T> {
        self.slots.get(self.place(number))?.as_ref().filter(|(own, _)| *own == number).map(|(_, packet)| packet)
    }

    pub fn get_mut(&mut self, number: u64) -> Option<&mut T> {
        let place = self.place(number);
        self.slots.get_mut(place)?.as_mut().filter(|(own, _)| *own == number).map(|(_, packet)| packet)
    }

    pub fn clear(&mut self) {
        self.slots = Vec::new();
    }
}

/// When the packets of a connection came, by the number that counts them all: what the one who
/// sends them needs to know how much the network carries.
#[derive(Debug)]
pub struct Arrivals {
    start: Instant,
    highest: Option<u64>,
    /// Not told yet.
    list: Vec<(u64, u64)>,
    messages: u8,
}

/// How often to tell what came.
pub const REPORT_EVERY: Duration = Duration::from_millis(100);

impl Arrivals {
    pub fn new(now: Instant) -> Self {
        Self { start: now, highest: None, list: Vec::new(), messages: 0 }
    }

    pub fn receive(&mut self, sequence: u16, now: Instant) {
        let highest = self.highest.unwrap_or(0x1_0000 + u64::from(sequence));
        let number = highest.saturating_add_signed(i64::from(sequence.wrapping_sub(highest as u16) as i16));
        self.highest = Some(highest.max(number));
        if self.list.len() < MAX_LISTED {
            self.list.push((number, now.saturating_duration_since(self.start).as_micros() as u64));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Everything not told yet, as from `sender` about `media`.
    pub fn report(&mut self, sender: u32, media: u32) -> Vec<Rtcp> {
        let mut list = std::mem::take(&mut self.list);
        list.sort_unstable();
        list.dedup_by_key(|(number, _)| *number);
        let list: Vec<(u16, u64)> = list.into_iter().map(|(number, at)| (number as u16, at)).collect();
        let (mut rest, mut out) = (&list[..], Vec::new());
        // Lies about numbers would make as many messages.
        while !rest.is_empty() && out.len() < 8 {
            let (feedback, taken) = Feedback::new(sender, media, self.messages, rest);
            self.messages = self.messages.wrapping_add(1);
            rest = rest.get(taken.max(1)..).unwrap_or_default();
            out.push(Rtcp::Feedback(feedback));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATIENCE: Duration = Duration::from_millis(300);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn what_is_missing_is_asked_until_it_comes_or_is_given_up() {
        let start = Instant::now();
        let mut holes = Holes::new(PATIENCE);
        let first = holes.receive(65_534, start).unwrap();
        assert!(first.restarted);
        assert_eq!(holes.receive(2, start), Some(Came { number: first.number + 4, restarted: false }));
        assert_eq!(holes.next(), Some(start + FIRST));
        assert!(holes.due(start, ms(20)).is_empty(), "it may only be late");
        assert_eq!(holes.due(start + ms(10), ms(20)), [65_535, 0, 1]);
        assert!(holes.due(start + ms(20), ms(20)).is_empty());
        assert_eq!(holes.repair(0, start + ms(30)).unwrap().number, first.number + 2);
        assert_eq!(
            (holes.receive(0, start), holes.receive(2, start), holes.receive(65_534, start)),
            (None, None, None)
        );
        assert_eq!(holes.due(start + ms(50), ms(20)), [65_535, 1]);
        assert!(holes.awaits(first.number + 1) && !holes.awaits(first.number + 2));
        // Further away, asked less often.
        assert_eq!(holes.due(start + ms(90), ms(100)), [65_535, 1]);
        assert!(holes.due(start + ms(200), ms(100)).is_empty());
        holes.forget(first.number + 2);
        assert_eq!(holes.due(start + ms(250), ms(100)), [1]);
        assert!(holes.due(start + ms(300), ms(100)).is_empty() && holes.next().is_none());
        assert_eq!(holes.receive(1, start + ms(300)), None, "too late");
    }

    #[test]
    fn the_first_one_may_come_second() {
        let now = Instant::now();
        let mut holes = Holes::new(PATIENCE);
        let second = holes.receive(1, now).unwrap().number;
        assert_eq!(holes.receive(65_534, now), Some(Came { number: second - 3, restarted: false }));
        assert_eq!(holes.due(now + FIRST, ms(20)), [65_535, 0]);
        assert_eq!(holes.receive(0, now).unwrap().number, second - 1);
        assert_eq!((holes.receive(65_534, now), holes.receive(1, now)), (None, None));
    }

    #[test]
    fn a_disordered_network_is_given_more_time() {
        let start = Instant::now();
        let mut holes = Holes::new(PATIENCE);
        holes.receive(0, start);
        // Each one overtaken by the next, for 16 ms.
        for i in 0..50u16 {
            let now = start + ms(u64::from(i) * 20);
            holes.receive(i * 2 + 2, now);
            assert!(i == 0 || holes.due(now + ms(15), ms(20)).is_empty(), "{i}");
            assert!(holes.receive(i * 2 + 1, now + ms(16)).is_some());
        }
        // Then real losses, repaired: the first question comes sooner again.
        for i in 50..80u16 {
            holes.receive(i * 2 + 2, start);
            holes.repair(i * 2 + 1, start);
        }
        holes.receive(200, start);
        assert_eq!(holes.next(), Some(start + FIRST));
    }

    #[test]
    fn a_long_jump_is_another_beginning() {
        let now = Instant::now();
        let mut holes = Holes::new(PATIENCE);
        let first = holes.receive(10, now).unwrap().number;
        holes.receive(20, now);
        let jump = holes.receive(5000, now).unwrap();
        assert!(jump.restarted && jump.number > first && !holes.awaits(first + 1) && holes.next().is_none());
        // Back to where it was: always further.
        let back = holes.receive(10, now).unwrap();
        assert!(back.restarted && back.number > jump.number);
        assert_eq!(back.number as u16, 10);
        // Nothing grows, whatever the numbers.
        let mut state = 1u32;
        for _ in 0..50_000 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            holes.receive((state >> 16) as u16 & [0xFFFF, 0x3FF][(state >> 9) as usize & 1], now);
            assert!(holes.list.len() <= MOST as usize);
        }
    }

    #[test]
    fn only_the_last_packets_are_kept() {
        let mut recent = Recent::new(4);
        assert!((1..=4).all(|n| recent.put(n, n * 10).is_none()));
        assert_eq!(recent.get(1), Some(&10));
        assert_eq!(recent.put(5, 50), Some(10));
        assert_eq!((recent.get(1), recent.get(5)), (None, Some(&50)));
        assert_eq!(recent.take_room(6), Some(20));
        assert_eq!(recent.get(2), None);
        recent.clear();
        assert_eq!(recent.take_room(1), None);
        assert_eq!(recent.get(5), None);
    }

    #[test]
    fn arrivals_are_told_once_and_in_order() {
        let start = Instant::now();
        let mut arrivals = Arrivals::new(start);
        for (sequence, at) in [(65_534, 1), (0, 3), (65_535, 4), (0, 5), (3, 90)] {
            arrivals.receive(sequence, start + ms(at));
        }
        let told = arrivals.report(1, 2);
        let [Rtcp::Feedback(f)] = &told[..] else { panic!("{told:?}") };
        assert_eq!(f.first, 65_534);
        let times: Vec<_> = (0..f.packets.len()).map(|i| f.micros(i)).collect();
        assert_eq!(times, [Some(1000), Some(4000), Some(3000), None, None, Some(90_000)]);
        assert!(arrivals.is_empty() && arrivals.report(1, 2).is_empty());
        // Numbers that are far from one another cost as many messages, up to a limit.
        (0..5000u32).for_each(|n| arrivals.receive((n * 30_011) as u16, start));
        assert!(arrivals.list.len() <= MAX_LISTED && arrivals.report(1, 2).len() <= 8);
    }
}
