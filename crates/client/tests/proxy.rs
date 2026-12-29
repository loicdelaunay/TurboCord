//! Behind a mandatory proxy, as in many companies. The proxy comes from the
//! environment of the process, so the client runs in one of its own.

mod common;

use common::*;
use futures::SinkExt;
use parking_lot::Mutex;
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use serde_json::json;
use std::{process::Command, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{ServerConfig, crypto::aws_lc_rs, pki_types::PrivateKeyDer},
};
use tokio_tungstenite::{accept_async, tungstenite::Message};
use turbocord_client::*;

const API: &str = "api.example.org";
const GATEWAY: &str = "gateway.example.org";

/// The content of a file for an authority, and a server certified by it.
fn certified() -> (String, TlsAcceptor) {
    let authority_key = KeyPair::generate().unwrap();
    let mut authority = CertificateParams::new(Vec::new()).unwrap();
    authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let root = authority.self_signed(&authority_key).unwrap();
    let issuer = Issuer::new(authority, authority_key);
    let key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new([API, GATEWAY].map(str::to_owned)).unwrap().signed_by(&key, &issuer).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![leaf.der().clone()], PrivateKeyDer::try_from(key.serialize_der()).unwrap())
        .unwrap();
    (root.pem(), TlsAcceptor::from(Arc::new(config)))
}

async fn read_head(stream: &mut (impl AsyncReadExt + Unpin)) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
    }
    String::from_utf8(head).unwrap()
}

/// Speaks either kind of proxy protocol; returns the host asked for.
async fn tunnel(stream: &mut TcpStream, log: &Mutex<Vec<String>>) -> String {
    let mut first = [0];
    stream.peek(&mut first).await.unwrap();
    if first[0] != 5 {
        let head = read_head(stream).await;
        stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
        let authorized = head.to_ascii_lowercase().contains("proxy-authorization: basic dtpw");
        let host = head.strip_prefix("CONNECT ").unwrap().split(':').next().unwrap().to_owned();
        log.lock().push(format!("http {host} {authorized}"));
        return host;
    }
    let mut greeting = [0; 2];
    stream.read_exact(&mut greeting).await.unwrap();
    stream.read_exact(&mut vec![0; greeting[1].into()]).await.unwrap();
    stream.write_all(&[5, 0]).await.unwrap();
    let mut request = [0; 5];
    stream.read_exact(&mut request).await.unwrap();
    assert_eq!(request[..4], [5, 1, 0, 3], "a connection, by name");
    let mut host = vec![0; usize::from(request[4]) + 2];
    stream.read_exact(&mut host).await.unwrap();
    host.truncate(host.len() - 2);
    stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
    let host = String::from_utf8(host).unwrap();
    log.lock().push(format!("socks {host}"));
    host
}

#[tokio::test]
async fn everything_goes_through_the_proxy() {
    let (authority, tls) = certified();
    let dir = std::env::temp_dir().join(format!("turbocord-proxy-{}.pem", std::process::id()));
    std::fs::write(&dir, authority).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let log = Arc::<Mutex<Vec<String>>>::default();
    let seen = log.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (tls, log) = (tls.clone(), log.clone());
            tokio::spawn(async move {
                let host = tunnel(&mut stream, &log).await;
                // The servers behind the proxy, which are the proxy itself.
                let mut stream = tls.accept(stream).await.unwrap();
                if host == GATEWAY {
                    let mut socket = accept_async(stream).await.unwrap();
                    let hello = json!({ "op": 10, "d": { "heartbeat_interval": 45_000 } });
                    let ready = json!({ "op": 0, "s": 1, "t": "READY", "d": { "session_id": "s" } });
                    for frame in [hello, ready] {
                        socket.send(Message::text(frame.to_string())).await.unwrap();
                    }
                    return std::future::pending().await;
                }
                read_head(&mut stream).await;
                let body = r#"{"id":"1","username":"loic"}"#;
                let answer = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                stream.write_all(answer.as_bytes()).await.unwrap();
                let _ = stream.shutdown().await;
            });
        }
    });
    for (proxy, expected) in [
        (format!("http://u:p@{address}"), [format!("http {API} true"), format!("http {GATEWAY} true")]),
        (format!("socks5h://{address}"), [format!("socks {API}"), format!("socks {GATEWAY}")]),
    ] {
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.args(["--exact", "behind_a_proxy", "--ignored"]);
        for name in ["NO_PROXY", "no_proxy", "https_proxy", "HTTP_PROXY", "http_proxy", "SSL_CERT_DIR"] {
            child.env_remove(name);
        }
        child.env("HTTPS_PROXY", proxy).env("SSL_CERT_FILE", &dir);
        let output = tokio::task::spawn_blocking(move || child.output().unwrap()).await.unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && text.contains("1 passed"), "{text}");
        let mut asked = std::mem::take(&mut *seen.lock());
        // Where the certificate is refused, it was asked for again.
        asked.dedup();
        assert_eq!(asked, expected);
    }
    std::fs::remove_file(dir).unwrap();
}

#[tokio::test]
#[ignore = "run by the test above, in another process"]
async fn behind_a_proxy() {
    // The sound of a call would go round it by UDP. A server of this computer has none.
    assert!(!endpoints("http://127.0.0.1:9", "ws://127.0.0.1:9/").is_behind_proxy());
    let endpoints = endpoints(&format!("https://{API}"), &format!("wss://{GATEWAY}/"));
    assert!(endpoints.is_behind_proxy());
    let token = Token::new(TOKEN).unwrap();
    let rest = Rest::new(endpoints.clone(), Some(token.clone()), RestOptions::default()).unwrap();
    // Elsewhere the system alone says which authorities it trusts, and ours is not
    // among them: what is asked of the proxy is then all there is to see.
    let trusted = cfg!(target_os = "linux");
    match rest.me().await {
        Ok(me) => assert_eq!((me.username.as_str(), trusted), ("loic", true)),
        Err(e) => assert!(!trusted, "{e}"),
    }
    let runtime = tokio::runtime::Handle::current();
    let (_handle, mut events) = GatewayHandle::spawn(&runtime, &endpoints, token, GatewayOptions::default());
    let online = async {
        while let Some(event) = events.recv().await {
            match event {
                GatewayEvent::Status(Status::Online { .. }) => return true,
                GatewayEvent::Status(Status::Waiting { .. }) => return false,
                _ => {}
            }
        }
        false
    };
    assert_eq!(tokio::time::timeout(Duration::from_secs(10), online).await.unwrap(), trusted);
}
