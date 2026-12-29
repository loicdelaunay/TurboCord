use std::time::{Duration, Instant};

/// What may leave at once after a silence, or because a thread was woken up late.
const AHEAD: Duration = Duration::from_millis(30);
const LEAST: f64 = 6_000.;

/// Spreads what leaves over time: a whole picture at once would fill the queues on the way, and
/// the sound of everybody would wait behind it.
#[derive(Clone, Copy, Debug)]
pub struct Pacer {
    /// Bytes. Below zero, wait.
    credit: f64,
    at: Instant,
}

impl Pacer {
    pub fn new(now: Instant) -> Self {
        Self { credit: LEAST, at: now }
    }

    fn bytes(rate: u32, time: Duration) -> f64 {
        f64::from(rate) / 8. * time.as_secs_f64()
    }

    /// Whether a packet may leave now, at `rate` bits per second.
    pub fn may(&mut self, rate: u32, now: Instant) -> bool {
        let won = Self::bytes(rate, now.saturating_duration_since(self.at));
        self.credit = (self.credit + won).min(Self::bytes(rate, AHEAD).max(LEAST));
        self.at = self.at.max(now);
        self.credit > 0.
    }

    pub fn spend(&mut self, bytes: usize) {
        self.credit -= bytes as f64;
    }

    /// When the next one may leave.
    pub fn when(&self, rate: u32) -> Instant {
        let missing = (-self.credit).max(0.) * 8. / f64::from(rate.max(1000));
        // A little more, for the credit not to be nothing.
        self.at + Duration::from_secs_f64(missing) + Duration::from_micros(100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_leaves_follows_the_rate_even_when_woken_up_late() {
        for late in [0, 1, 10, 25] {
            let start = Instant::now();
            let (mut pacer, mut now, mut sent) = (Pacer::new(start), start, 0);
            while now - start < Duration::from_secs(10) {
                while pacer.may(4_000_000, now) {
                    pacer.spend(1200);
                    sent += 1200;
                }
                let next = pacer.when(4_000_000);
                assert!(next > now && next - now < Duration::from_millis(5));
                now = next + Duration::from_millis(late);
            }
            let rate = f64::from(sent) * 8. / 10.;
            assert!((3_900_000. ..4_200_000.).contains(&rate), "{late} ms late: {rate}");
        }
        // After a long silence, not all that was not sent.
        let start = Instant::now();
        let mut pacer = Pacer::new(start);
        let (later, mut sent) = (start + Duration::from_secs(60), 0);
        while pacer.may(4_000_000, later) {
            pacer.spend(1200);
            sent += 1200;
        }
        assert!(sent <= 16_200, "{sent}");
    }
}
