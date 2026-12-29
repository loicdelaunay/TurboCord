use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// Files over HTTP/1.1 with `ETag`, `Range` and accidents.
pub struct Server {
    pub url: String,
    shared: Arc<Mutex<Shared>>,
}

#[derive(Default)]
struct Shared {
    files: HashMap<String, Vec<u8>>,
    /// For the next responses: close the connection after that many bytes.
    cuts: VecDeque<usize>,
    log: Vec<Request>,
    no_ranges: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub path: String,
    pub range: Option<String>,
    pub etag: Option<String>,
    pub status: u16,
}

impl Server {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let shared = Arc::<Mutex<Shared>>::default();
        let state = shared.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let state = state.clone();
                tokio::spawn(async move { serve(stream, state).await });
            }
        });
        Self { url, shared }
    }

    pub fn put(&self, path: &str, bytes: &[u8]) {
        self.shared.lock().unwrap().files.insert(path.into(), bytes.into());
    }

    pub fn remove(&self, path: &str) {
        self.shared.lock().unwrap().files.remove(path);
    }

    pub fn cut(&self, after: &[usize]) {
        self.shared.lock().unwrap().cuts.extend(after);
    }

    pub fn ignore_ranges(&self) {
        self.shared.lock().unwrap().no_ranges = true;
    }

    /// The requests since the last call.
    pub fn log(&self) -> Vec<Request> {
        std::mem::take(&mut self.shared.lock().unwrap().log)
    }
}

async fn serve(stream: TcpStream, shared: Arc<Mutex<Shared>>) -> Option<()> {
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    stream.read_line(&mut line).await.ok()?;
    let mut request = Request { path: line.split(' ').nth(1)?.into(), ..Default::default() };
    loop {
        line.clear();
        stream.read_line(&mut line).await.ok()?;
        let Some((name, value)) = line.trim().split_once(": ") else { break };
        match name.to_lowercase().as_str() {
            "range" => request.range = Some(value.into()),
            "if-none-match" => request.etag = Some(value.into()),
            _ => {}
        }
    }

    let (head, body) = {
        let mut shared = shared.lock().unwrap();
        let file = shared.files.get(&request.path).cloned();
        let etag = file.as_ref().map(|f| {
            format!(
                "\"{}\"",
                crate::fetch::hex(&sha2::Digest::finalize(sha2::Digest::chain_update(
                    <sha2::Sha256 as sha2::Digest>::new(),
                    f
                )))
            )
        });
        let start = request.range.as_deref().filter(|_| !shared.no_ranges);
        let start = start.and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok());
        let (status, extra, body) = match (file, start) {
            (None, _) => (404, String::new(), Vec::new()),
            (Some(_), _) if request.etag.is_some() && request.etag == etag => (304, String::new(), Vec::new()),
            (Some(file), Some(start)) if start >= file.len() => (416, String::new(), Vec::new()),
            (Some(file), Some(start)) => {
                let range = format!("Content-Range: bytes {start}-{}/{}\r\n", file.len() - 1, file.len());
                (206, range, file[start..].to_vec())
            }
            (Some(file), None) => (200, String::new(), file),
        };
        request.status = status;
        shared.log.push(request);
        let etag = etag.map(|e| format!("ETag: {e}\r\n")).unwrap_or_default();
        let head =
            format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n{etag}{extra}\r\n", body.len());
        let end = shared.cuts.pop_front().unwrap_or(usize::MAX).min(body.len());
        (head, body[..end].to_vec())
    };
    stream.write_all(head.as_bytes()).await.ok()?;
    stream.write_all(&body).await.ok()?;
    stream.shutdown().await.ok()
}
