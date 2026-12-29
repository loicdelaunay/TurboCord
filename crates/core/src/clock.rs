//! Dates, as milliseconds since the Unix epoch.

use std::time::{SystemTime, UNIX_EPOCH};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// Reads the ISO 8601 dates of the protocol.
pub fn parse_iso(text: &str) -> Option<u64> {
    let date = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    u64::try_from(date.unix_timestamp_nanos() / 1_000_000).ok()
}

pub fn to_iso(ms: u64) -> String {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .ok()
        .and_then(|d| d.format(&Rfc3339).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_dates_round_trip() {
        assert_eq!(parse_iso("2016-04-30T11:18:25.796000+00:00"), Some(1_462_015_105_796));
        assert_eq!(parse_iso(&to_iso(1_462_015_105_796)), Some(1_462_015_105_796));
        assert_eq!(parse_iso("yesterday"), None);
    }
}
