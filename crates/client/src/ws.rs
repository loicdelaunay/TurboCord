use crate::{Error, Result, USER_AGENT, endpoints::is_encrypted, tls};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
    tungstenite::{
        client::IntoClientRequest,
        handshake::client::Request,
        http::{HeaderValue, header},
        protocol::{
            CloseFrame, WebSocketConfig,
            frame::{Utf8Bytes, coding::CloseCode},
        },
    },
};
use url::Url;

pub(crate) type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Large enough for the first payload of an account with many guilds.
pub(crate) const MAX_MESSAGE: usize = 64 * 1024 * 1024;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

pub(crate) async fn connect(url: &Url, origin: Option<&'static str>) -> Result<Socket> {
    let mut request: Request = url.as_str().into_client_request()?;
    request.headers_mut().insert(header::USER_AGENT, HeaderValue::from_static(USER_AGENT));
    if let Some(origin) = origin {
        request.headers_mut().insert(header::ORIGIN, HeaderValue::from_static(origin));
    }
    let config = WebSocketConfig::default()
        .read_buffer_size(16 * 1024)
        .write_buffer_size(4 * 1024)
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    let connector = if is_encrypted(url) { Connector::Rustls(tls::config()?) } else { Connector::Plain };
    let connecting = connect_async_tls_with_config(request, Some(config), true, Some(connector));
    let (socket, _) = tokio::time::timeout(CONNECT_TIMEOUT, connecting).await.map_err(|_| Error::Timeout)??;
    Ok(socket)
}

/// Says goodbye without waiting for the answer for long.
pub(crate) async fn close(mut socket: Socket, code: u16) {
    let frame = CloseFrame { code: CloseCode::from(code), reason: Utf8Bytes::from_static("") };
    let _ = tokio::time::timeout(Duration::from_secs(2), socket.close(Some(frame))).await;
}
