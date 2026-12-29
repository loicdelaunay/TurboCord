use futures::{SinkExt, StreamExt};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    time::Duration,
};
use tokio::{net::TcpStream, sync::oneshot, task::JoinHandle, time::timeout};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};
use turbocord_model::{Event, gateway::RawFrame};
use turbocord_server::{Server, admin::Admin, config::Config};

pub const PASSWORD: &str = "correct horse battery";

pub struct TestServer {
    pub url: String,
    pub admin: Admin,
    pub dir: tempfile::TempDir,
    http: reqwest::Client,
    stop: oneshot::Sender<()>,
    running: JoinHandle<anyhow::Result<()>>,
}

impl TestServer {
    pub fn start() -> Self {
        Self::with(|_| {})
    }

    pub fn with(change: impl FnOnce(&mut Config)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            data_dir: dir.path().join("data"),
            bind: Some("127.0.0.1:0".parse().unwrap()),
            ..Default::default()
        };
        change(&mut config);
        let server = Server::bind(config).unwrap();
        let (stop, stopped) = oneshot::channel();
        let (url, admin) = (server.urls().http.clone(), server.admin());
        let running = tokio::spawn(server.run(async { drop(stopped.await) }));
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        Self { url, admin, dir, http, stop, running }
    }

    /// Asks the server to stop and waits until it has.
    pub async fn stop(self) {
        self.stop.send(()).unwrap();
        timeout(Duration::from_secs(8), self.running).await.expect("still running").unwrap().unwrap();
    }

    pub fn anonymous(&self) -> Client {
        Client { url: self.url.clone(), http: self.http.clone(), token: None, id: String::new() }
    }

    /// Creates an account directly, then logs in as a client would.
    pub async fn user(&self, name: &str) -> Client {
        self.admin.add_user(name, PASSWORD, false).unwrap();
        self.login(name).await
    }

    pub async fn login(&self, name: &str) -> Client {
        self.login_from(name, "").await
    }

    /// From an address that a trusted proxy would tell.
    pub async fn login_from(&self, name: &str, address: &str) -> Client {
        let mut client = self.anonymous();
        let request = client.http.post(format!("{}/api/v9/auth/login", self.url)).header("x-forwarded-for", address);
        let request = request.json(&json!({"login": name, "password": PASSWORD}));
        let body = client.reply(request).await.ok();
        client.token = Some(body["token"].as_str().unwrap().to_owned());
        client.id = body["user_id"].as_str().unwrap().to_owned();
        client
    }
}

#[derive(Clone)]
pub struct Client {
    pub url: String,
    http: reqwest::Client,
    pub token: Option<String>,
    pub id: String,
}

#[derive(Debug)]
pub struct Reply {
    pub status: StatusCode,
    pub headers: reqwest::header::HeaderMap,
    pub body: Value,
}

impl Reply {
    #[track_caller]
    pub fn ok(self) -> Value {
        assert!(self.status.is_success(), "{} {}", self.status, self.body);
        self.body
    }

    #[track_caller]
    pub fn denied(self, status: u16, code: u64) {
        assert_eq!((self.status.as_u16(), self.body["code"].as_u64()), (status, Some(code)), "{}", self.body);
    }
}

impl Client {
    pub async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Reply {
        let mut request = self.http.request(method, format!("{}/api/v9{path}", self.url));
        if let Some(token) = &self.token {
            request = request.header("authorization", token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        self.reply(request).await
    }

    pub async fn reply(&self, request: reqwest::RequestBuilder) -> Reply {
        let response = request.send().await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let bytes = response.bytes().await.unwrap();
        Reply { status, headers, body: serde_json::from_slice(&bytes).unwrap_or(Value::Null) }
    }

    pub fn with_token(&self, token: &Value) -> Self {
        Self { token: token.as_str().map(str::to_owned), ..self.clone() }
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.call(Method::GET, path, None).await
    }
    pub async fn post(&self, path: &str, body: Value) -> Reply {
        self.call(Method::POST, path, Some(body)).await
    }
    pub async fn put(&self, path: &str, body: Value) -> Reply {
        self.call(Method::PUT, path, Some(body)).await
    }
    pub async fn patch(&self, path: &str, body: Value) -> Reply {
        self.call(Method::PATCH, path, Some(body)).await
    }
    pub async fn delete(&self, path: &str) -> Reply {
        self.call(Method::DELETE, path, None).await
    }

    pub async fn say(&self, channel: &str, content: &str) -> Value {
        self.post(&format!("/channels/{channel}/messages"), json!({"content": content})).await.ok()
    }

    /// Creates a guild; returns its identifier and that of its text channel.
    pub async fn guild(&self, name: &str) -> (String, String) {
        let guild = self.post("/guilds", json!({"name": name})).await.ok();
        let id = guild["id"].as_str().unwrap().to_owned();
        (id, guild["system_channel_id"].as_str().unwrap().to_owned())
    }

    pub async fn invite(&self, channel: &str, guest: &Client) {
        let invite = self.post(&format!("/channels/{channel}/invites"), json!({})).await.ok();
        guest.post(&format!("/invites/{}", invite["code"].as_str().unwrap()), json!({})).await.ok();
    }

    pub async fn connect(&self) -> Gateway {
        self.connect_with("").await
    }

    pub async fn connect_with(&self, compress: &str) -> Gateway {
        let mut gateway = Gateway::open(&self.url, compress).await;
        gateway.send(2, json!({"token": self.token, "properties": {}, "capabilities": 0})).await;
        gateway.ready = gateway.expect("READY").await;
        gateway.expect("READY_SUPPLEMENTAL").await;
        gateway
    }

    /// Like the application, which wants to know of the calls going on. Returns what came with them.
    pub async fn connect_with_calls(&self) -> (Gateway, Vec<Value>) {
        let mut gateway = Gateway::open(&self.url, "").await;
        gateway.send(2, json!({"token": self.token, "properties": {}, "capabilities": 1 << 12})).await;
        gateway.ready = gateway.expect("READY").await;
        let events = gateway.drain().await;
        (gateway, events)
    }
}

enum Decoder {
    Plain,
    Zlib(flate2::write::ZlibDecoder<Vec<u8>>),
    Zstd(zstd::stream::write::Decoder<'static, Vec<u8>>),
}

pub struct Gateway {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    decoder: Decoder,
    pub ready: Value,
    pub seq: u64,
}

impl Gateway {
    pub async fn open(url: &str, compress: &str) -> Self {
        let url = format!("{}/?v=9&encoding=json&compress={compress}", url.replacen("http", "ws", 1));
        let (socket, _) = connect_async(url).await.unwrap();
        let decoder = match compress {
            "zlib-stream" => Decoder::Zlib(flate2::write::ZlibDecoder::new(Vec::new())),
            "zstd-stream" => Decoder::Zstd(zstd::stream::write::Decoder::new(Vec::new()).unwrap()),
            _ => Decoder::Plain,
        };
        let mut gateway = Self { socket, decoder, ready: Value::Null, seq: 0 };
        let hello = gateway.frame().await.unwrap();
        assert_eq!(hello["op"], 10);
        assert!(hello["d"]["heartbeat_interval"].as_u64().unwrap() > 1000);
        gateway
    }

    pub async fn send(&mut self, op: u8, d: Value) {
        self.socket.send(Message::text(json!({"op": op, "d": d}).to_string())).await.unwrap();
    }

    /// The next frame, or the code with which the server closed.
    pub async fn frame(&mut self) -> Result<Value, u16> {
        let message = timeout(Duration::from_secs(10), self.socket.next()).await.expect("nothing received");
        let text = match message {
            Some(Ok(Message::Text(t))) => t.to_string(),
            Some(Ok(Message::Binary(b))) => {
                let bytes = match &mut self.decoder {
                    Decoder::Plain => panic!("unexpected binary frame"),
                    Decoder::Zlib(d) => {
                        d.write_all(&b).unwrap();
                        d.flush().unwrap();
                        std::mem::take(d.get_mut())
                    }
                    Decoder::Zstd(d) => {
                        d.write_all(&b).unwrap();
                        d.flush().unwrap();
                        std::mem::take(d.get_mut())
                    }
                };
                let mut text = String::new();
                bytes.as_slice().read_to_string(&mut text).unwrap();
                text
            }
            Some(Ok(Message::Close(f))) => return Err(f.map_or(0, |f| f.code.into())),
            other => panic!("connection lost: {other:?}"),
        };
        // Everything sent must be readable by the shared protocol crate.
        let raw: RawFrame = serde_json::from_str(&text).unwrap();
        if let Some(name) = &raw.t {
            Event::parse(name, raw.d).unwrap_or_else(|e| panic!("{name}: {e}\n{text}"));
        }
        self.seq = raw.s.unwrap_or(self.seq);
        Ok(serde_json::from_str(&text).unwrap())
    }

    /// Skips to the next event of this name.
    pub async fn expect(&mut self, name: &str) -> Value {
        loop {
            let mut frame = self.frame().await.unwrap_or_else(|code| panic!("closed ({code}) before {name}"));
            if frame["t"] == name {
                return frame["d"].take();
            }
        }
    }

    /// Everything received until the server answers a heartbeat sent now, which
    /// comes after all that was caused by earlier requests.
    pub async fn drain(&mut self) -> Vec<Value> {
        self.send(1, json!(self.seq)).await;
        let mut frames = Vec::new();
        loop {
            let frame = self.frame().await.unwrap();
            if frame["op"] == 11 {
                return frames;
            }
            frames.push(frame);
        }
    }

    /// Skips to the end of the connection and returns the reason given.
    pub async fn closed(&mut self) -> u16 {
        loop {
            if let Err(code) = self.frame().await {
                return code;
            }
        }
    }

    /// Leaves properly. Windows throws away what was sent, the reason included,
    /// when a connection is dropped with something left to read.
    pub async fn close(mut self) {
        self.socket.close(None).await.unwrap();
        while timeout(Duration::from_secs(10), self.socket.next()).await.expect("no answer").is_some() {}
    }
}
