//! Rate limits: requests wait for their turn instead of failing.

use crate::{Error, Result};
use parking_lot::Mutex;
use reqwest::{Method, header::HeaderMap};
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::time::Instant;

/// Beyond this, the user is told instead of being kept waiting.
const MAX_WAIT: Duration = Duration::from_secs(30);
const MAX_BUCKETS: usize = 256;

#[derive(Default)]
pub(super) struct Limiter {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    global_until: Option<Instant>,
    /// By route, and by the name servers give to the limit several routes share.
    buckets: HashMap<String, Arc<Bucket>>,
    /// How many were still of use when the others were last forgotten.
    useful: usize,
}

impl State {
    /// Forgets the limits that no longer hold anyone back, once there are many.
    /// Not at each new route while all of them are of use.
    fn make_room(&mut self) {
        if self.buckets.len() < MAX_BUCKETS.max(2 * self.useful) {
            return;
        }
        // The same one is there under its routes and under its name.
        let mut entries: HashMap<*const Bucket, usize> = HashMap::new();
        for bucket in self.buckets.values() {
            *entries.entry(Arc::as_ptr(bucket)).or_default() += 1;
        }
        let now = Instant::now();
        self.buckets.retain(|_, b| {
            let held = Arc::strong_count(b) > entries.get(&Arc::as_ptr(b)).copied().unwrap_or_default();
            held || b.window.lock().reset.is_some_and(|r| r > now)
        });
        self.useful = self.buckets.len();
    }
}

#[derive(Default)]
pub(super) struct Bucket {
    /// Held by requests whose order matters, for as long as they last.
    pub turn: tokio::sync::Mutex<()>,
    window: Mutex<Window>,
}

#[derive(Default)]
struct Window {
    /// Unknown until a header tells: user accounts often receive none.
    limit: Option<u32>,
    remaining: Option<u32>,
    reset: Option<Instant>,
    /// The entry it has under the name the server gave last.
    shared: Option<String>,
}

/// What is left of a limit, for the developer mode.
#[derive(Clone, PartialEq, Debug)]
pub struct RateLimit {
    /// Method and path, or the name the server gives to a limit of several routes.
    pub route: String,
    pub limit: Option<u32>,
    pub remaining: u32,
    pub resets_in: Duration,
}

/// Requests sharing a key are assumed to share a limit: same method, same
/// path, whatever the identifiers except those Discord counts separately.
pub(super) fn route_key(method: &Method, path: &str) -> String {
    let mut key = method.as_str().to_owned();
    let mut previous = "";
    for (i, part) in path.split('/').skip(1).enumerate() {
        let major = i == 1 && matches!(previous, "channels" | "guilds" | "webhooks");
        let variable =
            matches!(previous, "reactions" | "invites" | "templates") || part.bytes().all(|b| b.is_ascii_digit());
        key.push('/');
        key.push_str(if variable && !major { ":" } else { part });
        previous = part;
    }
    key
}

/// The part of a route key Discord counts separately.
fn major(route: &str) -> &str {
    route.split('/').nth(2).filter(|p| p.bytes().all(|b| b.is_ascii_digit())).unwrap_or_default()
}

impl Limiter {
    /// The limits in force now, the closest to exhaustion first.
    pub fn current(&self) -> Vec<RateLimit> {
        let now = Instant::now();
        let mut found: Vec<_> = {
            let state = self.state.lock();
            let one = |(route, bucket): (&String, &Arc<Bucket>)| {
                let window = bucket.window.lock();
                Some(RateLimit {
                    route: route.clone(),
                    limit: window.limit,
                    remaining: window.remaining?,
                    resets_in: window.reset.filter(|r| *r > now)? - now,
                })
            };
            // Limits are also known by the name servers give them: the routes say more.
            let routes = state.buckets.iter().filter(|(route, _)| route.starts_with(|c: char| c.is_ascii_uppercase()));
            routes.filter_map(one).collect()
        };
        found.sort_by(|a, b| (a.remaining, &a.route).cmp(&(b.remaining, &b.route)));
        found
    }

    pub fn bucket(&self, route: &str) -> Arc<Bucket> {
        let mut state = self.state.lock();
        if let Some(bucket) = state.buckets.get(route) {
            return bucket.clone();
        }
        state.make_room();
        let bucket = Arc::<Bucket>::default();
        state.buckets.insert(route.to_owned(), bucket.clone());
        bucket
    }

    /// Waits until a request may leave, and counts it.
    pub async fn ready(&self, bucket: &Bucket) -> Result<()> {
        while let Some(wait) = self.reserve(bucket) {
            if wait > MAX_WAIT {
                return Err(Error::RateLimited { retry_after: Some(wait) });
            }
            tokio::time::sleep(wait).await;
        }
        Ok(())
    }

    fn reserve(&self, bucket: &Bucket) -> Option<Duration> {
        let now = Instant::now();
        let global = self.state.lock().global_until.filter(|until| *until > now);
        if let Some(until) = global {
            return Some(until - now);
        }
        let mut window = bucket.window.lock();
        if window.reset.is_some_and(|reset| reset <= now) {
            window.reset = None;
            window.remaining = window.limit;
        }
        match (window.remaining, window.reset) {
            (Some(0), Some(reset)) => return Some(reset - now),
            (Some(n), _) => window.remaining = Some(n.saturating_sub(1)),
            _ => {}
        }
        None
    }

    /// Learns from the headers of any answer.
    pub fn learn(&self, route: &str, bucket: &Arc<Bucket>, headers: &HeaderMap) {
        let number = |name| header(headers, name).and_then(|v| v.parse::<f64>().ok()).filter(|n| *n >= 0.0);
        if let (Some(remaining), Some(after)) = (number("x-ratelimit-remaining"), number("x-ratelimit-reset-after")) {
            let reset = Instant::now() + seconds(after);
            let mut window = bucket.window.lock();
            window.limit = number("x-ratelimit-limit").map(|n| n as u32);
            // Answers come back in any order: within one window the lowest count is right.
            let same = window.reset.is_some_and(|r| reset <= r + Duration::from_millis(500));
            let remaining = remaining as u32;
            window.remaining = Some(window.remaining.filter(|_| same).map_or(remaining, |n| n.min(remaining)));
            window.reset = Some(reset);
        }
        if let Some(name) = header(headers, "x-ratelimit-bucket") {
            let shared = format!("{name}/{}", major(route));
            let mut state = self.state.lock();
            state.make_room();
            let former = bucket.window.lock().shared.replace(shared.clone()).filter(|f| *f != shared);
            if let Some(former) = former
                && state.buckets.get(&former).is_some_and(|b| Arc::ptr_eq(b, bucket))
            {
                state.buckets.remove(&former);
            }
            let bucket = state.buckets.entry(shared).or_insert_with(|| bucket.clone()).clone();
            state.buckets.insert(route.to_owned(), bucket);
        }
    }

    /// Records a refusal. Returns how long to wait, if the server said it.
    pub fn refused(&self, bucket: &Bucket, headers: &HeaderMap, body: &[u8]) -> Option<Duration> {
        #[derive(Deserialize)]
        struct Answer {
            retry_after: f64,
            #[serde(default)]
            global: bool,
        }
        let answer = serde_json::from_slice::<Answer>(body).ok();
        let after = answer.as_ref().map(|a| a.retry_after);
        let after = after.or_else(|| header(headers, "retry-after")?.parse().ok()).filter(|s| *s >= 0.0)?;
        // Slightly more than asked: arriving early counts as another offence.
        let wait = seconds(after) + Duration::from_millis(50);
        let until = Instant::now() + wait;
        if answer.is_some_and(|a| a.global) || header(headers, "x-ratelimit-global") == Some("true") {
            self.state.lock().global_until = Some(until);
        } else {
            let mut window = bucket.window.lock();
            window.remaining = Some(0);
            window.reset = Some(until);
        }
        Some(wait)
    }
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

fn seconds(n: f64) -> Duration {
    Duration::try_from_secs_f64(n.min(1e6)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_is_left_can_be_seen() {
        let limiter = Limiter::default();
        let mut headers = HeaderMap::new();
        for (k, v) in [("limit", "5"), ("remaining", "3"), ("reset-after", "10"), ("bucket", "abc")] {
            headers
                .insert(format!("x-ratelimit-{k}").parse::<reqwest::header::HeaderName>().unwrap(), v.parse().unwrap());
        }
        let route = "GET/channels/1/messages";
        limiter.learn(route, &limiter.bucket(route), &headers);
        limiter.bucket("GET/users/@me");
        let current = limiter.current();
        assert_eq!(current.len(), 1, "{current:?}");
        assert_eq!((current[0].route.as_str(), current[0].limit, current[0].remaining), (route, Some(5), 3));
        assert!(current[0].resets_in > Duration::from_secs(8));
    }

    #[test]
    fn routes_group_what_shares_a_limit() {
        let key = |path| route_key(&Method::GET, path);
        assert_eq!(key("/channels/1/messages/2"), "GET/channels/1/messages/:");
        assert_eq!(key("/channels/1/messages/2/reactions/%F0%9F/@me"), "GET/channels/1/messages/:/reactions/:/@me");
        assert_eq!(key("/users/1/profile"), "GET/users/:/profile");
        assert_eq!(key("/invites/abc"), "GET/invites/:");
        assert_eq!(key("/guilds/1/members/2/roles/3"), "GET/guilds/1/members/:/roles/:");
        assert_eq!((major(&key("/channels/12/pins")), major(&key("/users/@me"))), ("12", ""));
    }

    #[tokio::test]
    async fn exhausted_buckets_wait_and_share_by_name() {
        let limiter = Limiter::default();
        let mut headers = HeaderMap::new();
        for (k, v) in [("limit", "2"), ("remaining", "0"), ("reset-after", "0.15"), ("bucket", "abc")] {
            headers
                .insert(reqwest::header::HeaderName::try_from(format!("x-ratelimit-{k}")).unwrap(), v.parse().unwrap());
        }
        let start = Instant::now();
        let first = limiter.bucket("GET/channels/1/a");
        limiter.learn("GET/channels/1/a", &first, &headers);
        let second = limiter.bucket("GET/channels/1/b");
        limiter.learn("GET/channels/1/b", &second, &headers);
        assert!(Arc::ptr_eq(&first, &limiter.bucket("GET/channels/1/b")));
        limiter.ready(&first).await.unwrap();
        assert!(start.elapsed() >= Duration::from_millis(140));
        // The new window starts with the known limit.
        assert_eq!(first.window.lock().remaining, Some(1));
        // Another channel is counted separately.
        let other = limiter.bucket("GET/channels/2/a");
        assert!(limiter.reserve(&other).is_none());
    }

    #[tokio::test]
    async fn long_waits_are_reported() {
        let limiter = Limiter::default();
        let bucket = limiter.bucket("r");
        limiter.refused(&bucket, &HeaderMap::new(), br#"{"retry_after":600,"global":true}"#).unwrap();
        let other = limiter.bucket("other");
        assert!(matches!(limiter.ready(&other).await, Err(Error::RateLimited { retry_after: Some(_) })));
        assert!(limiter.refused(&bucket, &HeaderMap::new(), b"<html>banned</html>").is_none());
    }

    #[test]
    fn the_number_of_buckets_is_bounded() {
        let limiter = Limiter::default();
        for i in 0..10 * MAX_BUCKETS {
            limiter.bucket(&i.to_string());
        }
        assert!(limiter.state.lock().buckets.len() <= MAX_BUCKETS);
    }

    /// The four headers of a server that names its limits.
    fn named(name: &str, reset: &str) -> HeaderMap {
        let headers = [("limit", "5"), ("remaining", "4"), ("reset-after", reset), ("bucket", name)];
        let name = |k: &str| reqwest::header::HeaderName::try_from(format!("x-ratelimit-{k}")).unwrap();
        headers.into_iter().map(|(k, v)| (name(k), v.parse().unwrap())).collect()
    }

    #[test]
    fn named_limits_are_forgotten_too() {
        let limiter = Limiter::default();
        for i in 0..10 * MAX_BUCKETS {
            let route = format!("GET/channels/{i}/messages");
            limiter.learn(&route, &limiter.bucket(&route), &named("abc", "0"));
        }
        let held = limiter.state.lock().buckets.len();
        assert!(held <= MAX_BUCKETS + 2, "{held} entries");
        // A server that changes the name at each answer, always for the same route.
        for i in 0..10 * MAX_BUCKETS {
            limiter.learn("GET/users/@me", &limiter.bucket("GET/users/@me"), &named(&i.to_string(), "0"));
        }
        let held = limiter.state.lock().buckets.len();
        assert!(held <= MAX_BUCKETS + 2, "{held} entries");
    }

    #[test]
    fn limits_in_force_stay() {
        let limiter = Limiter::default();
        for i in 0..MAX_BUCKETS {
            let route = format!("GET/channels/{i}/messages");
            limiter.learn(&route, &limiter.bucket(&route), &named("abc", "60"));
        }
        assert_eq!(limiter.current().len(), MAX_BUCKETS);
    }
}
