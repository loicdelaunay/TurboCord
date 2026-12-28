//! REST errors in Discord's format.

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header::RETRY_AFTER},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::time::Duration;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug)]
pub enum Error {
    /// Status, Discord error code, message.
    Known(u16, u32, &'static str),
    /// One rejected field: its path, a stable code, an explanation.
    Field(String, &'static str, String),
    RateLimited(Limited),
    Internal(anyhow::Error),
}

#[derive(Debug, Clone, Copy)]
pub struct Limited {
    pub after: Duration,
    /// Concerns the account or the address as a whole, not one route.
    pub global: bool,
    pub limit: u32,
    /// 0, or 20016 for a channel in slow mode.
    pub code: u32,
}

macro_rules! known {
    ($($name:ident = $status:literal, $code:literal, $message:literal;)+) => {
        impl Error { $(pub const $name: Error = Error::Known($status, $code, $message);)+ }
    };
}

known! {
    NOT_FOUND = 404, 0, "404: Not Found";
    UNAUTHORIZED = 401, 0, "401: Unauthorized";
    UNKNOWN_CHANNEL = 404, 10003, "Unknown Channel";
    UNKNOWN_GUILD = 404, 10004, "Unknown Guild";
    UNKNOWN_INVITE = 404, 10006, "Unknown Invite";
    UNKNOWN_MEMBER = 404, 10007, "Unknown Member";
    UNKNOWN_MESSAGE = 404, 10008, "Unknown Message";
    UNKNOWN_OVERWRITE = 404, 10009, "Unknown Overwrite";
    UNKNOWN_ROLE = 404, 10011, "Unknown Role";
    UNKNOWN_USER = 404, 10013, "Unknown User";
    UNKNOWN_EMOJI = 404, 10014, "Unknown Emoji";
    UNKNOWN_BAN = 404, 10026, "Unknown Ban";
    UNKNOWN_UPLOAD = 404, 10015, "Unknown Upload";
    TOO_MANY_GUILDS = 400, 30001, "Maximum number of guilds reached";
    TOO_MANY_PINS = 400, 30003, "Maximum number of pins reached for the channel";
    TOO_MANY_RECIPIENTS = 400, 30004, "Maximum number of recipients reached";
    TOO_MANY_ROLES = 400, 30005, "Maximum number of guild roles reached";
    TOO_MANY_EMOJIS = 400, 30008, "Maximum number of emojis reached";
    TOO_MANY_REACTIONS = 400, 30010, "Maximum number of reactions reached";
    TOO_MANY_CHANNELS = 400, 30013, "Maximum number of guild channels reached";
    TOO_MANY_INVITES = 400, 30016, "Maximum number of invites reached";
    TOO_LARGE = 413, 40005, "Request entity too large";
    BANNED = 403, 40007, "The user is banned from this guild";
    CANNOT_RUN_ON_DM = 400, 50003, "Cannot execute action on a DM channel";
    CANNOT_EDIT_OTHERS = 403, 50005, "Cannot edit a message authored by another user";
    EMPTY_MESSAGE = 400, 50006, "Cannot send an empty message";
    CANNOT_MESSAGE_USER = 403, 50007, "Cannot send messages to this user";
    NOT_A_TEXT_CHANNEL = 400, 50008, "Cannot send messages in a non-text channel";
    MISSING_PERMISSIONS = 403, 50013, "Missing Permissions";
    SYSTEM_MESSAGE = 403, 50021, "Cannot execute action on a system message";
    INVALID_FORM = 400, 50035, "Invalid Form Body";
    INVALID_JSON = 400, 50109, "The request body contains invalid JSON.";
    FRIEND_REQUEST_BLOCKED = 400, 80000, "Incoming friend requests disabled.";
    FRIEND_SELF = 400, 80003, "Cannot send friend request to self";
    FRIEND_UNKNOWN = 400, 80004, "No users with that tag exist";
    ALREADY_FRIENDS = 400, 80007, "You are already friends with that user.";
    THREAD_ARCHIVED = 400, 50083, "Thread is archived";
    THREAD_LOCKED = 403, 160005, "Thread is locked";
    THREAD_EXISTS = 400, 160004, "A thread has already been created for this message";
    POLL_EXPIRED = 400, 520001, "Poll expired";
    STORAGE_FULL = 400, 30061, "Storage quota reached";
    CANNOT_LEAVE_OWNED = 400, 50055, "Invalid Guild";
}

impl Error {
    pub fn field(path: impl Into<String>, code: &'static str, message: impl Into<String>) -> Self {
        Self::Field(path.into(), code, message.into())
    }
}

impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(e: E) -> Self {
        Self::Internal(e.into())
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let reply = |status: u16, body: Value| {
            (StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(body)).into_response()
        };
        match self {
            Self::Known(status, code, message) => reply(status, json!({"code": code, "message": message})),
            Self::Field(path, code, message) => {
                let leaf = json!({"_errors": [{"code": code, "message": message}]});
                let errors = path.rsplit('.').fold(leaf, |inner, key| json!({ key: inner }));
                reply(400, json!({"code": 50035, "message": "Invalid Form Body", "errors": errors}))
            }
            Self::RateLimited(l) => {
                let secs = l.after.as_secs_f64();
                let mut r = reply(
                    429,
                    json!({"message": "You are being rate limited.", "retry_after": secs, "global": l.global, "code": l.code}),
                );
                let h = r.headers_mut();
                h.insert(RETRY_AFTER, HeaderValue::from(secs.ceil() as u64));
                h.insert("x-ratelimit-limit", HeaderValue::from(l.limit));
                h.insert("x-ratelimit-remaining", HeaderValue::from(0));
                if let Ok(v) = HeaderValue::from_str(&format!("{secs:.3}")) {
                    h.insert("x-ratelimit-reset-after", v);
                }
                h.insert("x-ratelimit-scope", HeaderValue::from_static("user"));
                if l.global {
                    h.insert("x-ratelimit-global", HeaderValue::from_static("true"));
                }
                r
            }
            Self::Internal(e) => {
                tracing::error!("request failed: {e:#}");
                reply(500, json!({"code": 0, "message": "500: Internal Server Error"}))
            }
        }
    }
}
