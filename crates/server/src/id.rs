//! Identifiers, secrets and dates.

use sha2::{Digest, Sha256};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};
use turbocord_model::{Snowflake, id::DISCORD_EPOCH_MS};

/// Snowflakes that never repeat nor go backwards, even if the clock does.
pub struct Ids {
    /// Milliseconds since the Discord epoch, then a 12-bit counter.
    last: AtomicU64,
    worker: u64,
}

impl Ids {
    /// `worker` tells apart processes sharing a database (server and command
    /// line); `after` is the highest identifier already in use.
    pub fn new(worker: u8, after: Snowflake) -> Self {
        Self { last: AtomicU64::new((after.0 >> 22 << 12) | 0xfff), worker: u64::from(worker & 0x1f) }
    }

    pub fn next(&self) -> Snowflake {
        let now = now_ms().saturating_sub(DISCORD_EPOCH_MS) << 12;
        let step = |last: u64| now.max(last + 1);
        let last = self.last.try_update(Ordering::Relaxed, Ordering::Relaxed, |l| Some(step(l)));
        let n = step(last.unwrap_or_else(|l| l));
        Snowflake((n >> 12 << 22) | (self.worker << 12) | (n & 0xfff))
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system has no source of randomness");
    bytes
}

/// A random identifier that fits a signed 64-bit integer.
pub fn random_id() -> Snowflake {
    Snowflake((u64::from_le_bytes(random()) >> 1).max(1))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A code made to be read aloud and typed: no look-alike characters.
pub fn code<const N: usize>() -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz23456789A";
    random::<N>().iter().map(|b| char::from(ALPHABET[usize::from(b & 31)])).collect()
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// The date format of the Discord API.
pub fn iso(ms: u64) -> String {
    let t = OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).unwrap_or(OffsetDateTime::UNIX_EPOCH);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}000+00:00",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        t.millisecond()
    )
}

pub fn parse_iso(s: &str) -> Option<u64> {
    let t = OffsetDateTime::parse(s, &Rfc3339).ok()?.to_offset(UtcOffset::UTC);
    u64::try_from(t.unix_timestamp_nanos() / 1_000_000).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snowflakes_are_unique_and_increasing() {
        let ids = Ids::new(1, Snowflake(0));
        let all: Vec<_> = (0..20_000).map(|_| ids.next()).collect();
        assert!(all.windows(2).all(|w| w[0] < w[1]));
        // A clock set back must not reissue an identifier.
        let future = Snowflake::from_timestamp_ms(now_ms() + 3_600_000);
        assert!(Ids::new(0, future).next() > future);
    }

    #[test]
    fn dates_round_trip() {
        assert_eq!(iso(1_462_015_105_796), "2016-04-30T11:18:25.796000+00:00");
        assert_eq!(parse_iso("2016-04-30T13:18:25.796+02:00"), Some(1_462_015_105_796));
        assert_eq!(parse_iso("yesterday"), None);
    }
}
