//! Login by scanning a code with the official mobile application.

use super::{exchange, parse_user};
use crate::{Error, Rest, Result, Token, ws};
use aws_lc_rs::{
    digest,
    encoding::AsDer,
    rsa::{KeySize, OAEP_SHA256_MGF1SHA256, OaepPrivateDecryptingKey, PrivateDecryptingKey},
};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use futures::{SinkExt, Stream, StreamExt, channel::mpsc, stream};
use serde::Deserialize;
use std::time::Duration;
use tokio::time::{Instant, sleep_until};
use tokio_tungstenite::tungstenite::Message;
use turbocord_model::Snowflake;
use zeroize::Zeroizing;

/// This gateway accepts no other origin. Nothing else is ever sent this header.
const ORIGIN: &str = "https://discord.com";
const EXPIRED: u16 = 4003;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct QrUser {
    pub id: Snowflake,
    pub username: String,
    /// For [`crate::Cdn::avatar`].
    pub avatar: Option<String>,
}

#[derive(Clone, Debug)]
pub enum QrState {
    /// The address to show as a QR code. Valid a few minutes.
    Code(String),
    /// Someone scanned it and now has to approve on their phone.
    Scanned(QrUser),
    Token(Token),
    /// Refused on the phone. Start again to get another code.
    Cancelled,
    /// Nobody scanned in time. Start again to get another code.
    Expired,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Received {
    Hello {
        heartbeat_interval: u64,
        timeout_ms: u64,
    },
    NonceProof {
        encrypted_nonce: String,
    },
    PendingRemoteInit {
        fingerprint: String,
    },
    PendingTicket {
        encrypted_user_payload: String,
    },
    PendingLogin {
        ticket: String,
    },
    Cancel,
    HeartbeatAck,
    #[serde(other)]
    Unknown,
}

/// The successive states of one attempt, ending with a token, a refusal, an
/// expiry or an error. Dropping the stream abandons it.
///
/// Answers [`Error::Unsupported`] where [`crate::Endpoints::remote_auth`] is absent.
pub fn qr(rest: &Rest) -> impl Stream<Item = Result<QrState>> + Send + Unpin + use<> {
    let rest = rest.clone();
    let (mut states, received) = mpsc::channel(4);
    let drive = async move {
        if let Err(e) = run(&rest, &mut states).await {
            let _ = states.send(Err(e)).await;
        }
    };
    // Driven by whoever reads the stream: no task outlives it.
    Box::pin(stream::select(received, stream::once(drive).filter_map(|()| async { None })))
}

async fn run(rest: &Rest, states: &mut mpsc::Sender<Result<QrState>>) -> Result<()> {
    let mut url = rest.endpoints().remote_auth.clone().ok_or(Error::Unsupported)?;
    url.set_query(Some("v=2"));
    let generated = tokio::task::spawn_blocking(Key::generate).await;
    let key = generated.map_err(|_| Error::Protocol("could not create a key"))??;
    let mut socket = ws::connect(&url, Some(ORIGIN), ws::MAX_MESSAGE).await?;

    let mut deadline = Instant::now() + Duration::from_secs(30);
    let mut interval = Duration::from_secs(60);
    let mut next_heartbeat = deadline;
    let mut acknowledged = true;
    let state = loop {
        let message = tokio::select! {
            message = socket.next() => message,
            () = sleep_until(deadline) => break QrState::Expired,
            () = sleep_until(next_heartbeat) => {
                if !acknowledged {
                    return Err(Error::Timeout);
                }
                acknowledged = false;
                next_heartbeat += interval;
                send(&mut socket, serde_json::json!({ "op": "heartbeat" })).await?;
                continue;
            }
        };
        let text = match message {
            Some(Ok(Message::Text(text))) => text,
            Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == EXPIRED => break QrState::Expired,
            Some(Ok(Message::Close(_))) | None => return Err(Error::Protocol("the login gateway hung up")),
            Some(Ok(_)) => continue,
            Some(Err(e)) => return Err(e.into()),
        };
        match serde_json::from_str(&text).map_err(|e| Error::decode("login gateway", &e))? {
            Received::Hello { heartbeat_interval, timeout_ms } => {
                interval = Duration::from_millis(heartbeat_interval.max(1000));
                next_heartbeat = Instant::now() + interval;
                deadline = Instant::now() + Duration::from_millis(timeout_ms.min(3_600_000));
                let public = BASE64_STANDARD.encode(&key.public);
                send(&mut socket, serde_json::json!({ "op": "init", "encoded_public_key": public })).await?;
            }
            Received::NonceProof { encrypted_nonce } => {
                let nonce = BASE64_URL_SAFE_NO_PAD.encode(&*key.decrypt(&encrypted_nonce)?);
                send(&mut socket, serde_json::json!({ "op": "nonce_proof", "nonce": nonce })).await?;
            }
            Received::PendingRemoteInit { fingerprint } => {
                // Anything else would make the user approve someone else's key.
                if fingerprint != key.fingerprint() {
                    return Err(Error::Protocol("the login gateway answered for another key"));
                }
                let _ = states.send(Ok(QrState::Code(format!("{ORIGIN}/ra/{fingerprint}")))).await;
            }
            Received::PendingTicket { encrypted_user_payload } => {
                let payload = key.decrypt(&encrypted_user_payload)?;
                let user = std::str::from_utf8(&payload).ok().and_then(parse_user);
                let user = user.ok_or(Error::Protocol("unexpected user from the login gateway"))?;
                let _ = states.send(Ok(QrState::Scanned(user))).await;
            }
            Received::PendingLogin { ticket } => {
                let token = key.decrypt(&exchange(rest, &ticket).await?)?;
                let token = std::str::from_utf8(&token).map_err(|_| Error::InvalidToken)?;
                break QrState::Token(Token::new(token)?);
            }
            Received::Cancel => break QrState::Cancelled,
            Received::HeartbeatAck => acknowledged = true,
            Received::Unknown => {}
        }
    };
    let _ = states.send(Ok(state)).await;
    ws::close(socket, 1000).await;
    Ok(())
}

async fn send(socket: &mut ws::Socket, value: serde_json::Value) -> Result<()> {
    Ok(socket.send(Message::text(value.to_string())).await?)
}

/// A key pair used for one login.
struct Key {
    private: OaepPrivateDecryptingKey,
    /// `SubjectPublicKeyInfo`, in DER.
    public: Vec<u8>,
}

impl Key {
    fn generate() -> Result<Self> {
        let failed = |_| Error::Protocol("could not create a key");
        let private = PrivateDecryptingKey::generate(KeySize::Rsa2048).map_err(failed)?;
        let public = private.public_key().as_der().map_err(failed)?.as_ref().to_vec();
        Ok(Self { private: OaepPrivateDecryptingKey::new(private).map_err(failed)?, public })
    }

    fn fingerprint(&self) -> String {
        BASE64_URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, &self.public))
    }

    fn decrypt(&self, encoded: &str) -> Result<Zeroizing<Vec<u8>>> {
        let failed = Error::Protocol("undecipherable answer from the login gateway");
        let Ok(encrypted) = BASE64_STANDARD.decode(encoded) else { return Err(failed) };
        let mut clear = Zeroizing::new(vec![0; self.private.min_output_size()]);
        let Ok(length) =
            self.private.decrypt(&OAEP_SHA256_MGF1SHA256, &encrypted, &mut clear, None).map(|clear| clear.len())
        else {
            return Err(failed);
        };
        clear.truncate(length);
        Ok(clear)
    }
}
