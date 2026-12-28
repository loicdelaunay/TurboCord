//! What the developer mode's network inspector is told, without any secret.

use serde::de::{DeserializeSeed, Deserializer, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::{
    fmt::{self, Write},
    sync::Arc,
    time::{Duration, SystemTime},
};

/// Receives a record for every request and frame. Called from the network
/// side: it must return at once. Without one, nothing is computed.
pub trait Inspector: Send + Sync {
    fn record(&self, entry: Record);

    /// Asked before preparing a record, so that a paused inspector costs nothing.
    fn enabled(&self) -> bool {
        true
    }
}

/// The inspector to fill a record for, if someone is looking.
pub(crate) fn watching(inspector: &Option<Arc<dyn Inspector>>) -> Option<&dyn Inspector> {
    inspector.as_deref().filter(|i| i.enabled())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    Sent,
    Received,
}

/// Payloads are JSON text with secrets replaced, cut after a few kilobytes.
#[derive(Clone, Debug)]
pub enum Record {
    Rest {
        at: SystemTime,
        method: String,
        /// With its query string, without the host.
        path: String,
        /// `None` when no answer came.
        status: Option<u16>,
        duration: Duration,
        /// Starts at 1, goes up when the request is retried.
        attempt: u32,
        sent: usize,
        received: usize,
        request: Option<String>,
        response: Option<String>,
    },
    Gateway {
        at: SystemTime,
        direction: Direction,
        opcode: u8,
        event: Option<String>,
        sequence: Option<u64>,
        /// Once decompressed.
        size: usize,
        /// On the network.
        wire_size: usize,
        payload: Option<String>,
    },
}

const MAX_TEXT: usize = 32 * 1024;
const REDACTED: &str = "[redacted]";

/// A copy of `json` that is safe to show, or `None` when it is not JSON.
///
/// Written while reading, so that a huge payload costs no more than its cut copy.
pub(crate) fn redact(json: &[u8]) -> Option<String> {
    let mut out = String::new();
    let result = Redact(&mut out).deserialize(&mut serde_json::Deserializer::from_slice(json));
    if out.len() >= MAX_TEXT {
        out.push('…');
        return Some(out);
    }
    result.is_ok().then_some(out)
}

/// Requests whose whole body is made of secrets.
pub(crate) fn is_secret_path(path: &str) -> bool {
    path.starts_with("/auth/") || path.starts_with("/mfa/") || path.contains("/remote-auth/")
}

fn is_secret_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    ["token", "password", "ticket", "authorization", "secret", "captcha"].iter().any(|s| key.contains(s))
        || matches!(key.as_str(), "email" | "phone" | "login" | "code_verifier" | "session_id" | "upload_url")
}

struct Redact<'a>(&'a mut String);

impl Redact<'_> {
    fn text<E: serde::de::Error>(self, value: &str) -> Result<(), E> {
        // A webhook's address contains its token.
        let value = if value.contains("/webhooks/") { REDACTED } else { value };
        let left = MAX_TEXT.saturating_sub(self.0.len());
        let cut = value.floor_char_boundary(left);
        self.0.push_str(&serde_json::to_string(&value[..cut]).unwrap_or_default());
        self.full()
    }

    fn write<E: serde::de::Error>(self, value: impl fmt::Display) -> Result<(), E> {
        let _ = write!(self.0, "{value}");
        self.full()
    }

    /// Stops the parser once enough has been written.
    fn full<E: serde::de::Error>(self) -> Result<(), E> {
        if self.0.len() >= MAX_TEXT { Err(E::custom("cut")) } else { Ok(()) }
    }
}

impl<'de> DeserializeSeed<'de> for Redact<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Redact<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON")
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        self.write("null")
    }
    fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<(), E> {
        self.write(v)
    }
    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<(), E> {
        self.write(v)
    }
    fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<(), E> {
        self.write(v)
    }
    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<(), E> {
        self.write(v)
    }
    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<(), E> {
        self.text(v)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        self.0.push('[');
        loop {
            let start = self.0.len();
            if !self.0.ends_with('[') {
                self.0.push(',');
            }
            if seq.next_element_seed(Redact(self.0))?.is_none() {
                self.0.truncate(start);
                break;
            }
        }
        self.0.push(']');
        self.full()
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        self.0.push('{');
        let mut first = true;
        while let Some(key) = map.next_key::<String>()? {
            if !std::mem::take(&mut first) {
                self.0.push(',');
            }
            Redact(self.0).text::<A::Error>(&key)?;
            self.0.push(':');
            if is_secret_key(&key) {
                map.next_value::<IgnoredAny>()?;
                Redact(self.0).text::<A::Error>(REDACTED)?;
            } else {
                map.next_value_seed(Redact(self.0))?;
            }
        }
        self.0.push('}');
        if self.0.len() >= MAX_TEXT { Err(A::Error::custom("cut")) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_replaced_and_the_rest_kept() {
        let json = r#"{"token":"abc","d":{"Auth_Token":{"x":"abc"},"email":"abc@d","list":[1,-2,[],[[]],{},null,true,1.5,"é\""]},"url":"https://x/webhooks/1/abc","password":null}"#;
        let text = redact(json.as_bytes()).unwrap();
        assert!(!text.contains("abc"), "{text}");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["d"]["list"], serde_json::json!([1, -2, [], [[]], {}, null, true, 1.5, "é\""]));
        assert_eq!(value["d"]["Auth_Token"], REDACTED);
        assert_eq!(redact(b"<html>"), None);
    }

    #[test]
    fn long_payloads_are_cut() {
        let json = serde_json::to_string(&vec!["é".repeat(100); 10_000]).unwrap();
        let text = redact(json.as_bytes()).unwrap();
        assert!(text.len() < MAX_TEXT + 16 && text.ends_with('…'));
        let single = redact(serde_json::to_string(&"é".repeat(MAX_TEXT)).unwrap().as_bytes()).unwrap();
        assert!(single.len() < MAX_TEXT + 16);
    }
}
