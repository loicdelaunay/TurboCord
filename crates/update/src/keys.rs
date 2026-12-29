use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The keys app updates are signed with. See `docs/RELEASING.md`.
const APP: &str = include_str!("../keys/app.pub");

/// The keys embedded in this build: the current one and, during a rotation, the
/// next one. Empty when the project has no key yet, which disables app updates.
pub fn app_keys() -> Vec<PublicKey> {
    // A test makes sure that the file is valid.
    parse_all(APP).unwrap_or_default()
}

fn parse_all(text: &str) -> Result<Vec<PublicKey>> {
    let lines = text.lines().map(str::trim);
    let keys: Vec<_> = lines
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("untrusted comment:"))
        .map(PublicKey::parse)
        .collect::<Result<_>>()?;
    if keys.len() > 2 { Err(Error::PublicKey) } else { Ok(keys) }
}

/// A minisign public key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PublicKey {
    text: String,
    key: minisign_verify::PublicKey,
}

impl PublicKey {
    /// Reads the base64 form, or the content of a `.pub` file.
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or_default();
        let key = minisign_verify::PublicKey::from_base64(text).map_err(|_| Error::PublicKey)?;
        Ok(Self { text: text.to_owned(), key })
    }

    pub(crate) fn verify(&self, bytes: &[u8], signature: &minisign_verify::Signature) -> bool {
        self.key.verify(bytes, signature, false).is_ok()
    }
}

impl TryFrom<String> for PublicKey {
    type Error = Error;
    fn try_from(text: String) -> Result<Self> {
        Self::parse(&text)
    }
}

impl From<PublicKey> for String {
    fn from(key: PublicKey) -> Self {
        key.text
    }
}

impl fmt::Display for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use minisign::{KeyAlgorithm, KeyPair};

    fn generate() -> String {
        KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap().pk.to_box().unwrap().into_string()
    }

    #[test]
    fn the_embedded_file_is_valid() {
        parse_all(APP).unwrap();
    }

    #[test]
    fn a_key_file_may_be_empty_or_hold_two_keys() {
        assert_eq!(parse_all("").unwrap(), []);
        assert_eq!(parse_all("# nothing yet\n\n").unwrap(), []);
        let (a, b, c) = (generate(), generate(), generate());
        let keys = parse_all(&format!("# current\n{a}\n# next\n{b}\n")).unwrap();
        assert_eq!(keys, [PublicKey::parse(&a).unwrap(), PublicKey::parse(&b).unwrap()]);
        assert!(parse_all(&format!("{a}{b}{c}")).is_err());
        assert!(parse_all("not a key").is_err());
    }
}
