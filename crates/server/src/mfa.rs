//! The second factor: codes of an authenticator application, backup codes, and
//! short-lived proofs that one of them was given.

use crate::{
    app::{Ctx, Tx},
    auth::Login,
    error::{Error, Result},
    id::{code, now_ms, random, sha256},
    limit,
    store::{Sql, ToDb},
};
use aws_lc_rs::hmac;
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use turbocord_model::Snowflake;

const PERIOD_MS: u64 = 30_000;
const BACKUP_CODES: usize = 10;

/// What a [`Signer`] vouches for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// The password was right, a code is still needed. Bound to that password.
    Login = 1,
    /// A sensitive action was refused for want of a code. Bound to a login.
    Challenge = 2,
    /// A code was given a moment ago. Bound to a login.
    Proof = 3,
}

impl Purpose {
    const fn lifetime_ms(self) -> u64 {
        match self {
            Self::Login | Self::Challenge => 600_000,
            Self::Proof => 300_000,
        }
    }
}

/// Signs what clients have to bring back, which spares remembering it. The key
/// lasts as long as the process.
pub struct Signer(hmac::Key);

impl Default for Signer {
    fn default() -> Self {
        Self(hmac::Key::new(hmac::HMAC_SHA256, &random::<32>()))
    }
}

impl Signer {
    pub fn sign(&self, purpose: Purpose, user: Snowflake, bound: u64) -> String {
        self.sign_until(purpose, user, bound, now_ms() + purpose.lifetime_ms())
    }

    fn sign_until(&self, purpose: Purpose, user: Snowflake, bound: u64, until: u64) -> String {
        let mut data = vec![purpose as u8];
        data.extend([user.0, bound, until].iter().flat_map(|n| n.to_le_bytes()));
        data.extend_from_slice(hmac::sign(&self.0, &data).as_ref());
        BASE64_URL_SAFE_NO_PAD.encode(data)
    }

    /// The user and what it was bound to, if this is ours, for that purpose, and recent.
    pub fn open(&self, purpose: Purpose, signed: &str) -> Option<(Snowflake, u64)> {
        let data = BASE64_URL_SAFE_NO_PAD.decode(signed).ok()?;
        let (body, tag) = data.split_at_checked(25)?;
        hmac::verify(&self.0, body, tag).ok()?;
        let (kind, numbers) = body.split_first()?;
        let [user, bound, until] = numbers.as_chunks::<8>().0 else { return None };
        let valid = *kind == purpose as u8 && u64::from_le_bytes(*until) > now_ms();
        valid.then(|| (Snowflake(u64::from_le_bytes(*user)), u64::from_le_bytes(*bound)))
    }
}

/// Changes with the password.
pub fn fingerprint(password_hash: &str) -> u64 {
    let hash = sha256(password_hash.as_bytes());
    u64::from_le_bytes(*hash.first_chunk().unwrap_or(&[0; 8]))
}

/// The secret as authenticator applications receive it.
pub fn read_secret(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut buffer, mut bits) = (Vec::new(), 0u32, 0);
    for c in text.bytes().filter(|c| !matches!(c, b' ' | b'-' | b'=')) {
        let value = match c.to_ascii_uppercase() {
            c @ b'A'..=b'Z' => c - b'A',
            c @ b'2'..=b'7' => c - b'2' + 26,
            _ => return None,
        };
        buffer = buffer << 5 | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    (16..=64).contains(&out.len()).then_some(out)
}

/// RFC 6238 with the settings every application supports: SHA-1, 6 digits, 30 seconds.
fn totp(secret: &[u8], step: u64) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    let tag = hmac::sign(&key, &step.to_be_bytes());
    let tag = tag.as_ref();
    let offset = usize::from(tag[tag.len() - 1] & 15);
    let number = tag[offset..offset + 4].iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) & 0x7fff_ffff;
    format!("{:06}", number % 1_000_000)
}

/// The period a code is for, the clock of a phone being a little off at times.
pub fn matching_step(secret: &[u8], code: &str) -> Option<u64> {
    let now = now_ms() / PERIOD_MS;
    (now - 1..=now + 1).find(|step| totp(secret, *step) == code)
}

/// As typed: spaces and dashes do not count.
fn normalize(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).take(64).collect::<String>().to_lowercase()
}

impl Ctx<'_> {
    /// Refuses a sensitive action until the second factor is given, for accounts having one.
    pub fn require_mfa(&self, me: &Login) -> Result<()> {
        if me.proven || !self.has_mfa(me.user)? {
            return Ok(());
        }
        Err(Error::Mfa(self.app.signer.sign(Purpose::Challenge, me.user, me.id.0)))
    }

    pub fn has_mfa(&self, user: Snowflake) -> Result<bool> {
        Ok(self.exists("SELECT 1 FROM users WHERE id = ? AND totp IS NOT NULL", [user.db()])?)
    }
}

impl Tx<'_> {
    /// Checks a code of either kind, and uses it up.
    pub fn use_code(&self, user: Snowflake, given: &str) -> Result<()> {
        let given = normalize(given);
        let sql = "SELECT totp FROM users WHERE id = ? AND totp IS NOT NULL";
        let secret: Vec<u8> = self.one(sql, [user.db()], |r| r.get(0))?.ok_or(Error::MFA_NOT_ENROLLED)?;
        if let Some(step) = matching_step(&secret, &given) {
            let sql = "UPDATE users SET totp_step = ?1 WHERE id = ?2 AND totp_step < ?1";
            return if self.run(sql, [step.db(), user.db()])? > 0 { Ok(()) } else { Err(Error::MFA_CODE) };
        }
        let sql = "DELETE FROM backup_codes WHERE user_id = ? AND hash = ?";
        if self.run(sql, (user.db(), sha256(given.as_bytes())))? > 0 { Ok(()) } else { Err(Error::MFA_CODE) }
    }

    /// Replaces the backup codes. Only their hashes are kept: this is the one time they are shown.
    pub fn renew_backup_codes(&self, user: Snowflake) -> Result<Vec<String>> {
        self.run("DELETE FROM backup_codes WHERE user_id = ?", [user.db()])?;
        let mut codes = Vec::with_capacity(BACKUP_CODES);
        for _ in 0..BACKUP_CODES {
            let new = code::<12>().to_lowercase();
            self.run("INSERT INTO backup_codes (user_id, hash) VALUES (?, ?)", (user.db(), sha256(new.as_bytes())))?;
            codes.push(format!("{}-{}-{}", &new[..4], &new[4..8], &new[8..]));
        }
        Ok(codes)
    }
}

/// Six digits do not resist many attempts.
pub fn limit_attempts(app: &crate::app::App, user: Snowflake) -> Result<()> {
    app.limits.check(limit::MFA, user)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_follow_the_standard() {
        // RFC 6238, appendix B, last six digits.
        let secret = b"12345678901234567890";
        for (seconds, code) in [(59, "287082"), (1111111109, "081804"), (20000000000, "353130")] {
            assert_eq!(totp(secret, seconds / 30), code);
        }
        assert_eq!(read_secret("GEZD GNBV-GY3TQOJQGEZDGNBVGY3TQOJQ").unwrap(), secret);
        for bad in ["", "GEZDGNBV", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJ1"] {
            assert!(read_secret(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn signatures_are_for_one_purpose_and_one_moment() {
        let (signer, user) = (Signer::default(), Snowflake(5));
        let signed = signer.sign(Purpose::Login, user, 7);
        assert_eq!(signer.open(Purpose::Login, &signed), Some((user, 7)));
        assert_eq!(signer.open(Purpose::Proof, &signed), None);
        assert_eq!(Signer::default().open(Purpose::Login, &signed), None);
        assert_eq!(signer.open(Purpose::Login, &signer.sign_until(Purpose::Login, user, 7, now_ms())), None);
        assert_eq!(signer.open(Purpose::Login, "AAAA"), None);
        let altered = signed.replacen(&signed[..2], if signed.starts_with("AQ") { "Ag" } else { "AQ" }, 1);
        assert_eq!(signer.open(Purpose::Challenge, &altered), None);
    }
}
