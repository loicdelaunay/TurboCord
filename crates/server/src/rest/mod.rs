//! The HTTP API, under `/api`, `/api/v9` and `/api/v10` alike.

mod account;
mod audit;
mod calls;
mod channels;
mod dms;
mod events;
mod guilds;
mod instance;
mod invites;
mod members;
mod messages;
mod misc;
mod reactions;
mod relationships;
mod roles;
mod search;
mod security;
mod settings;
mod stickers;
mod threads;
mod voice_messages;
mod webhooks;

pub use events::current as current_events;
pub use guilds::create_guild;
pub use instance::{NewInvite, insert_invite};
pub use security::forget as forget_second_factor;
pub use settings::{notifications, preferences, proto};

use crate::{
    app::App,
    error::{Error, Result},
    gateway, limit, media,
    net::ClientIp,
    voice,
};
use axum::{
    Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, FromRequest, FromRequestParts, Path, Query, Request, State, WebSocketUpgrade,
        ws::rejection::WebSocketUpgradeRejection,
    },
    http::{Uri, request::Parts, uri::PathAndQuery},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::de::DeserializeOwned;
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;
use tower::ServiceExt;

/// Enough for the longest message; pictures and files have their own limits.
const MAX_BODY: usize = 256 << 10;
/// Pictures travel as base64 inside JSON.
const MAX_PICTURE_BODY: usize = 11 << 20;
const BODY_WITHIN: Duration = Duration::from_secs(60);

pub fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .merge(account::router())
        .merge(audit::router())
        .merge(calls::router())
        .merge(channels::router())
        .merge(dms::router())
        .merge(events::router())
        .merge(guilds::router())
        .merge(instance::router())
        .merge(invites::router())
        .merge(members::router())
        .merge(messages::router())
        .merge(misc::router())
        .merge(reactions::router())
        .merge(relationships::router())
        .merge(roles::router())
        .merge(search::router())
        .merge(security::router())
        .merge(settings::router())
        .merge(stickers::router())
        .merge(threads::router())
        .merge(webhooks::router())
        .merge(voice::status::router())
        .fallback(async || Error::NOT_FOUND)
        .method_not_allowed_fallback(async || Error::Known(405, 0, "405: Method Not Allowed"))
        .layer(middleware::from_fn_with_state(app.clone(), limit_address));
    let all = Router::new()
        .route("/", get(root))
        .route("/gateway", get(gateway::connect))
        .route("/gateway/", get(gateway::connect))
        .route("/voice", get(voice::socket::connect))
        .route("/voice/", get(voice::socket::connect))
        .route("/voice/tunnel", get(voice::tunnel::connect))
        .merge(instance::discovery())
        .merge(media::router().layer(middleware::from_fn_with_state(app.clone(), limit_media)))
        .nest("/api", api)
        .fallback(async || Error::NOT_FOUND)
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(app);
    // Outside of the router, for the path to be rewritten before it is matched.
    Router::new().fallback_service(all.map_request(drop_version))
}

async fn limit_address(
    State(app): State<Arc<App>>,
    ClientIp(ip): ClientIp,
    request: Request,
    next: Next,
) -> Result<Response> {
    app.limits.check(limit::ADDRESS, ip)?;
    Ok(next.run(request).await)
}

async fn limit_media(
    State(app): State<Arc<App>>,
    ClientIp(ip): ClientIp,
    request: Request,
    next: Next,
) -> Result<Response> {
    app.limits.check(limit::MEDIA, ip)?;
    Ok(next.run(request).await)
}

/// The gateway, or a page for a person who typed the address in a browser.
async fn root(
    app: State<Arc<App>>,
    ip: ClientIp,
    params: Query<gateway::Params>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    match upgrade {
        Ok(upgrade) => gateway::connect(app, ip, params, upgrade).await.into_response(),
        Err(_) => instance::welcome(&app).into_response(),
    }
}

/// Every version is served by the same routes: `/api/v9/x` becomes `/api/x`.
fn drop_version(mut request: Request) -> Request {
    let rest = |path: &str| {
        let (version, rest) = path.strip_prefix("/api/v")?.split_once('/')?;
        version.bytes().all(|b| b.is_ascii_digit()).then(|| format!("/api/{rest}"))
    };
    if let Some(path) = request.uri().path_and_query().and_then(|p| rest(p.as_str()))
        && let Ok(path) = path.parse::<PathAndQuery>()
    {
        let mut parts = request.uri().clone().into_parts();
        parts.path_and_query = Some(path);
        if let Ok(uri) = Uri::from_parts(parts) {
            *request.uri_mut() = uri;
        }
    }
    request
}

/// Path parameters. A malformed identifier designates nothing.
pub struct P<T>(pub T);

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for P<T> {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        Path::from_request_parts(parts, state).await.map(|Path(v)| Self(v)).map_err(|_| Error::NOT_FOUND)
    }
}

/// Query parameters.
pub struct Q<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Q<T> {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        Query::from_request_parts(parts, state).await.map(|Query(v)| Self(v)).map_err(|_| Error::INVALID_FORM)
    }
}

/// A JSON body, whatever its declared type. None at all counts as `{}`.
pub struct In<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for In<T> {
    type Rejection = Error;
    async fn from_request(request: Request, state: &S) -> Result<Self> {
        read_json(&in_time(Bytes::from_request(request, state)).await?).map(Self)
    }
}

/// Does not wait forever for a client that stopped sending.
async fn in_time<E>(body: impl Future<Output = Result<Bytes, E>>) -> Result<Bytes> {
    let body = timeout(BODY_WITHIN, body).await.map_err(|_| Error::Known(408, 0, "408: Request Timeout"))?;
    body.map_err(|_| Error::TOO_LARGE)
}

fn read_json<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    let body = if body.is_empty() { b"{}" } else { body };
    serde_json::from_slice(body).map_err(|e| {
        if e.is_data() { Error::field("_", "BASE_TYPE_INVALID", e.to_string()) } else { Error::INVALID_JSON }
    })
}

pub fn percent_decode(text: &str) -> String {
    let (mut out, mut rest) = (Vec::with_capacity(text.len()), text.as_bytes());
    while let [b, tail @ ..] = rest {
        let hex = tail.get(..2).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        let (byte, next) = match (b, hex) {
            (b'%', Some(h)) => (h, &tail[2..]),
            _ => (*b, tail),
        };
        out.push(byte);
        rest = next;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The pairs of a query string where keys may be repeated.
fn query_pairs(raw: &str) -> impl Iterator<Item = (String, String)> + '_ {
    let decode = |s: &str| percent_decode(&s.replace('+', " "));
    raw.split('&').filter_map(|p| p.split_once('=')).take(100).map(move |(k, v)| (decode(k), decode(v)))
}

/// Trims a name and checks its length.
fn name(field: &str, value: &str, max: usize) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > max {
        let message = format!("Must be between 1 and {max} in length.");
        return Err(Error::field(field, "BASE_TYPE_BAD_LENGTH", message));
    }
    Ok(value.to_owned())
}

/// Same for a text that may be absent; an empty one becomes `None`.
fn text(field: &str, value: Option<String>, max: usize) -> Result<Option<String>> {
    match value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) {
        Some(v) if v.chars().count() > max => {
            Err(Error::field(field, "BASE_TYPE_MAX_LENGTH", format!("Must be {max} or fewer in length.")))
        }
        v => Ok(v),
    }
}
