//! Servers running inside the tests, on this computer only.
#![allow(dead_code, reason = "each test file uses a part of it")]

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderMap, Response},
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::net::TcpListener;
use turbocord_client::{Endpoints, Inspector, Quirks, Record, Rest, RestOptions, Token};

pub const TOKEN: &str = "secret-token";

#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    /// With its query string.
    pub path: String,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|v| v.to_str().unwrap())
    }
    pub fn line(&self) -> String {
        format!("{} {}", self.method, self.path)
    }
}

pub type Answer = Response<Body>;

pub fn answer(status: u16, body: impl ToString) -> Answer {
    Response::builder().status(status).body(Body::from(body.to_string())).unwrap()
}

pub fn answer_with(status: u16, headers: &[(&str, &str)], body: impl ToString) -> Answer {
    let builder = headers.iter().fold(Response::builder().status(status), |b, (k, v)| b.header(*k, *v));
    builder.body(Body::from(body.to_string())).unwrap()
}

/// An HTTP server remembering what it received.
pub struct Mock {
    pub origin: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

impl Mock {
    /// `reply` is given the request and how many came before it.
    pub async fn new(reply: impl Fn(&Seen, usize) -> Answer + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::<Mutex<Vec<Seen>>>::default();
        let (log, reply) = (seen.clone(), Arc::new(reply));
        let app = Router::new().fallback(move |request: Request| {
            let (log, reply) = (log.clone(), reply.clone());
            async move {
                let (parts, body) = request.into_parts();
                let seen = Seen {
                    method: parts.method.to_string(),
                    path: parts.uri.to_string(),
                    headers: parts.headers,
                    body: to_bytes(body, usize::MAX).await.unwrap_or_default().to_vec(),
                };
                let before = {
                    let mut log = log.lock();
                    log.push(seen.clone());
                    log.len() - 1
                };
                reply(&seen, before)
            }
        });
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { origin, seen }
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().clone()
    }

    pub fn endpoints(&self) -> Endpoints {
        endpoints(&self.origin, "ws://127.0.0.1:9/")
    }

    pub fn rest(&self) -> Rest {
        Rest::new(self.endpoints(), Some(Token::new(TOKEN).unwrap()), RestOptions::default()).unwrap()
    }
}

pub fn endpoints(origin: &str, gateway: &str) -> Endpoints {
    Endpoints {
        name: "test".into(),
        api: format!("{origin}/api/v9").parse().unwrap(),
        gateway: gateway.parse().unwrap(),
        cdn: origin.parse().unwrap(),
        quirks: Quirks { bulk_subscriptions: true, ..Default::default() },
        remote_auth: None,
    }
}

pub fn message(id: u64, content: &str) -> Value {
    json!({ "id": id.to_string(), "channel_id": "1", "content": content, "author": { "id": "5", "username": "loic" } })
}

#[derive(Default)]
pub struct Records(pub Mutex<Vec<Record>>);

impl Inspector for Records {
    fn record(&self, entry: Record) {
        self.0.lock().push(entry);
    }
}
