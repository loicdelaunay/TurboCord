//! The WebSocket of a call, in a task of its own: a slow one must not hold the sound back.

use crate::ws;
use futures::{SinkExt, StreamExt};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU16, Ordering},
    },
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};
use tokio_tungstenite::tungstenite::Message;
use url::Url;

/// The largest welcome of a channel full of people takes a tenth of this.
const MAX_MESSAGE: usize = 1024 * 1024;
const SEND_TIMEOUT: Duration = Duration::from_secs(15);
/// Messages waiting on each side. Beyond it, the server does not read any more.
const QUEUE: usize = 64;
/// Any code but 1000 and 1001, which would end the session.
const RESUMABLE: u16 = 4000;

pub(super) enum LinkEvent {
    Open,
    Message(Message),
    /// Last event, with the code of the server if it gave one.
    Closed(Option<u16>),
}

/// Dropping it closes the WebSocket, and leaves the session to be resumed.
pub(super) struct Link {
    out: mpsc::Sender<Message>,
    events: mpsc::Receiver<LinkEvent>,
    code: Arc<AtomicU16>,
}

impl Link {
    /// To be called from the runtime.
    pub fn open(url: Url) -> Self {
        let (out, outgoing) = mpsc::channel(QUEUE);
        let (incoming, events) = mpsc::channel(QUEUE);
        let code = Arc::new(AtomicU16::new(RESUMABLE));
        tokio::spawn(run(url, outgoing, incoming, code.clone()));
        Self { out, events, code }
    }

    pub async fn next(&mut self) -> LinkEvent {
        self.events.recv().await.unwrap_or(LinkEvent::Closed(None))
    }

    /// `false` when too much is waiting: the connection is stuck.
    pub fn send(&self, message: Message) -> bool {
        // Once closed, the last event says so, and why.
        !matches!(self.out.try_send(message), Err(mpsc::error::TrySendError::Full(_)))
    }

    /// Ends the session with the connection.
    pub fn leave(self) {
        self.code.store(1000, Ordering::Relaxed);
    }
}

async fn run(url: Url, mut out: mpsc::Receiver<Message>, events: mpsc::Sender<LinkEvent>, code: Arc<AtomicU16>) {
    let connected = tokio::select! {
        connected = ws::connect(&url, None, MAX_MESSAGE) => connected,
        () = events.closed() => return,
    };
    let mut socket = match connected {
        Ok(socket) => socket,
        Err(error) => {
            tracing::debug!(%error, "voice connection failed");
            let _ = events.send(LinkEvent::Closed(None)).await;
            return;
        }
    };
    // Not taken yet. Nothing is read meanwhile, but what has to leave does.
    let mut held = Some(LinkEvent::Open);
    let closed = loop {
        tokio::select! {
            message = out.recv() => match message {
                Some(message) => {
                    if !matches!(timeout(SEND_TIMEOUT, socket.send(message)).await, Ok(Ok(()))) {
                        break None;
                    }
                }
                // Nobody holds the other side any more.
                None => return ws::close(socket, code.load(Ordering::Relaxed)).await,
            },
            permit = events.reserve(), if held.is_some() => match permit {
                Ok(permit) => {
                    if let Some(event) = held.take() {
                        permit.send(event);
                    }
                }
                Err(_) => return ws::close(socket, code.load(Ordering::Relaxed)).await,
            },
            message = socket.next(), if held.is_none() => match message {
                Some(Ok(Message::Close(frame))) => break frame.map(|f| f.code.into()),
                Some(Ok(message)) => held = Some(LinkEvent::Message(message)),
                Some(Err(_)) | None => break None,
            },
        }
    };
    if let Some(event) = held {
        let _ = events.send(event).await;
    }
    let _ = events.send(LinkEvent::Closed(closed)).await;
    ws::close(socket, RESUMABLE).await;
}
