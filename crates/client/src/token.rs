use crate::{Error, Result};
use reqwest::header::HeaderValue;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::{fmt, sync::Arc};
use zeroize::Zeroizing;

/// An account's token. Never printed, and wiped from memory with its last clone.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(Arc<Zeroizing<String>>);

impl Token {
    /// Accepts what people paste: surrounding spaces and quotes are dropped.
    pub fn new(raw: &str) -> Result<Self> {
        let raw = raw.trim().trim_matches('"').trim();
        if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(Error::InvalidToken);
        }
        Ok(Self(Arc::new(Zeroizing::new(raw.to_owned()))))
    }

    /// The secret itself, for the system keyring.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub(crate) fn header(&self) -> Result<HeaderValue> {
        let mut value = HeaderValue::from_str(self.expose()).map_err(|_| Error::InvalidToken)?;
        value.set_sensitive(true);
        Ok(value)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token([redacted])")
    }
}

impl<'de> Deserialize<'de> for Token {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Zeroizing::new(String::deserialize(d)?);
        Self::new(&raw).map_err(de::Error::custom)
    }
}

/// A password on its way to the server, handled like a [`Token`].
#[derive(Clone)]
pub struct Password(Zeroizing<String>);

impl Password {
    pub fn new(password: &str) -> Self {
        Self(Zeroizing::new(password.to_owned()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password([redacted])")
    }
}

impl Serialize for Password {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_tokens_are_cleaned_and_never_printed() {
        let token = Token::new(" \"abc.def\"\n").unwrap();
        assert_eq!(token.expose(), "abc.def");
        assert!(!format!("{token:?} {:?}", token.header().unwrap()).contains("abc"));
        for bad in ["", "  ", "a b", "é", "a\nb"] {
            assert!(Token::new(bad).is_err(), "{bad:?}");
        }
    }
}
