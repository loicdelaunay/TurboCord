//! The WebSocket that carries the packets of someone whose network blocks UDP, at `/voice/tunnel`.
//!
//! It is only another way to the relay: the packets are the same, sealed the same way, and judged
//! by the same rules. Whoever does not show the token given to a call gets nothing.

use super::{MAX_DATAGRAM, Relay};
use crate::{app::App, error::Result, limit, net::ClientIp};
use axum::{
    extract::{
        WebSocketUpgrade,
        ws::{CloseFrame, Message, WebSocket},
    },
    response::Response,
};
use futures::{SinkExt, StreamExt};
use parking_lot::Mutex;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::{sync::Notify, time::timeout};
use turbocord_model::voice::close;
use turbocord_rtp::tunnel::{Out, Queue};

const TOKEN_WITHIN: Duration = Duration::from_secs(10);
/// Clients send a ping every few seconds.
const SILENT_FOR: Duration = Duration::from_secs(30);
/// Messages accepted per second, and as many in advance: a video in good quality takes 600.
const MAX_MESSAGES: u32 = 1000;

/// The end of a tunnel that the relay holds.
pub struct Tunnel {
    /// The SSRC of the sound of its owner. It carries nothing for anybody else.
    pub owner: u32,
    queue: Mutex<Queue>,
    wake: Notify,
    closed: AtomicBool,
}

impl Tunnel {
    pub fn new(owner: u32) -> Self {
        Self { owner, queue: Mutex::default(), wake: Notify::new(), closed: AtomicBool::new(false) }
    }

    /// Never waits.
    pub fn send(&self, datagram: &[u8]) {
        self.queue.lock().push(datagram.to_vec(), Instant::now());
        self.wake.notify_one();
    }

    pub fn close(&self) {
        self.closed.store(true, Relaxed);
        self.wake.notify_one();
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Relaxed)
    }
}

pub async fn connect(
    axum::extract::State(app): axum::extract::State<Arc<App>>,
    ClientIp(ip): ClientIp,
    upgrade: WebSocketUpgrade,
) -> Result<Response> {
    app.limits.check(limit::VOICE_CONNECT, ip)?;
    Ok(upgrade.max_message_size(MAX_DATAGRAM).max_frame_size(MAX_DATAGRAM).on_upgrade(async move |mut socket| {
        let token = match timeout(TOKEN_WITHIN, socket.recv()).await {
            Ok(Some(Ok(Message::Text(token)))) => token,
            _ => return,
        };
        let Some((relay, tunnel)) = app.voice.tunnel(&token) else {
            return end(socket, close::AUTHENTICATION_FAILED).await;
        };
        let code = carry(&mut socket, &relay, &tunnel).await;
        relay.leave_tunnel(&tunnel);
        end(socket, code).await;
    }))
}

async fn end(mut socket: WebSocket, code: u16) {
    let frame = CloseFrame { code, reason: "".into() };
    let _ = timeout(Duration::from_secs(5), socket.send(Message::Close(Some(frame)))).await;
}

/// Until one side stops. Returns the code to close with.
async fn carry(socket: &mut WebSocket, relay: &Relay, tunnel: &Arc<Tunnel>) -> u16 {
    let (mut to_client, mut from_client) = socket.split();
    // Apart from one another: a connection that is stuck in one direction still gives what comes
    // from the other, and what says that it is free again.
    let receiving = async {
        let mut outbox = super::relay::Outbox::default();
        let (mut second, mut count) = (Instant::now(), 0);
        loop {
            let Ok(message) = timeout(SILENT_FOR, from_client.next()).await else { return close::SESSION_TIMED_OUT };
            // The other half does not see it while it waits for someone who reads nothing.
            if tunnel.is_closed() {
                return 1000;
            }
            if second.elapsed() >= Duration::from_secs(1) {
                (second, count) = (Instant::now(), 0);
            }
            count += 1;
            if count > MAX_MESSAGES {
                return close::RATE_LIMITED;
            }
            match message {
                Some(Ok(Message::Binary(datagram))) => {
                    relay.receive_through(tunnel, &mut Vec::from(datagram), &mut outbox);
                }
                Some(Ok(Message::Pong(mark))) => {
                    if tunnel.queue.lock().returned(&mark, Instant::now()) {
                        tunnel.wake.notify_one();
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Text(_))) => {}
                Some(Ok(Message::Close(_)) | Err(_)) | None => return 1000,
            }
        }
    };
    let sending = async {
        while !tunnel.is_closed() {
            let ready = tunnel.queue.lock().take(Instant::now());
            if ready.is_empty() {
                tunnel.wake.notified().await;
                continue;
            }
            for out in ready {
                let message = match out {
                    Out::Datagram(datagram) => Message::Binary(datagram.into()),
                    Out::Mark(mark) => Message::Ping(mark.to_vec().into()),
                };
                if to_client.feed(message).await.is_err() {
                    return 1000;
                }
            }
            if to_client.flush().await.is_err() {
                return 1000;
            }
        }
        // The call is over, or another tunnel took the place of this one.
        1000
    };
    tokio::select! {
        code = receiving => code,
        code = sending => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::get};
    use tokio::sync::oneshot;

    /// Someone who left, reads nothing, and goes on talking.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stuck_tunnel_ends_with_the_call() {
        let relay = Relay::bind("127.0.0.1:0".parse().unwrap(), 80_000_000, 4_000_000).unwrap();
        let tunnel = Arc::new(Tunnel::new(8));
        let (over, ended) = oneshot::channel();
        let given = Arc::new(Mutex::new(Some((relay.clone(), tunnel.clone(), over))));
        let connect = async move |upgrade: WebSocketUpgrade| {
            let (relay, tunnel, over) = given.lock().take().unwrap();
            upgrade.on_upgrade(async move |mut socket| _ = over.send(carry(&mut socket, &relay, &tunnel).await))
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, Router::new().route("/", get(connect))).into_future());
        let (mut client, _) = tokio_tungstenite::connect_async(format!("ws://{address}/")).await.unwrap();
        let talking = tokio::spawn(async move {
            while client.send(tokio_tungstenite::tungstenite::Message::binary(vec![1])).await.is_ok() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        // More than the system keeps, before the first mark is missed.
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(900) {
            (0..64).for_each(|_| tunnel.send(&[0; MAX_DATAGRAM]));
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert!(!tunnel.queue.lock().take(Instant::now()).is_empty(), "nothing is stuck");
        tunnel.close();
        timeout(Duration::from_secs(5), ended).await.expect("it goes on without a call").unwrap();
        timeout(Duration::from_secs(5), talking).await.expect("the connection is still there").unwrap();
        relay.stop();
    }
}
