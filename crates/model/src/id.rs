use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::{fmt, str::FromStr};

/// Milliseconds between the Unix epoch and the first instant of 2015.
pub const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

/// A Discord identifier. Sent as a string on the wire, accepted as a string or
/// a number.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Snowflake(pub u64);

impl Snowflake {
    /// Creation time, in milliseconds since the Unix epoch.
    pub const fn timestamp_ms(self) -> u64 {
        (self.0 >> 22) + DISCORD_EPOCH_MS
    }

    /// The smallest identifier created at `ms`, to page through history by date.
    pub const fn from_timestamp_ms(ms: u64) -> Self {
        Self(ms.saturating_sub(DISCORD_EPOCH_MS) << 22)
    }
}

impl fmt::Display for Snowflake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Debug for Snowflake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

impl FromStr for Snowflake {
    type Err = std::num::ParseIntError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse().map(Self)
    }
}

impl Serialize for Snowflake {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Snowflake {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl de::Visitor<'_> for V {
            type Value = Snowflake;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a snowflake")
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Snowflake, E> {
                Ok(Snowflake(v))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Snowflake, E> {
                u64::try_from(v).map(Snowflake).map_err(E::custom)
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Snowflake, E> {
                v.parse().map_err(E::custom)
            }
        }
        d.deserialize_any(V)
    }
}

/// Which server something lives on: official Discord, or a self-hosted one.
///
/// Local to this device, assigned when the instance is added and stable
/// afterwards. It never travels over the network.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct InstanceId(pub u16);

/// An identifier together with the server that issued it.
///
/// Two servers can issue the same snowflake, so a bare one must never decide
/// where a request goes. Every command that touches the network takes a `Key`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct Key {
    pub instance: InstanceId,
    pub id: Snowflake,
}

impl Key {
    pub const fn new(instance: InstanceId, id: Snowflake) -> Self {
        Self { instance, id }
    }

    /// Another object on the same server.
    pub const fn with(self, id: Snowflake) -> Self {
        Self { instance: self.instance, id }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snowflake_accepts_strings_and_numbers() {
        assert_eq!(serde_json::from_str::<Snowflake>("\"175928847299117063\"").unwrap().0, 175928847299117063);
        assert_eq!(serde_json::from_str::<Snowflake>("42").unwrap().0, 42);
        assert!(serde_json::from_str::<Snowflake>("\"abc\"").is_err());
        assert_eq!(serde_json::to_string(&Snowflake(42)).unwrap(), "\"42\"");
    }

    #[test]
    fn snowflake_timestamp_round_trips() {
        // Example from Discord's reference documentation.
        assert_eq!(Snowflake(175928847299117063).timestamp_ms(), 1462015105796);
        assert_eq!(Snowflake::from_timestamp_ms(1462015105796).timestamp_ms(), 1462015105796);
    }
}
