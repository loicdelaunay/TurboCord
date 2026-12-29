//! Obtaining a token. Use a [`Rest`] created without one.

mod qr;

pub use qr::{QrState, QrUser, qr};

use crate::{Error, MfaMethod, Password, Rest, Result, Token, rest::encode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fmt;
use turbocord_model::Snowflake;

#[derive(Clone, Debug)]
pub enum Login {
    Token(Token),
    MfaRequired(MfaLogin),
}

/// A login waiting for its second factor.
#[derive(Clone)]
pub struct MfaLogin {
    ticket: String,
    instance: Option<String>,
    /// Empty when only a security key is accepted, which this client cannot use.
    pub methods: Vec<MfaMethod>,
}

impl fmt::Debug for MfaLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MfaLogin").field("methods", &self.methods).finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Granted {
    token: Token,
}

/// `login` is an e-mail address or a phone number.
pub async fn login(rest: &Rest, login: &str, password: &str) -> Result<Login> {
    #[derive(Deserialize)]
    struct Answer {
        token: Option<Token>,
        ticket: Option<String>,
        login_instance_id: Option<String>,
        #[serde(default)]
        totp: Option<bool>,
        #[serde(default)]
        sms: Option<bool>,
        #[serde(default)]
        backup: Option<bool>,
        #[serde(default)]
        webauthn: Option<serde_json::Value>,
    }
    let body = json!({ "login": login.trim(), "password": password, "undelete": false });
    let answer: Answer = rest.post("/auth/login").json(&body).anonymous().receive("login").await?;
    if let Some(token) = answer.token {
        return Ok(Login::Token(token));
    }
    let ticket = answer.ticket.ok_or(Error::Protocol("neither a token nor a ticket"))?;
    let offered = [(answer.totp, MfaMethod::Totp), (answer.sms, MfaMethod::Sms), (answer.backup, MfaMethod::Backup)];
    let mut methods: Vec<_> = offered.into_iter().filter(|(on, _)| *on == Some(true)).map(|(_, m)| m).collect();
    // Spacebar does not say that it expects a code from an application.
    if answer.totp.is_none() && answer.webauthn.is_none() {
        methods.insert(0, MfaMethod::Totp);
    }
    Ok(Login::MfaRequired(MfaLogin { ticket, instance: answer.login_instance_id, methods }))
}

/// Sends a code by text message. Returns the number, mostly hidden.
pub async fn send_sms(rest: &Rest, pending: &MfaLogin) -> Result<String> {
    #[derive(Deserialize)]
    struct Sent {
        phone: String,
    }
    let body = json!({ "ticket": pending.ticket });
    Ok(rest.post("/auth/mfa/sms/send").json(&body).anonymous().receive::<Sent>("phone").await?.phone)
}

/// Ends a login with a second factor. It can be called again after a wrong code.
pub async fn verify(rest: &Rest, pending: &MfaLogin, method: MfaMethod, code: &str) -> Result<Token> {
    let code: String = code.chars().filter(|c| c.is_alphanumeric()).collect();
    let mut body = json!({ "ticket": pending.ticket, "code": code });
    if let Some(instance) = &pending.instance {
        body["login_instance_id"] = instance.as_str().into();
    }
    // Spacebar takes backup codes at the same place as the others.
    let method = if rest.endpoints().quirks.official { method } else { MfaMethod::Totp };
    let path = format!("/auth/mfa/{}", method.wire());
    Ok(rest.post(path).json(&body).anonymous().receive::<Granted>("login").await?.token)
}

/// A new account on a self-hosted instance.
#[derive(Clone, Debug, Serialize)]
pub struct Registration {
    pub username: String,
    pub password: Password,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invite: Option<String>,
    /// `YYYY-MM-DD`, asked by some servers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_of_birth: Option<String>,
    /// Whether the user accepted the rules of the server.
    pub consent: bool,
}

/// Refused with [`Error::Unsupported`] on official Discord, where accounts are
/// created on discord.com.
pub async fn register(rest: &Rest, registration: &Registration) -> Result<Token> {
    if rest.endpoints().quirks.official {
        return Err(Error::Unsupported);
    }
    let call = rest.post("/auth/register").json(registration).anonymous();
    Ok(call.receive::<Granted>("registration").await?.token)
}

/// Makes the token useless everywhere, then forgets it.
pub async fn logout(rest: &Rest) -> Result<()> {
    match rest.post("/auth/logout").json(&json!({})).done().await {
        // Already dead, which is what was wanted.
        Ok(()) | Err(Error::Unauthorized) => {
            rest.set_token(None);
            Ok(())
        }
        Err(e) => Err(e),
    }
}

/// A new secret for an authenticator application, in base32.
pub fn totp_secret() -> Result<String> {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut bytes = [0; 32];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| Error::Protocol("no source of randomness"))?;
    Ok(bytes.iter().map(|b| char::from(ALPHABET[usize::from(b & 31)])).collect())
}

/// What to show as a QR code to an authenticator application.
pub fn totp_address(instance: &str, username: &str, secret: &str) -> String {
    let (instance, username) = (encode(instance), encode(username));
    format!("otpauth://totp/{instance}:{username}?secret={secret}&issuer={instance}")
}

/// Exchanges what the QR code login gave for the token, still encrypted.
async fn exchange(rest: &Rest, ticket: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Encrypted {
        encrypted_token: String,
    }
    let call = rest.post("/users/@me/remote-auth/login").json(&json!({ "ticket": ticket })).anonymous();
    Ok(call.receive::<Encrypted>("login").await?.encrypted_token)
}

/// The account that scanned a QR code, before it approves the login.
fn parse_user(payload: &str) -> Option<QrUser> {
    let mut parts = payload.splitn(4, ':');
    let id: Snowflake = parts.next()?.parse().ok()?;
    let (_discriminator, avatar, username) = (parts.next()?, parts.next()?, parts.next()?);
    let avatar = (avatar != "0" && !avatar.is_empty()).then(|| avatar.to_owned());
    Some(QrUser { id, username: username.to_owned(), avatar })
}
