//! The second factor of our account, and its end.
//!
//! Only for self-hosted servers: for an official account, discord.com is the
//! place to do this.

use super::{Rest, answer};
use crate::{Error, Password, Result, Token};
use serde::Deserialize;
use serde_json::json;

/// Replaces the authenticator application once, when it is lost.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default)]
pub struct BackupCode {
    pub code: String,
    pub consumed: bool,
}

answer! {
    /// Where the account is logged in.
    AccountSession {
        #[serde(rename = "id_hash")]
        id: String,
        #[serde(rename = "approx_last_used_time")]
        last_used: String,
        client_info: SessionClient,
        /// Only some servers say which one is this one.
        current: bool,
    }

    SessionClient {
        os: Option<String>,
        platform: Option<String>,
        location: Option<String>,
    }
}

impl Rest {
    pub async fn sessions(&self) -> Result<Vec<AccountSession>> {
        #[derive(Deserialize)]
        struct Sessions {
            user_sessions: Vec<AccountSession>,
        }
        Ok(self.get("/auth/sessions").receive::<Sessions>("sessions").await?.user_sessions)
    }

    /// Logs out other devices, given by [`AccountSession::id`].
    pub async fn end_sessions(&self, sessions: &[String], password: &Password) -> Result<()> {
        let body = json!({ "session_id_hashes": sessions, "password": password });
        self.post("/auth/sessions/logout").json(&body).done().await
    }

    fn self_hosted(&self) -> Result<()> {
        if self.endpoints().quirks.official { Err(Error::Unsupported) } else { Ok(()) }
    }

    /// Asks for a code at each login from now on. `secret` comes from
    /// [`crate::auth::totp_secret`], and `code` from the application it was given
    /// to. The other sessions end; the token returned is already in use here.
    pub async fn enable_totp(&self, password: &Password, secret: &str, code: &str) -> Result<(Token, Vec<BackupCode>)> {
        #[derive(Deserialize)]
        struct Enabled {
            token: Token,
            backup_codes: Vec<BackupCode>,
        }
        self.self_hosted()?;
        let body = json!({ "password": password, "secret": secret, "code": code.trim() });
        let enabled: Enabled = self.post("/users/@me/mfa/totp/enable").json(&body).receive("second factor").await?;
        self.set_token(Some(enabled.token.clone()));
        Ok((enabled.token, enabled.backup_codes))
    }

    /// Answers [`Error::MfaRequired`] first. The token returned is already in use here.
    pub async fn disable_totp(&self) -> Result<Token> {
        #[derive(Deserialize)]
        struct Disabled {
            token: Token,
        }
        self.self_hosted()?;
        let disabled: Disabled =
            self.post("/users/@me/mfa/totp/disable").json(&json!({})).receive("second factor").await?;
        self.set_token(Some(disabled.token.clone()));
        Ok(disabled.token)
    }

    /// New codes, which make the former ones useless. Answers [`Error::MfaRequired`] first.
    pub async fn renew_backup_codes(&self, password: &Password) -> Result<Vec<BackupCode>> {
        #[derive(Deserialize)]
        struct Codes {
            backup_codes: Vec<BackupCode>,
        }
        self.self_hosted()?;
        let body = json!({ "password": password, "regenerate": true });
        Ok(self.post("/users/@me/mfa/codes").json(&body).receive::<Codes>("codes").await?.backup_codes)
    }

    /// Deletes the account for good. Its messages stay, without its name. Refused
    /// with the code 40011 to the owner of a guild.
    pub async fn delete_account(&self, password: &Password) -> Result<()> {
        self.self_hosted()?;
        self.post("/users/@me/delete").json(&json!({ "password": password })).done().await?;
        self.set_token(None);
        Ok(())
    }
}
