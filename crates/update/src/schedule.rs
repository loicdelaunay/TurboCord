use std::hash::{BuildHasher, RandomState};
use std::time::{Duration, SystemTime};

pub const INTERVAL: Duration = Duration::from_secs(24 * 3600);
const JITTER: Duration = Duration::from_secs(2 * 3600);

/// How long to wait before the next check, `last` being the previous attempt of
/// this run of the app, successful or not: at start, then about every 24 hours.
/// Call it once after each check and sleep for the result; nothing polls.
pub fn next_check(last: Option<SystemTime>, now: SystemTime) -> Duration {
    // A hasher with random keys is all the randomness this needs.
    let random = RandomState::new().hash_one(0) as f64 / u64::MAX as f64;
    wait(last, now, random)
}

/// `random` in [0, 1] spreads the checks of all users over two hours.
fn wait(last: Option<SystemTime>, now: SystemTime, random: f64) -> Duration {
    let Some(last) = last else { return Duration::ZERO };
    // A clock set back would otherwise stop the checks for as long.
    let elapsed = now.duration_since(last).unwrap_or(Duration::ZERO);
    (INTERVAL + JITTER.mul_f64(random)).saturating_sub(elapsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_start_then_every_day_with_some_jitter() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let hour = Duration::from_secs(3600);
        assert_eq!(next_check(None, now), Duration::ZERO);
        assert_eq!(wait(Some(now), now, 0.0), 24 * hour);
        assert_eq!(wait(Some(now), now, 1.0), 26 * hour);
        assert_eq!(wait(Some(now - 20 * hour), now, 0.5), 5 * hour);
        // The computer slept for a week, or its clock went back by a year.
        assert_eq!(wait(Some(now - 168 * hour), now, 0.5), Duration::ZERO);
        assert_eq!(wait(Some(now + 9000 * hour), now, 0.0), 24 * hour);
        let some = next_check(Some(now), now);
        assert!((24 * hour..=26 * hour).contains(&some));
    }
}
