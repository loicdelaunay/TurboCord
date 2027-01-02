use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::Value;
use std::time::Duration;
use turbocord_model::ApiError;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything the interface has to react to differently is a variant of its own.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The token is dead: forget it and log in again.
    #[error("the instance refused the token")]
    Unauthorized,
    /// Never solved here: the user has to do this action in the official client.
    #[error("the instance asks for a CAPTCHA")]
    Captcha,
    /// A sensitive action: call [`crate::Rest::verify_mfa`], then try again.
    #[error("the instance asks for multi-factor authentication")]
    MfaRequired(MfaChallenge),
    #[error("the account is suspended")]
    Suspended,
    /// The login comes from a new place: the user has to follow the link received by e-mail.
    #[error("the instance wants this login confirmed by e-mail")]
    ConfirmLoginByEmail,
    /// Reported only when waiting would be too long; `None` when the server gave no delay.
    #[error("rate limited")]
    RateLimited { retry_after: Option<Duration> },
    /// Search is still being prepared by the server.
    #[error("the search index is not ready")]
    Indexing,
    #[error("the instance answered {status}: {}", .error.message)]
    Api { status: u16, error: ApiError },
    /// Following it could hand the token to someone else.
    #[error("the instance redirected an API request")]
    Redirected,
    #[error("the network request failed: {0}")]
    Http(#[source] reqwest::Error),
    #[error("the WebSocket connection failed: {0}")]
    WebSocket(#[source] Box<tokio_tungstenite::tungstenite::Error>),
    #[error("the connection timed out")]
    Timeout,
    /// The payload may hold private data, so only its position is reported.
    #[error("unexpected answer from the instance ({what}, line {line}, column {column})")]
    Decode { what: &'static str, line: usize, column: usize },
    #[error("protocol error: {0}")]
    Protocol(&'static str),
    #[error("could not read the file to send: {0}")]
    File(#[source] std::io::Error),
    #[error("not a valid server address")]
    InvalidAddress,
    /// Plain http is only accepted for this computer and private networks.
    #[error("refusing an unencrypted connection to a public server")]
    InsecureAddress,
    #[error("no compatible server at this address")]
    NotCompatible,
    #[error("not a valid token")]
    InvalidToken,
    #[error("not a PNG, JPEG, GIF or WebP image")]
    InvalidImage,
    #[error("not an MP3 or OGG sound")]
    InvalidSound,
    #[error("this instance does not offer this")]
    Unsupported,
}

/// One refused field of a form, as listed by the server.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FieldError {
    /// Dotted path, such as `username` or `embeds.0.title`.
    pub field: String,
    pub code: String,
    /// Written by the server, in the language asked for when it can.
    pub message: String,
}

impl Error {
    /// The code of an error answered by the API, `0` for any other.
    pub fn api_code(&self) -> u32 {
        if let Self::Api { error, .. } = self { error.code } else { 0 }
    }

    pub fn field_errors(&self) -> Vec<FieldError> {
        let mut found = Vec::new();
        if let Self::Api { error: ApiError { errors: Some(errors), .. }, .. } = self {
            collect(errors, &mut String::new(), &mut found);
        }
        found
    }

    pub(crate) fn decode(what: &'static str, e: &serde_json::Error) -> Self {
        Self::Decode { what, line: e.line(), column: e.column() }
    }

    /// The meaning of an unsuccessful answer. `authenticated` tells whether a
    /// token was sent, and so whether it can be the one refused.
    pub(crate) fn from_response(status: StatusCode, body: &[u8], authenticated: bool) -> Self {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Answer {
            captcha_key: Option<Value>,
            suspended_user_token: Option<Value>,
            mfa: Option<Value>,
        }

        if status.is_redirection() {
            return Self::Redirected;
        }
        let answer: Answer = serde_json::from_slice(body).unwrap_or_default();
        let mut error: ApiError = serde_json::from_slice(body).unwrap_or_default();
        if answer.captcha_key.is_some() {
            return Self::Captcha;
        }
        if answer.suspended_user_token.is_some() {
            return Self::Suspended;
        }
        if let Some(challenge) = answer.mfa.and_then(|v| MfaChallenge::deserialize(v).ok()) {
            return Self::MfaRequired(challenge);
        }
        // Spacebar answers 400 with this code where Discord answers 401.
        if authenticated && (status == StatusCode::UNAUTHORIZED || error.code == 40001) {
            return Self::Unauthorized;
        }
        if error.message.is_empty() {
            error.message = status.canonical_reason().unwrap_or("unknown error").to_owned();
        }
        let error = Self::Api { status: status.as_u16(), error };
        if error.field_errors().iter().any(|f| f.code == "ACCOUNT_LOGIN_VERIFICATION_EMAIL") {
            return Self::ConfirmLoginByEmail;
        }
        error
    }
}

fn collect(node: &Value, path: &mut String, found: &mut Vec<FieldError>) {
    let Value::Object(map) = node else { return };
    for (key, child) in map {
        if key == "_errors" {
            for e in child.as_array().into_iter().flatten() {
                let text = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
                found.push(FieldError { field: path.clone(), code: text("code"), message: text("message") });
            }
            continue;
        }
        let len = path.len();
        if len > 0 {
            path.push('.');
        }
        path.push_str(key);
        collect(child, path, found);
        path.truncate(len);
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // Some addresses carry a signature or a webhook's token.
        if e.is_timeout() { Self::Timeout } else { Self::Http(e.without_url()) }
    }
}

impl From<tokio_tungstenite::tungstenite::Error> for Error {
    fn from(e: tokio_tungstenite::tungstenite::Error) -> Self {
        Self::WebSocket(Box::new(e))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MfaMethod {
    /// A code from an authenticator application.
    Totp,
    /// A code received by text message, to ask for first.
    Sms,
    Backup,
    /// Only asked of accounts without any other method.
    Password,
}

impl MfaMethod {
    pub(crate) const fn wire(self) -> &'static str {
        match self {
            Self::Totp => "totp",
            Self::Sms => "sms",
            Self::Backup => "backup",
            Self::Password => "password",
        }
    }
}

/// Asked before a sensitive action, such as deleting a guild.
#[derive(Clone)]
pub struct MfaChallenge {
    pub(crate) ticket: String,
    /// Empty when only a security key is accepted, which this client cannot use.
    pub methods: Vec<MfaMethod>,
}

impl std::fmt::Debug for MfaChallenge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MfaChallenge").field("methods", &self.methods).finish_non_exhaustive()
    }
}

impl<'de> Deserialize<'de> for MfaChallenge {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Method {
            #[serde(rename = "type")]
            kind: String,
        }
        #[derive(Deserialize)]
        struct Raw {
            ticket: String,
            methods: Vec<Method>,
        }
        let raw = Raw::deserialize(d)?;
        let all = [MfaMethod::Totp, MfaMethod::Sms, MfaMethod::Backup, MfaMethod::Password];
        let methods = all.into_iter().filter(|m| raw.methods.iter().any(|r| r.kind == m.wire())).collect();
        Ok(Self { ticket: raw.ticket, methods })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(status: u16, body: &str, authenticated: bool) -> Error {
        Error::from_response(StatusCode::from_u16(status).unwrap(), body.as_bytes(), authenticated)
    }

    #[test]
    fn answers_become_the_right_error() {
        assert!(matches!(error(401, "{}", true), Error::Unauthorized));
        assert!(matches!(error(401, "{}", false), Error::Api { status: 401, .. }));
        assert!(matches!(error(400, r#"{"code":40001,"message":"x"}"#, true), Error::Unauthorized));
        assert!(matches!(error(400, r#"{"captcha_key":["captcha-required"]}"#, true), Error::Captcha));
        assert!(matches!(error(403, r#"{"suspended_user_token":"x"}"#, false), Error::Suspended));
        assert!(matches!(error(302, "", true), Error::Redirected));
        // A dead token and a missing second factor share the same status.
        let e = error(
            401,
            r#"{"code":60003,"mfa":{"ticket":"secret","methods":[{"type":"totp"},{"type":"webauthn"}]}}"#,
            true,
        );
        let Error::MfaRequired(challenge) = &e else { panic!("{e:?}") };
        assert_eq!(challenge.methods, [MfaMethod::Totp]);
        assert!(!format!("{e:?}").contains("secret"));
        assert_eq!(error(502, "<html>", true).to_string(), "the instance answered 502: Bad Gateway");
    }

    #[test]
    fn field_errors_are_flattened() {
        let e = error(
            400,
            r#"{"code":50035,"message":"Invalid Form Body","errors":{
                "username":{"_errors":[{"code":"TAKEN","message":"Taken"}]},
                "embeds":{"0":{"title":{"_errors":[{"code":"MAX","message":"Long"}]}}}}}"#,
            true,
        );
        let mut fields = e.field_errors();
        fields.sort_by(|a, b| a.field.cmp(&b.field));
        assert_eq!(
            fields[0],
            FieldError { field: "embeds.0.title".into(), code: "MAX".into(), message: "Long".into() }
        );
        assert_eq!(fields[1].field, "username");
        assert_eq!(e.api_code(), 50035);
    }
}
