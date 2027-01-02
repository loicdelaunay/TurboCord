//! The REST API of one instance.

mod admin;
mod channels;
mod guilds;
mod instance;
mod interactions;
mod limits;
mod live;
mod members;
mod messages;
mod misc;
mod security;
mod upload;
mod users;

pub use admin::{AutoModRuleEdit, GuildFigures, OnboardingAnswers, OnboardingEdit, TemplateEdit, VerificationEdit};
pub use channels::{ArchivedThreads, ChannelEdit, ChannelPosition, ForumPost, NewThread, ThreadList, ThreadQuery};
pub use guilds::{
    AuditQuery, Directory, EmojiEdit, GuildEdit, ListedGuild, NewInvite, RoleEdit, ScheduledEventEdit, StickerEdit,
    WebhookEdit,
};
pub use instance::{InstanceInfo, InstanceInvite, NewInstanceInvite, Registration};
pub use interactions::{AppCommand, AppCommandIndex, Application, CommandOption, InteractionContext, OptionValue};
pub use live::{SoundData, SoundEdit};
pub use members::{MemberEdit, MemberOrder, MemberPage, MemberQuery, OwnMemberEdit};
pub use messages::{
    AllowedMentions, KeptAttachment, MessageEdit, NewMessage, NewPoll, Page, SearchQuery, SearchResults,
};
pub use misc::{DetectableGame, Executable, Gif, GifCategory, GifTrends, ImageData};
pub use security::{AccountSession, BackupCode, SessionClient};
pub use turbocord_model::{
    AuditEntry, AuditLog, CustomStatus, GuildFolder, ScheduledEvent, UserSettings, Webhook, gateway::Choice,
};
pub use upload::{Progress, Upload, UploadSource, VoiceInfo};
pub use users::{
    AccountEdit, ChannelNotificationEdit, ConnectedAccount, MuteConfig, MutualGuild, NotificationEdit, Profile,
    ProfileBadge, ProfileEdit, ProfileMetadata, SettingsEdit,
};

use crate::{
    Endpoints, Error, Inspector, MfaChallenge, MfaMethod, Record, Result, Token,
    inspect::{is_secret_path, redact, watching},
    tls,
};
pub use limits::RateLimit;
use limits::{Limiter, route_key};
use parking_lot::{Mutex, RwLock};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::{
    Client, Method, RequestBuilder, Response, StatusCode,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue},
    redirect::Policy,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    borrow::Cow,
    fmt,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant, SystemTime},
};
use turbocord_model::id::DISCORD_EPOCH_MS;
use upload::Form;

const MAX_ATTEMPTS: u32 = 5;
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BODY: usize = 32 * 1024 * 1024;

/// A connection to the REST API of one instance. Cheap to clone.
///
/// Requests wait for rate limits in a queue. Only what is certainly safe to
/// repeat is retried after a network failure.
#[derive(Clone)]
pub struct Rest {
    inner: Arc<Inner>,
    reason: Option<Arc<str>>,
}

struct Inner {
    http: Client,
    endpoints: Endpoints,
    token: RwLock<Option<Token>>,
    limits: Limiter,
    locale: Option<HeaderValue>,
    inspector: Option<Arc<dyn Inspector>>,
    /// Proof of a recent second factor, only accepted for a few minutes.
    mfa: Mutex<Option<(Instant, Token)>>,
    /// Cleared once the server turned out not to have upload addresses.
    cloud_uploads: AtomicBool,
}

#[derive(Clone, Default)]
pub struct RestOptions {
    /// Language of the messages written by the server, such as `fr` or `en-US`.
    pub locale: Option<String>,
    pub inspector: Option<Arc<dyn Inspector>>,
}

impl fmt::Debug for Rest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rest").field("api", &self.inner.endpoints.api.as_str()).finish_non_exhaustive()
    }
}

pub(crate) enum Body<'a> {
    Empty,
    Json(Vec<u8>),
    Form(Form<'a>),
}

/// One request being prepared.
pub(crate) struct Call<'a> {
    rest: &'a Rest,
    method: Method,
    path: Cow<'a, str>,
    query: Vec<(&'static str, String)>,
    body: Result<Body<'a>>,
    anonymous: bool,
    ordered: bool,
}

impl Rest {
    /// Without a token, only [`crate::auth`] and public resources are usable.
    pub fn new(endpoints: Endpoints, token: Option<Token>, options: RestOptions) -> Result<Self> {
        let http = tls::http(&endpoints.api, tls::HTTP2)?
            // The API never redirects. Whoever would do it is after the token.
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(60))
            .pool_max_idle_per_host(2);
        Ok(Self {
            inner: Arc::new(Inner {
                http: http.build()?,
                endpoints,
                token: RwLock::new(token),
                limits: Limiter::default(),
                locale: options.locale.and_then(|l| HeaderValue::from_str(&l).ok()),
                inspector: options.inspector,
                mfa: Mutex::new(None),
                cloud_uploads: AtomicBool::new(true),
            }),
            reason: None,
        })
    }

    /// What servers told about their limits, for the developer mode.
    pub fn rate_limits(&self) -> Vec<RateLimit> {
        self.inner.limits.current()
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.inner.endpoints
    }

    /// Takes effect for every clone. The gateway can hand out a replacement, see
    /// [`crate::GatewayEvent::TokenRotated`].
    pub fn set_token(&self, token: Option<Token>) {
        *self.inner.token.write() = token;
    }

    /// The same connection, writing `reason` in the audit log of what it does.
    pub fn because(&self, reason: &str) -> Self {
        Self { reason: Some(reason.into()).filter(|r: &Arc<str>| !r.is_empty()), ..self.clone() }
    }

    /// Answers [`Error::MfaRequired`]; the action can then be tried again.
    pub async fn verify_mfa(&self, challenge: &MfaChallenge, method: MfaMethod, code: &str) -> Result<()> {
        #[derive(Deserialize)]
        struct Proof {
            token: Token,
        }
        let body = serde_json::json!({ "ticket": challenge.ticket, "mfa_type": method.wire(), "data": code });
        let proof: Proof = self.post("/mfa/finish").json(&body).receive("mfa").await?;
        *self.inner.mfa.lock() = Some((Instant::now(), proof.token));
        Ok(())
    }

    pub(crate) fn call<'a>(&'a self, method: Method, path: impl Into<Cow<'a, str>>) -> Call<'a> {
        Call {
            rest: self,
            method,
            path: path.into(),
            query: Vec::new(),
            body: Ok(Body::Empty),
            anonymous: false,
            ordered: false,
        }
    }

    fn get<'a>(&'a self, path: impl Into<Cow<'a, str>>) -> Call<'a> {
        self.call(Method::GET, path)
    }
    pub(crate) fn post<'a>(&'a self, path: impl Into<Cow<'a, str>>) -> Call<'a> {
        self.call(Method::POST, path)
    }
    fn put<'a>(&'a self, path: impl Into<Cow<'a, str>>) -> Call<'a> {
        self.call(Method::PUT, path)
    }
    fn patch<'a>(&'a self, path: impl Into<Cow<'a, str>>) -> Call<'a> {
        self.call(Method::PATCH, path)
    }
    fn delete<'a>(&'a self, path: impl Into<Cow<'a, str>>) -> Call<'a> {
        self.call(Method::DELETE, path)
    }
}

impl<'a> Call<'a> {
    pub fn query(mut self, name: &'static str, value: impl ToString) -> Self {
        self.query.push((name, value.to_string()));
        self
    }

    pub fn query_some(self, name: &'static str, value: Option<impl ToString>) -> Self {
        match value {
            Some(value) => self.query(name, value),
            None => self,
        }
    }

    pub fn json(mut self, value: &impl Serialize) -> Self {
        self.body = serde_json::to_vec(value).map(Body::Json).map_err(|e| Error::decode("request", &e));
        self
    }

    fn form(mut self, form: Form<'a>) -> Self {
        self.body = Ok(Body::Form(form));
        self
    }

    /// Sent without the token even when there is one.
    pub fn anonymous(mut self) -> Self {
        self.anonymous = true;
        self
    }

    /// Requests of this kind arrive in the order they were made.
    fn ordered(mut self) -> Self {
        self.ordered = true;
        self
    }

    /// `what` names the expected answer in errors.
    pub async fn receive<T: DeserializeOwned>(self, what: &'static str) -> Result<T> {
        let (_, body) = self.send().await?;
        serde_json::from_slice(&body).map_err(|e| Error::decode(what, &e))
    }

    /// For requests whose answer does not matter.
    pub async fn done(self) -> Result<()> {
        self.send().await.map(drop)
    }

    async fn send(self) -> Result<(StatusCode, Vec<u8>)> {
        let inner = &*self.rest.inner;
        let url = inner.endpoints.url(&self.path, &self.query)?;
        let body = self.body.as_ref().map_err(|_| Error::Protocol("could not write the request"))?;
        let token = if self.anonymous { None } else { inner.token.read().clone() };
        let route = route_key(&self.method, &self.path);
        let bucket = inner.limits.bucket(&route);
        let _turn = if self.ordered { Some(bucket.turn.lock().await) } else { None };

        let mut attempt = 1;
        loop {
            inner.limits.ready(&bucket).await?;
            let mut request = inner.http.request(self.method.clone(), url.clone());
            if let Some(token) = &token {
                request = request.header(AUTHORIZATION, token.header()?);
            }
            request = self.rest.decorate(request);
            request = match body {
                Body::Empty => request.timeout(TIMEOUT),
                Body::Json(json) => {
                    request.timeout(TIMEOUT).header(CONTENT_TYPE, "application/json").body(json.clone())
                }
                Body::Form(form) => form.attach(request).await?,
            };
            let started = Instant::now();
            let outcome = perform(request).await;
            self.inspect(body, &outcome, started, attempt);
            if let Ok((_, headers, _)) = &outcome {
                inner.limits.learn(&route, &bucket, headers);
            }
            let last = attempt == MAX_ATTEMPTS;
            let pause = match outcome {
                Ok((status, _, body)) if status.is_success() => return Ok((status, body)),
                Ok((status, headers, body)) => {
                    match status {
                        StatusCode::TOO_MANY_REQUESTS => {
                            let retry_after = inner.limits.refused(&bucket, &headers, &body);
                            if last || retry_after.is_none() {
                                return Err(Error::RateLimited { retry_after });
                            }
                            // The limiter does the waiting.
                            Duration::ZERO
                        }
                        StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
                            if self.method == Method::GET && attempt < 3 =>
                        {
                            backoff(attempt)
                        }
                        _ => return Err(Error::from_response(status, &body, token.is_some())),
                    }
                }
                // Without a connection nothing was sent. Otherwise only reading is safe to repeat.
                Err(Error::Http(e)) if attempt < 3 && (e.is_connect() || self.method == Method::GET) => {
                    backoff(attempt)
                }
                Err(e) => return Err(e),
            };
            tokio::time::sleep(pause).await;
            attempt += 1;
        }
    }

    fn inspect(&self, body: &Body, outcome: &Result<(StatusCode, HeaderMap, Vec<u8>)>, started: Instant, attempt: u32) {
        let Some(inspector) = watching(&self.rest.inner.inspector) else { return };
        let mut path = self.path.clone().into_owned();
        for (i, (name, value)) in self.query.iter().enumerate() {
            path.push(if i == 0 { '?' } else { '&' });
            path.push_str(&format!("{name}={}", encode(value)));
        }
        let visible = !is_secret_path(&self.path);
        let request = match body {
            Body::Json(json) if visible => redact(json),
            Body::Form(form) => Some(form.describe()),
            _ => None,
        };
        let answered = outcome.as_ref().ok();
        inspector.record(Record::Rest {
            at: SystemTime::now(),
            method: self.method.to_string(),
            path,
            status: answered.map(|(status, ..)| status.as_u16()),
            duration: started.elapsed(),
            attempt,
            sent: match body {
                Body::Empty => 0,
                Body::Json(json) => json.len(),
                Body::Form(form) => form.size() as usize,
            },
            received: answered.map_or(0, |(.., body)| body.len()),
            request,
            response: answered.filter(|_| visible).and_then(|(.., body)| redact(body)),
        });
    }
}

impl Rest {
    fn decorate(&self, mut request: RequestBuilder) -> RequestBuilder {
        if let Some(locale) = &self.inner.locale {
            request = request.header("X-Discord-Locale", locale).header("Accept-Language", locale);
        }
        if let Some(reason) = &self.reason {
            request = request.header("X-Audit-Log-Reason", encode(reason));
        }
        let mut mfa = self.inner.mfa.lock();
        if mfa.as_ref().is_some_and(|(since, _)| since.elapsed() > Duration::from_secs(290)) {
            *mfa = None;
        }
        if let Some((_, proof)) = &*mfa
            && let Ok(value) = proof.header()
        {
            request = request.header("X-Discord-MFA-Authorization", value);
        }
        request
    }
}

async fn perform(request: RequestBuilder) -> Result<(StatusCode, HeaderMap, Vec<u8>)> {
    let response = request.send().await?;
    let (status, headers) = (response.status(), response.headers().clone());
    Ok((status, headers, read_body(response, MAX_BODY).await?))
}

pub(crate) async fn read_body(mut response: Response, max: usize) -> Result<Vec<u8>> {
    let mut body = Vec::with_capacity(response.content_length().unwrap_or(0).min(64 * 1024) as usize);
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > max {
            return Err(Error::Protocol("the answer is too large"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_secs_f64(f64::from(attempt) * (0.5 + 0.5 * crate::jitter()))
}

/// Encodes one path segment or query value.
pub(crate) fn encode(text: &str) -> String {
    const SAFE: AsciiSet = NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
    utf8_percent_encode(text, &SAFE).to_string()
}

/// A unique identifier for a message about to be sent. The server repeats it in
/// the matching event, and drops accidental duplicates where it enforces it.
pub fn nonce() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    let count = COUNTER.fetch_add(1, Ordering::Relaxed) & 0x3f_ffff;
    (now.saturating_sub(DISCORD_EPOCH_MS) << 22 | count).to_string()
}

/// Partial updates: a field left to `None` is not sent, `Some(None)` clears it.
macro_rules! edit {
    ($($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident: $t:ty),* $(,)? })+) => { $(
        $(#[$m])*
        #[derive(Clone, Debug, Default, serde::Serialize)]
        pub struct $name { $(
            $(#[$fm])*
            #[serde(skip_serializing_if = "Option::is_none")]
            pub $f: Option<$t>,
        )* }
    )+ };
}

/// Answers the shared model does not cover, as lenient as it is.
macro_rules! answer {
    ($($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident: $t:ty),* $(,)? })+) => { $(
        $(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
        #[serde(default)]
        pub struct $name { $(
            $(#[$fm])*
            #[serde(deserialize_with = "crate::rest::nullable")]
            pub $f: $t,
        )* }
    )+ };
}
use {answer, edit};

/// Servers disagree on whether an empty field is absent, empty or `null`.
fn nullable<'de, D: serde::Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}
