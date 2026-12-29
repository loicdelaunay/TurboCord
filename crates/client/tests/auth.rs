mod common;

use aws_lc_rs::{
    digest,
    rsa::{OAEP_SHA256_MGF1SHA256, OaepPublicEncryptingKey, PublicEncryptingKey},
};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use common::*;
use futures::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request, Response},
    },
};
use turbocord_client::{
    auth::{self, Login, QrState, Registration},
    *,
};

fn anonymous(mock: &Mock) -> Rest {
    Rest::new(mock.endpoints(), None, RestOptions::default()).unwrap()
}

#[tokio::test]
async fn password_login() {
    let mock = Mock::new(|seen, _| {
        if seen.json()["password"] == "right" {
            answer(200, json!({ "user_id": "1", "token": "fresh", "settings": {} }))
        } else {
            let wrong = json!({ "_errors": [{ "code": "INVALID_LOGIN", "message": "Wrong" }] });
            answer(400, json!({ "code": 50035, "message": "Invalid Form Body", "errors": { "login": wrong } }))
        }
    })
    .await;
    // A token of a previous session must not be sent with a login.
    let rest = mock.rest();
    let Login::Token(token) = auth::login(&rest, " a@b.c ", "right").await.unwrap() else { panic!() };
    assert_eq!(token.expose(), "fresh");
    let seen = &mock.seen()[0];
    assert_eq!((seen.line().as_str(), seen.header("authorization")), ("POST /api/v9/auth/login", None));
    assert_eq!(seen.json()["login"], "a@b.c");
    let wrong = auth::login(&rest, "a", "wrong").await.unwrap_err();
    assert_eq!(wrong.field_errors()[0].code, "INVALID_LOGIN");
}

#[tokio::test]
async fn login_with_a_second_factor() {
    let mock = Mock::new(|seen, _| match seen.path.trim_start_matches("/api/v9") {
        "/auth/login" => answer(
            200,
            json!({ "mfa": true, "ticket": "t", "login_instance_id": "i", "totp": true, "sms": true, "backup": false, "token": null }),
        ),
        "/auth/mfa/sms/send" => answer(200, json!({ "phone": "+*******0085" })),
        _ if seen.json()["code"] == "123456" => answer(200, json!({ "token": "fresh" })),
        _ => answer(400, json!({ "code": 60008, "message": "Invalid two-factor code" })),
    })
    .await;
    let mut endpoints = mock.endpoints();
    endpoints.quirks.official = true;
    let rest = Rest::new(endpoints, None, RestOptions::default()).unwrap();
    let Login::MfaRequired(pending) = auth::login(&rest, "a", "b").await.unwrap() else { panic!() };
    assert_eq!(pending.methods, [MfaMethod::Totp, MfaMethod::Sms]);
    assert_eq!(auth::send_sms(&rest, &pending).await.unwrap(), "+*******0085");
    assert_eq!(auth::verify(&rest, &pending, MfaMethod::Totp, "000000").await.unwrap_err().api_code(), 60008);
    let token = auth::verify(&rest, &pending, MfaMethod::Sms, "123 456").await.unwrap();
    assert_eq!(token.expose(), "fresh");
    let last = mock.seen().pop().unwrap();
    assert_eq!(last.path, "/api/v9/auth/mfa/sms");
    assert_eq!(last.json(), json!({ "ticket": "t", "code": "123456", "login_instance_id": "i" }));
}

#[tokio::test]
async fn captcha_suspension_and_new_location_reach_the_user() {
    let mock = Mock::new(|_, before| match before {
        0 => answer(400, json!({ "captcha_key": ["captcha-required"], "captcha_sitekey": "k" })),
        1 => answer(403, json!({ "user_id": "1", "suspended_user_token": "x" })),
        _ => {
            let mail =
                json!({ "_errors": [{ "code": "ACCOUNT_LOGIN_VERIFICATION_EMAIL", "message": "New location" }] });
            answer(400, json!({ "code": 50035, "errors": { "login": mail } }))
        }
    })
    .await;
    let rest = anonymous(&mock);
    assert!(matches!(auth::login(&rest, "a", "b").await, Err(Error::Captcha)));
    assert!(matches!(auth::login(&rest, "a", "b").await, Err(Error::Suspended)));
    assert!(matches!(auth::login(&rest, "a", "b").await, Err(Error::ConfirmLoginByEmail)));
    assert_eq!(mock.seen().len(), 3);
}

#[tokio::test]
async fn registration_is_for_self_hosted_servers() {
    let mock = Mock::new(|_, _| answer(200, json!({ "token": "fresh" }))).await;
    let registration = Registration {
        username: "loic".into(),
        password: Password::new("hunter2"),
        email: None,
        invite: Some("abc".into()),
        date_of_birth: None,
        consent: true,
    };
    assert!(!format!("{registration:?}").contains("hunter2"));
    let token = auth::register(&anonymous(&mock), &registration).await.unwrap();
    assert_eq!(token.expose(), "fresh");
    assert_eq!(
        mock.seen()[0].json(),
        json!({ "username": "loic", "password": "hunter2", "invite": "abc", "consent": true })
    );
    let mut official = mock.endpoints();
    official.quirks.official = true;
    let rest = Rest::new(official, None, RestOptions::default()).unwrap();
    assert!(matches!(auth::register(&rest, &registration).await, Err(Error::Unsupported)));
    assert_eq!(mock.seen().len(), 1);
}

#[tokio::test]
async fn logout_forgets_even_a_dead_token() {
    let mock = Mock::new(|_, _| answer(401, "{}")).await;
    let rest = mock.rest();
    auth::logout(&rest).await.unwrap();
    assert_eq!(mock.seen()[0].header("authorization"), Some(TOKEN));
    let _ = rest.me().await;
    assert_eq!(mock.seen()[1].header("authorization"), None);
}

// ---- QR code ----

type Socket = WebSocketStream<TcpStream>;

async fn receive(socket: &mut Socket) -> Value {
    loop {
        if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
            return serde_json::from_str(&text).unwrap();
        }
    }
}

async fn send(socket: &mut Socket, value: Value) {
    socket.send(Message::text(value.to_string())).await.unwrap();
}

/// The client's public key as this fake server received it.
struct Client {
    key: OaepPublicEncryptingKey,
    fingerprint: String,
}

impl Client {
    fn encrypt(&self, text: &[u8]) -> String {
        let mut out = vec![0; self.key.ciphertext_size()];
        let out = self.key.encrypt(&OAEP_SHA256_MGF1SHA256, text, &mut out, None).unwrap();
        BASE64_STANDARD.encode(out)
    }
}

/// Runs the handshake as Discord documents it, checking the client's side.
async fn handshake(listener: TcpListener) -> (Socket, Client) {
    let (stream, _) = listener.accept().await.unwrap();
    let check = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
        assert_eq!(request.headers()["origin"], "https://discord.com");
        assert_eq!(request.uri().query(), Some("v=2"));
        Ok(response)
    };
    let mut socket = accept_hdr_async(stream, check).await.unwrap();
    send(&mut socket, json!({ "op": "hello", "timeout_ms": 60_000, "heartbeat_interval": 41_250 })).await;
    let init = receive(&mut socket).await;
    assert_eq!(init["op"], "init");
    let spki = BASE64_STANDARD.decode(init["encoded_public_key"].as_str().unwrap()).unwrap();
    let key = OaepPublicEncryptingKey::new(PublicEncryptingKey::from_der(&spki).unwrap()).unwrap();
    let client = Client { key, fingerprint: BASE64_URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, &spki)) };
    let nonce = [250u8; 32];
    send(&mut socket, json!({ "op": "nonce_proof", "encrypted_nonce": client.encrypt(&nonce) })).await;
    let proof = receive(&mut socket).await;
    assert_eq!(proof, json!({ "op": "nonce_proof", "nonce": BASE64_URL_SAFE_NO_PAD.encode(nonce) }));
    (socket, client)
}

async fn qr_server() -> (TcpListener, Mock, Rest, Arc<Mutex<String>>) {
    let encrypted = Arc::new(Mutex::new(String::new()));
    let shared = encrypted.clone();
    let mock = Mock::new(move |seen, _| {
        assert_eq!(seen.line(), "POST /api/v9/users/@me/remote-auth/login");
        // Only the WebSocket pretends to come from there.
        assert_eq!(seen.header("origin"), None);
        assert_eq!(seen.json(), json!({ "ticket": "the-ticket" }));
        answer(200, json!({ "encrypted_token": *shared.lock() }))
    })
    .await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut endpoints = mock.endpoints();
    endpoints.remote_auth = Some(format!("ws://{}/", listener.local_addr().unwrap()).parse().unwrap());
    let rest = Rest::new(endpoints, None, RestOptions::default()).unwrap();
    (listener, mock, rest, encrypted)
}

#[tokio::test]
async fn qr_login() {
    let (listener, _mock, rest, encrypted) = qr_server().await;
    let server = tokio::spawn(async move {
        let (mut socket, client) = handshake(listener).await;
        send(&mut socket, json!({ "op": "pending_remote_init", "fingerprint": client.fingerprint })).await;
        *encrypted.lock() = client.encrypt(b"qr-token");
        let user = client.encrypt("852892297661906993:0:05145c:lo:ic".as_bytes());
        send(&mut socket, json!({ "op": "pending_ticket", "encrypted_user_payload": user })).await;
        send(&mut socket, json!({ "op": "pending_login", "ticket": "the-ticket" })).await;
        let _ = socket.next().await;
        client.fingerprint
    });
    let states: Vec<_> = auth::qr(&rest).map(Result::unwrap).collect().await;
    let fingerprint = server.await.unwrap();
    let [QrState::Code(url), QrState::Scanned(user), QrState::Token(token)] = &states[..] else { panic!("{states:?}") };
    assert_eq!(*url, format!("https://discord.com/ra/{fingerprint}"));
    assert_eq!((user.username.as_str(), user.avatar.as_deref()), ("lo:ic", Some("05145c")));
    assert_eq!(token.expose(), "qr-token");
}

#[tokio::test]
async fn qr_refusal_expiry_and_impostor() {
    let (listener, _mock, rest, _) = qr_server().await;
    tokio::spawn(async move {
        let (mut socket, client) = handshake(listener).await;
        send(&mut socket, json!({ "op": "pending_remote_init", "fingerprint": client.fingerprint })).await;
        send(&mut socket, json!({ "op": "cancel" })).await;
        let _ = socket.next().await;
    });
    let states: Vec<_> = auth::qr(&rest).collect().await;
    assert!(matches!(&states[..], [Ok(QrState::Code(_)), Ok(QrState::Cancelled)]), "{states:?}");

    let (listener, _mock, rest, _) = qr_server().await;
    tokio::spawn(async move {
        let (mut socket, _) = handshake(listener).await;
        let frame = tokio_tungstenite::tungstenite::protocol::CloseFrame { code: 4003.into(), reason: "".into() };
        socket.close(Some(frame)).await.unwrap();
        while socket.next().await.is_some() {}
    });
    let states: Vec<_> = auth::qr(&rest).collect().await;
    assert!(matches!(&states[..], [Ok(QrState::Expired)]), "{states:?}");

    // Showing this code would log the user in for someone else.
    let (listener, _mock, rest, _) = qr_server().await;
    tokio::spawn(async move {
        let (mut socket, _) = handshake(listener).await;
        send(&mut socket, json!({ "op": "pending_remote_init", "fingerprint": "another" })).await;
        let _ = socket.next().await;
    });
    let states: Vec<_> = auth::qr(&rest).collect().await;
    assert!(matches!(&states[..], [Err(Error::Protocol(_))]), "{states:?}");

    let self_hosted = Mock::new(|_, _| answer(200, "")).await;
    assert!(matches!(auth::qr(&anonymous(&self_hosted)).next().await, Some(Err(Error::Unsupported))));
}
