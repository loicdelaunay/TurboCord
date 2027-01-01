use crate::{Error, Result, endpoints::is_encrypted, tls};
use futures::StreamExt;
use reqwest::{
    StatusCode, Upgraded,
    header::{
        CONNECTION, HeaderValue, ORIGIN, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, UPGRADE,
    },
    redirect::Policy,
};
use std::time::Duration;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        handshake::{client::generate_key, derive_accept_key},
        protocol::{
            CloseFrame, Role, WebSocketConfig,
            frame::{Utf8Bytes, coding::CloseCode},
        },
    },
};
use url::Url;

pub(crate) type Socket = WebSocketStream<Upgraded>;

/// Large enough for the first payload of an account with many guilds.
pub(crate) const MAX_MESSAGE: usize = 64 * 1024 * 1024;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// Opens a WebSocket that refuses messages over `max` bytes. The HTTP client does it, for
/// proxies and certificates to be handled as they are for the API.
pub(crate) async fn connect(url: &Url, origin: Option<&'static str>, max: usize) -> Result<Socket> {
    let mut address = url.clone();
    let scheme = if is_encrypted(url) { "https" } else { "http" };
    address.set_scheme(scheme).map_err(|()| Error::InvalidAddress)?;
    // `Connection`, not `connection`: the names mean the same, but what stands before the servers
    // of Discord answers 403 to a handshake that does not write them as the standard does.
    let http = tls::http(url, tls::HTTP1)?.http1_only().http1_title_case_headers().redirect(Policy::none()).build()?;
    let key = generate_key();
    let mut request = http
        .get(address)
        .header(CONNECTION, "Upgrade")
        .header(UPGRADE, "websocket")
        .header(SEC_WEBSOCKET_VERSION, "13")
        .header(SEC_WEBSOCKET_KEY, &key);
    if let Some(origin) = origin {
        request = request.header(ORIGIN, HeaderValue::from_static(origin));
    }
    let connecting = async {
        let answer = request.send().await?;
        let status = answer.status();
        if status != StatusCode::SWITCHING_PROTOCOLS {
            return Err(Error::from_response(status, b"", false));
        }
        if answer.headers().get(SEC_WEBSOCKET_ACCEPT).map(HeaderValue::as_bytes)
            != Some(derive_accept_key(key.as_bytes()).as_bytes())
        {
            return Err(Error::Protocol("not a WebSocket"));
        }
        Ok(answer.upgrade().await?)
    };
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, connecting).await.map_err(|_| Error::Timeout)??;
    let config = WebSocketConfig::default()
        .read_buffer_size(16 * 1024)
        .write_buffer_size(4 * 1024)
        .max_message_size(Some(max))
        .max_frame_size(Some(max));
    Ok(WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await)
}

/// Says goodbye without waiting for the answer for long.
pub(crate) async fn close(mut socket: Socket, code: u16) {
    let frame = CloseFrame { code: CloseCode::from(code), reason: Utf8Bytes::from_static("") };
    // To the end of what the other side sends: Windows throws away what has just been
    // sent, this reason included, when a socket goes with something left to read.
    let leave = async {
        if socket.close(Some(frame)).await.is_ok() {
            while let Some(Ok(_)) = socket.next().await {}
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), leave).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    /// Discord refused the login by QR code to lowercase names.
    #[tokio::test]
    async fn the_handshake_is_written_as_the_standard_does() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/?v=2", listener.local_addr().unwrap()).parse().unwrap();
        let server = async {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut seen = Vec::new();
            while !seen.ends_with(b"\r\n\r\n") {
                seen.push(socket.read_u8().await.unwrap());
            }
            socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").await.unwrap();
            String::from_utf8(seen).unwrap()
        };
        let (seen, answer) = tokio::join!(server, connect(&url, Some("https://discord.com"), MAX_MESSAGE));
        assert!(matches!(answer, Err(Error::Api { status: 403, .. })));
        for line in
            ["Connection: Upgrade", "Upgrade: websocket", "Sec-Websocket-Version: 13", "Origin: https://discord.com"]
        {
            assert!(seen.lines().any(|l| l == line), "{line} in {seen}");
        }
        // Under our own name.
        assert!(seen.contains(&format!("User-Agent: {}\r\n", crate::USER_AGENT)), "{seen}");
    }
}
