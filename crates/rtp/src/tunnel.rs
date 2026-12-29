//! What waits to leave through a WebSocket, where UDP is blocked. Such a connection loses nothing
//! and delivers in order: after a hole it gives everything back, late. Sound that is late is worth
//! nothing, so that what waits is bounded here, and the oldest goes first.
//!
//! What was handed to the system, or to a proxy on the way, cannot be taken back: a queue that
//! only looked at itself would let seconds of sound pile up there. A mark is therefore sent from
//! time to time, a ping of the WebSocket, which comes back once all that was before it arrived.
//! When one is late nothing more leaves until they are all back: then goes what is still fresh.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// A datagram that waited longer is dropped.
const STALE: Duration = Duration::from_millis(200);
/// Whatever their age: for whoever sends hundreds at once.
const MAX_WAITING: usize = 512;
const MARK_EVERY: Duration = Duration::from_millis(100);
/// How much longer than usual a mark may take. One lost packet costs less than that.
const PATIENCE: Duration = Duration::from_millis(250);
/// Before the first mark came back.
const FIRST_PATIENCE: Duration = Duration::from_secs(1);
/// The usual time is the shortest one of this window and of the one before: a path changes.
const WINDOW: Duration = Duration::from_secs(10);

/// What may leave now.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Out {
    Datagram(Vec<u8>),
    /// The content of a ping, to be given to [`Queue::returned`] when it comes back.
    Mark([u8; 4]),
}

/// One direction of a tunnel.
#[derive(Debug, Default)]
pub struct Queue {
    waiting: VecDeque<(Instant, Vec<u8>)>,
    /// Those that did not come back, the oldest first.
    marks: VecDeque<(u32, Instant)>,
    marked: Option<Instant>,
    count: u32,
    held: bool,
    /// The shortest return, in this window and in the one before.
    best: [Option<Duration>; 2],
    window: Option<Instant>,
}

impl Queue {
    pub fn push(&mut self, datagram: Vec<u8>, now: Instant) {
        self.forget(now);
        if self.waiting.len() >= MAX_WAITING {
            self.waiting.pop_front();
        }
        self.waiting.push_back((now, datagram));
    }

    /// Drops what waited too long.
    fn forget(&mut self, now: Instant) {
        while self.waiting.front().is_some_and(|(at, _)| now.saturating_duration_since(*at) > STALE) {
            self.waiting.pop_front();
        }
    }

    /// Everything that may leave now. When there is nothing, ask again after a [`Queue::push`], or
    /// when [`Queue::returned`] says so.
    pub fn take(&mut self, now: Instant) -> Vec<Out> {
        self.forget(now);
        let usual = self.best.into_iter().flatten().min();
        let patience = usual.map_or(FIRST_PATIENCE, |usual| usual + PATIENCE);
        self.held |= self.marks.front().is_some_and(|(_, at)| now.saturating_duration_since(*at) > patience);
        if self.held || self.waiting.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<_> = self.waiting.drain(..).map(|(_, datagram)| Out::Datagram(datagram)).collect();
        if self.marked.is_none_or(|at| now.saturating_duration_since(at) >= MARK_EVERY) {
            self.count = self.count.wrapping_add(1);
            self.marks.push_back((self.count, now));
            self.marked = Some(now);
            out.push(Out::Mark(self.count.to_be_bytes()));
        }
        out
    }

    /// A mark is back, and those before it with it. Returns whether what was held may leave.
    pub fn returned(&mut self, mark: &[u8], now: Instant) -> bool {
        let Some(place) = self.marks.iter().position(|(number, _)| number.to_be_bytes() == *mark) else {
            return false;
        };
        for (_, sent) in self.marks.drain(..=place) {
            let taken = now.saturating_duration_since(sent);
            if self.window.is_none_or(|since| now.saturating_duration_since(since) >= WINDOW) {
                self.best = [None, self.best[0]];
                self.window = Some(now);
            }
            self.best[0] = Some(self.best[0].map_or(taken, |best| best.min(taken)));
        }
        self.marks.is_empty() && std::mem::take(&mut self.held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(20);

    fn numbers(out: &[Out]) -> Vec<u8> {
        out.iter().filter_map(|out| if let Out::Datagram(d) = out { Some(d[0]) } else { None }).collect()
    }

    fn marks(out: &[Out]) -> Vec<[u8; 4]> {
        out.iter().filter_map(|out| if let Out::Mark(m) = out { Some(*m) } else { None }).collect()
    }

    #[test]
    fn everything_passes_while_marks_come_back() {
        let (mut queue, start) = (Queue::default(), Instant::now());
        let (mut sent, mut returning) = (0, VecDeque::new());
        for i in 0..200u32 {
            let now = start + FRAME * i;
            while returning.front().is_some_and(|(at, _)| *at <= now) {
                let (_, mark): (_, [u8; 4]) = returning.pop_front().unwrap();
                assert!(!queue.returned(&mark, now), "nothing was held");
            }
            queue.push(vec![i as u8], now);
            let out = queue.take(now);
            assert_eq!(numbers(&out), [i as u8]);
            sent += marks(&out).len();
            // Far away.
            returning.extend(marks(&out).into_iter().map(|mark| (now + Duration::from_millis(400), mark)));
        }
        assert_eq!(sent, 200 / 5);
        assert!(queue.marks.len() <= 4);
        assert!(queue.take(start + Duration::from_secs(60)).is_empty(), "nothing to say, no mark");
    }

    #[test]
    fn after_a_hole_only_what_is_fresh_leaves() {
        let (mut queue, start) = (Queue::default(), Instant::now());
        queue.push(vec![0], start);
        let first = marks(&queue.take(start));
        queue.returned(&first[0], start + FRAME);
        // Nothing comes back for two seconds.
        let (mut left, mut unanswered) = (Vec::new(), Vec::new());
        for i in 1..=100u32 {
            let now = start + Duration::from_secs(1) + FRAME * i;
            queue.push(vec![i as u8], now);
            let out = queue.take(now);
            left.extend(numbers(&out));
            unanswered.extend(marks(&out));
        }
        // 270 milliseconds of it, and no more.
        assert_eq!(left, (1..=14).collect::<Vec<u8>>());
        let now = start + Duration::from_secs(3);
        let (last, before) = unanswered.split_last().unwrap();
        for mark in before {
            assert!(!queue.returned(mark, now));
            assert!(queue.take(now).is_empty(), "until everything arrived");
        }
        assert!(queue.returned(last, now));
        assert_eq!(numbers(&queue.take(now)), (90..=100).collect::<Vec<u8>>());
    }

    #[test]
    fn what_waits_is_bounded_and_odd_answers_do_nothing() {
        let (mut queue, now) = (Queue::default(), Instant::now());
        for i in 0..2000u32 {
            queue.push(i.to_be_bytes().to_vec(), now);
        }
        let out = queue.take(now);
        assert_eq!(out.len(), MAX_WAITING + 1);
        assert_eq!(out[0], Out::Datagram(1488u32.to_be_bytes().to_vec()), "the oldest are dropped");
        for mark in [&b""[..], b"abcd", b"a longer one", &[0; 4]] {
            assert!(!queue.returned(mark, now));
        }
        assert_eq!(queue.marks.len(), 1);
    }

    #[test]
    fn a_path_that_became_longer_is_accepted() {
        let (mut queue, start) = (Queue::default(), Instant::now());
        let mut held = 0;
        let mut returning = VecDeque::new();
        for i in 0..2000u32 {
            let now = start + FRAME * i;
            while returning.front().is_some_and(|(at, _)| *at <= now) {
                let (_, mark): (_, [u8; 4]) = returning.pop_front().unwrap();
                queue.returned(&mark, now);
            }
            queue.push(vec![0], now);
            let out = queue.take(now);
            held += u32::from(i > 1500 && out.is_empty());
            let path = Duration::from_millis(if i < 200 { 20 } else { 600 });
            returning.extend(marks(&out).into_iter().map(|mark| (now + path, mark)));
        }
        assert_eq!(held, 0);
    }
}
