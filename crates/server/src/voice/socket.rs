//! The WebSocket of a call, at `/voice` on the port of everything else.

use super::{
    session::{Next, Session},
    states,
};
use crate::{app::App, error::Result, limit, net::ClientIp};
use axum::{
    extract::{
        Query, State, WebSocketUpgrade,
        ws::{CloseFrame, Message, WebSocket},
    },
    response::Response,
};
use serde::Deserialize;
use std::{
    net::IpAddr,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};
use tokio::time::{Instant, sleep_until, timeout, timeout_at};
use turbocord_model::voice::*;
use turbocord_rtp::{MAX_LAYERS, Mode};

const HEARTBEAT: Duration = Duration::from_millis(13_750);
/// How long an interrupted connection waits for its client. Sound goes on meanwhile.
const RESUME_WINDOW: Duration = Duration::from_secs(30);
/// To say who one is, then to look for one's address and choose.
const BEGIN_WITHIN: Duration = Duration::from_secs(20);
const SEND_WITHIN: Duration = Duration::from_secs(10);
/// The commit of a channel of 99 people takes 27 kB.
const MAX_PAYLOAD: usize = 64 << 10;
/// Messages accepted per minute. Each arrival or departure asks two or three of everybody.
const MAX_MESSAGES: u32 = 600;

#[derive(Deserialize)]
pub struct Params {
    v: Option<String>,
}

pub async fn connect(
    axum::extract::State(app): State<Arc<App>>,
    ClientIp(ip): ClientIp,
    Query(params): Query<Params>,
    upgrade: WebSocketUpgrade,
) -> Result<Response> {
    app.limits.check(limit::VOICE_CONNECT, ip)?;
    Ok(upgrade.max_message_size(MAX_PAYLOAD).max_frame_size(MAX_PAYLOAD).on_upgrade(async move |mut socket| {
        // The next one only adds what nobody has to use.
        let known = matches!(params.v.as_deref(), None | Some("8" | "9"));
        let ended = if known { run(&app, &mut socket, ip).await } else { Err(close::BAD_REQUEST) };
        if let Err(code) = ended {
            let reason = Some(CloseFrame { code, reason: reason(code).into() });
            let _ = timeout(SEND_WITHIN, socket.send(Message::Close(reason))).await;
        }
    }))
}

fn reason(code: u16) -> &'static str {
    match code {
        close::DECODE_ERROR => "Failed to decode payload.",
        close::NOT_AUTHENTICATED => "Not authenticated.",
        close::AUTHENTICATION_FAILED => "Authentication failed.",
        close::ALREADY_AUTHENTICATED => "Already authenticated.",
        close::SESSION_INVALID => "Session no longer valid.",
        close::SESSION_TIMED_OUT => "Session timeout.",
        close::SERVER_NOT_FOUND => "Server not found.",
        close::UNKNOWN_PROTOCOL => "Unknown protocol.",
        close::DISCONNECTED => "Disconnected.",
        close::SERVER_CRASHED => "Voice server crashed.",
        close::UNKNOWN_MODE => "Unknown encryption mode.",
        close::ENCRYPTION_REQUIRED => "E2EE/DAVE protocol required.",
        close::RATE_LIMITED => "Rate limited.",
        close::CALL_ENDED => "Call terminated.",
        _ => "Bad request.",
    }
}

/// Why a connection ends: `Err` carries the code to send, `Ok` means that the client left.
type Ended<T = ()> = std::result::Result<T, u16>;

/// Not a reason of the protocol: the link itself is lost.
const LOST: u16 = 1011;

enum Incoming {
    Json(ClientMessage),
    Binary(Vec<u8>),
    Closed {
        /// The client said it will not come back.
        for_good: bool,
    },
}

/// Cancel-safe.
async fn receive(socket: &mut WebSocket) -> Ended<Incoming> {
    loop {
        return Ok(match socket.recv().await {
            Some(Ok(Message::Text(t))) => {
                Incoming::Json(ClientMessage::parse(t.as_str()).map_err(|_| close::DECODE_ERROR)?)
            }
            Some(Ok(Message::Binary(b))) => Incoming::Binary(b.into()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            Some(Ok(Message::Close(f))) => {
                Incoming::Closed { for_good: f.is_none_or(|f| matches!(f.code, 1000 | 1001)) }
            }
            Some(Err(_)) | None => Incoming::Closed { for_good: false },
        });
    }
}

async fn send(socket: &mut WebSocket, message: Message) -> Ended {
    match timeout(SEND_WITHIN, socket.send(message)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(LOST),
    }
}

/// One that answers the client, and takes no number.
async fn answer(socket: &mut WebSocket, message: &ServerMessage) -> Ended {
    let text = message.to_json(None).map_err(|_| close::BAD_REQUEST)?;
    send(socket, Message::Text(text.into())).await
}

async fn run(app: &Arc<App>, socket: &mut WebSocket, ip: IpAddr) -> Ended {
    let interval = HEARTBEAT.as_millis() as u32;
    answer(socket, &ServerMessage::Hello(Hello { v: VERSION, heartbeat_interval: interval })).await?;
    let deadline = Instant::now() + BEGIN_WITHIN;
    let (session, epoch) = loop {
        let incoming = timeout_at(deadline, receive(socket)).await.map_err(|_| close::NOT_AUTHENTICATED)??;
        match incoming {
            Incoming::Closed { .. } => return Ok(()),
            Incoming::Json(ClientMessage::Heartbeat(beat)) => {
                answer(socket, &ServerMessage::HeartbeatAck(HeartbeatAck { t: beat.t })).await?;
            }
            Incoming::Json(ClientMessage::Identify(hello)) => {
                let Some(address) = app.voice.address(app, ip).await else {
                    tracing::error!("voice: the address of this server is not known, set `voice.address`");
                    return Err(close::SERVER_NOT_FOUND);
                };
                let session = app.voice.identify(app, &hello, ip)?;
                if let Err(code) = answer(socket, &ready(app, &session, &hello, address)).await {
                    end(app, &session, 0, false);
                    return Err(code);
                }
                break (session, 0);
            }
            Incoming::Json(ClientMessage::Resume(back)) => {
                let (session, epoch) = app.voice.resume(&back, ip)?;
                if let Err(code) = answer(socket, &ServerMessage::Resumed(Nothing)).await {
                    end(app, &session, epoch, true);
                    return Err(code);
                }
                break (session, epoch);
            }
            _ => return Err(close::NOT_AUTHENTICATED),
        }
    };
    let ended = serve(app, socket, &session, epoch).await;
    let resumable = matches!(ended, Ok(false) | Err(LOST | close::SESSION_TIMED_OUT | close::SERVER_CRASHED));
    end(app, &session, epoch, resumable);
    ended.map(|_| ())
}

fn ready(app: &App, session: &Session, hello: &Identify, address: IpAddr) -> ServerMessage {
    let given = |(layer, offered): (u8, &Stream)| Stream {
        kind: Some("video".into()),
        rid: offered.rid.chars().take(16).collect(),
        quality: offered.quality,
        active: Some(false),
        ssrc: Some(session.ssrcs.video(layer)),
        rtx_ssrc: Some(session.ssrcs.repair(layer)),
        ..Default::default()
    };
    ServerMessage::Ready(Ready {
        ssrc: session.ssrcs.sound(),
        ip: address.to_string(),
        port: app.voice.relay.as_ref().map_or(0, |r| r.port),
        modes: Mode::ALL.iter().map(|m| m.name().to_owned()).collect(),
        streams: (0..MAX_LAYERS).zip(&hello.streams).map(given).collect(),
        turbocord: Some(Extras { proof: true, tunnel_token: Some(session.tunnel.clone()) }),
    })
}

/// Returns whether the client left for good.
async fn serve(app: &Arc<App>, socket: &mut WebSocket, session: &Arc<Session>, epoch: u64) -> Ended<bool> {
    let patience = HEARTBEAT + HEARTBEAT / 2;
    let mut deadline = Instant::now() + patience;
    let begin = Instant::now() + BEGIN_WITHIN;
    let (mut window, mut messages) = (Instant::now(), 0);
    loop {
        let until = if session.selected.load(Relaxed) { deadline } else { deadline.min(begin) };
        let incoming = tokio::select! {
            () = session.wake.notified() => {
                if !flush(socket, session, epoch).await? {
                    return Ok(false);
                }
                continue;
            }
            () = sleep_until(until) => return Err(close::SESSION_TIMED_OUT),
            incoming = receive(socket) => incoming?,
        };
        if window.elapsed() > Duration::from_secs(60) {
            (window, messages) = (Instant::now(), 0);
        }
        messages += 1;
        if messages > MAX_MESSAGES {
            return Err(close::RATE_LIMITED);
        }
        match incoming {
            Incoming::Closed { for_good } => return Ok(for_good),
            Incoming::Binary(bytes) => {
                if let Some(command) = DaveCommand::read(&bytes) {
                    super::Voice::hear_dave(app, session, command)?;
                }
            }
            Incoming::Json(ClientMessage::Heartbeat(beat)) => {
                deadline = Instant::now() + patience;
                if let Some(number) = beat.seq_ack {
                    session.acknowledge(number);
                }
                answer(socket, &ServerMessage::HeartbeatAck(HeartbeatAck { t: beat.t })).await?;
            }
            Incoming::Json(ClientMessage::SelectProtocol(chosen)) => {
                if session.selected.swap(true, Relaxed) {
                    return Err(close::ALREADY_AUTHENTICATED);
                }
                let description = app.voice.select(app, session, &chosen)?;
                answer(socket, &description).await?;
            }
            Incoming::Json(ClientMessage::Identify(_) | ClientMessage::Resume(_)) => {
                return Err(close::ALREADY_AUTHENTICATED);
            }
            Incoming::Json(message) => super::Voice::hear(app, session, message),
        }
    }
}

/// Sends everything pending. False if another connection took over.
async fn flush(socket: &mut WebSocket, session: &Session, epoch: u64) -> Ended<bool> {
    loop {
        match session.take(epoch, 64) {
            Next::Messages(messages) if messages.is_empty() => return Ok(true),
            Next::Messages(messages) => {
                for message in messages {
                    send(socket, message).await?;
                }
            }
            Next::Close(code) => return Err(code),
            Next::Replaced => return Ok(false),
        }
    }
}

fn end(app: &Arc<App>, session: &Arc<Session>, epoch: u64, resumable: bool) {
    if !session.detach(epoch) {
        return;
    }
    let (app, session) = (app.clone(), session.clone());
    tokio::spawn(async move {
        if resumable {
            tokio::time::sleep(RESUME_WINDOW).await;
            if !session.abandoned(epoch) {
                return;
            }
        }
        if let Some(ticket) = app.voice.close(&app, &session) {
            states::leave_unless_back(&app, ticket).await;
        }
    });
}
