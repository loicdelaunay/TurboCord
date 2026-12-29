/// Counters remembered below the highest one: more than two seconds of video.
const SIZE: u32 = 1024;

/// Which counters were already used, for a packet recorded on the way not to serve again.
#[derive(Clone, Debug, Default)]
pub struct Window {
    highest: Option<u32>,
    /// One bit per counter, at its place modulo `SIZE`.
    seen: [u64; (SIZE / 64) as usize],
}

impl Window {
    fn bit(counter: u32) -> (usize, u64) {
        ((counter % SIZE / 64) as usize, 1 << (counter % 64))
    }

    /// Whether `counter` can still be accepted. Changes nothing: anybody can write a counter, it
    /// only counts once the seal was checked.
    pub fn is_fresh(&self, counter: u32) -> bool {
        let Some(highest) = self.highest else { return true };
        let (word, bit) = Self::bit(counter);
        counter > highest || (highest - counter < SIZE && self.seen[word] & bit == 0)
    }

    /// Remembers a counter whose packet was genuine. Says whether it is the highest so far.
    pub fn mark(&mut self, counter: u32) -> bool {
        let newest = self.highest.is_none_or(|highest| counter > highest);
        if newest {
            match self.highest {
                Some(highest) if counter - highest < SIZE => {
                    for skipped in highest + 1..counter {
                        let (word, bit) = Self::bit(skipped);
                        self.seen[word] &= !bit;
                    }
                }
                _ => self.seen = Default::default(),
            }
            self.highest = Some(counter);
        }
        let (word, bit) = Self::bit(counter);
        self.seen[word] |= bit;
        newest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn late_packets_pass_once() {
        let mut w = Window::default();
        assert!(w.is_fresh(0) && w.mark(5));
        assert!(!w.is_fresh(5));
        assert!(w.is_fresh(4) && !w.mark(4) && !w.is_fresh(4));
        assert!(w.mark(5 + SIZE));
        assert!(!w.is_fresh(5), "too old");
        assert!(w.is_fresh(6));
        assert!(w.mark(u32::MAX) && !w.is_fresh(u32::MAX) && w.is_fresh(u32::MAX - SIZE + 1));
        assert!(!w.is_fresh(u32::MAX - SIZE));
    }

    #[test]
    fn it_agrees_with_a_list_of_everything_seen() {
        let (mut w, mut seen, mut at, mut state) = (Window::default(), BTreeSet::new(), 5000u32, 1u32);
        for _ in 0..50_000 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let jump = state >> 16;
            let counter = if jump.is_multiple_of(50) { at + jump % 3000 } else { at + 3 - jump % 1100 };
            let highest = seen.last().copied().unwrap_or(0);
            let expected = !seen.contains(&counter) && (counter > highest || highest - counter < SIZE);
            assert_eq!(w.is_fresh(counter), expected, "{counter} after {highest}");
            if expected {
                assert_eq!(w.mark(counter), counter > highest);
                seen.insert(counter);
                at = at.max(counter);
            }
        }
    }
}
