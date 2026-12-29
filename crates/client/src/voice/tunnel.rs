//! The WebSocket of our own server that carries the packets where UDP is blocked. A task of its
//! own: when it is stuck, what waits grows old in [`Queue`] and is dropped, nobody waits for it.

use crate::ws;
use futures::{SinkExt, StreamExt};
use parking_lot::Mutex;
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{Notify, mpsc},
    time::{Instant, timeout},
};
use tokio_tungstenite::tungstenite::{Bytes, Message};
use turbocord_model::Secret;
use turbocord_rtp::tunnel::{Out, Queue};
use url::Url;

use super::path::MAX_DATAGRAM;

const OPEN_WITHIN: Duration = Duration::from_secs(10);
/// Datagrams received and not read yet. Beyond it the tunnel is not read either, which the other
/// side notices.
const QUEUE: usize = 64;

/// Where it is, and what opens it.
#[derive(Clone)]
pub(super) struct Way {
    pub url: Url,
    pub token: Secret,
}

pub(super) enum TunnelEvent {
    /// Connected. Whether the server takes the token is only known from its answers.
    Open,
    Datagram(Bytes),
    /// The last event.
    Closed,
}

/// Dropping it closes the WebSocket.
pub(super) struct Tunnel {
    waiting: Arc<Waiting>,
    events: mpsc::Receiver<TunnelEvent>,
}

#[derive(Default)]
struct Waiting {
    queue: Mutex<Queue>,
    wake: Notify,
}

impl Way {
    /// Next to the WebSocket of the call, thus on the same host.
    pub fn beside(call: &Url, token: Secret) -> Option<Self> {
        let mut url = call.clone();
        url.set_query(None);
        url.path_segments_mut().ok()?.pop_if_empty().push("tunnel");
        Some(Self { url, token })
    }
}

impl Tunnel {
    /// To be called from the runtime.
    pub fn open(way: Way) -> Self {
        let (events, received) = mpsc::channel(QUEUE);
        let waiting = Arc::<Waiting>::default();
        tokio::spawn(run(way, waiting.clone(), events));
        Self { waiting, events: received }
    }

    pub async fn next(&mut self) -> TunnelEvent {
        self.events.recv().await.unwrap_or(TunnelEvent::Closed)
    }

    /// What came at the same time.
    pub fn next_now(&mut self) -> Option<TunnelEvent> {
        self.events.try_recv().ok()
    }

    /// Never waits.
    pub fn send(&self, datagram: &[u8]) {
        self.waiting.queue.lock().push(datagram.to_vec(), Instant::now().into_std());
        self.waiting.wake.notify_one();
    }
}

async fn run(way: Way, waiting: Arc<Waiting>, events: mpsc::Sender<TunnelEvent>) {
    let connect = async {
        let mut socket = ws::connect(&way.url, None, MAX_DATAGRAM).await?;
        let shown = socket.send(Message::text(way.token.expose())).await;
        Ok::<_, crate::Error>(shown.is_ok().then_some(socket))
    };
    let connected = tokio::select! {
        connected = timeout(OPEN_WITHIN, connect) => connected,
        () = events.closed() => return,
    };
    let socket = match connected {
        Ok(Ok(Some(socket))) => socket,
        Ok(Err(error)) => return tracing::debug!(%error, "no tunnel to the voice server"),
        Ok(Ok(None)) | Err(_) => return tracing::debug!("no tunnel to the voice server"),
    };
    if events.send(TunnelEvent::Open).await.is_err() {
        return ws::close(socket, 1000).await;
    }
    let (mut to_server, mut from_server) = socket.split();
    let receiving = async {
        while let Some(Ok(message)) = from_server.next().await {
            match message {
                Message::Binary(datagram) => {
                    if events.send(TunnelEvent::Datagram(datagram)).await.is_err() {
                        break;
                    }
                }
                Message::Pong(mark) => {
                    if waiting.queue.lock().returned(&mark, Instant::now().into_std()) {
                        waiting.wake.notify_one();
                    }
                }
                Message::Close(frame) => {
                    tracing::debug!(code = frame.map(|f| u16::from(f.code)), "the voice server closed the tunnel");
                    break;
                }
                _ => {}
            }
        }
    };
    let sending = async {
        loop {
            let ready = waiting.queue.lock().take(Instant::now().into_std());
            if ready.is_empty() {
                waiting.wake.notified().await;
                continue;
            }
            for out in ready {
                let message = match out {
                    Out::Datagram(datagram) => Message::binary(datagram),
                    Out::Mark(mark) => Message::Ping(mark.to_vec().into()),
                };
                if to_server.feed(message).await.is_err() {
                    return;
                }
            }
            if to_server.flush().await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        () = receiving => {}
        () = sending => {}
        () = events.closed() => {}
    }
    // Before saying goodbye, which may take a moment.
    drop(events);
    if let Ok(socket) = to_server.reunite(from_server) {
        ws::close(socket, 1000).await;
    }
}
