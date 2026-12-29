/// Whether `a` comes after `b`, among sequence numbers that start again at 0 after 65535.
pub const fn is_newer(a: u16, b: u16) -> bool {
    let ahead = a.wrapping_sub(b);
    ahead != 0 && ahead < 0x8000
}

/// Gives sequence numbers that never start again, by assuming that each one is within half a
/// turn of the highest seen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unwrapper(Option<u64>);

impl Unwrapper {
    pub fn unwrap(&mut self, sequence: u16) -> u64 {
        // One turn ahead, for packets older than the first one.
        let highest = self.0.unwrap_or(0x1_0000 + u64::from(sequence));
        let full = highest.saturating_add_signed(i64::from(sequence.wrapping_sub(highest as u16) as i16));
        self.0 = Some(highest.max(full));
        full
    }

    /// The highest number seen, as receiver reports carry it: turns, then sequence number.
    pub fn highest(&self) -> Option<u32> {
        self.0.map(|highest| highest.wrapping_sub(0x1_0000) as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_go_on_after_a_turn() {
        assert!(is_newer(0, 65535) && is_newer(5, 4));
        assert!(!is_newer(4, 4) && !is_newer(65535, 0) && !is_newer(0, 0x8000));
        let mut u = Unwrapper::default();
        assert_eq!(u.highest(), None);
        let first = u.unwrap(1);
        assert_eq!(u.unwrap(65535), first - 2);
        assert_eq!(u.unwrap(2), first + 1);
        assert_eq!(u.highest(), Some(2));
        for n in [0x7000, 0xE000, 0x4000] {
            u.unwrap(n);
        }
        assert_eq!(u.unwrap(0x4001), first + 0x1_4000);
        assert_eq!(u.highest(), Some(0x1_4001));
        assert_eq!(u.unwrap(0xFFFF), first + 0xFFFE);
        assert_eq!(u.highest(), Some(0x1_4001));
    }
}
