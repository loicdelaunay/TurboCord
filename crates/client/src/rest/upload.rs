//! Files, streamed from the disk.

use super::{Rest, encode, messages::NewMessage};
use crate::{
    Error, Result,
    endpoints::{is_encrypted, is_local},
};
use bytes::Bytes;
use futures::TryStreamExt;
use reqwest::{
    Body, RequestBuilder, StatusCode,
    header::{CONTENT_LENGTH, CONTENT_TYPE},
    multipart::{self, Part},
};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::io::AsyncReadExt;
use tokio_util::io::ReaderStream;
use turbocord_model::{Message, Snowflake};
use url::Url;

/// Called with the bytes sent so far and the total, from the network side.
/// The first number goes back when a transfer has to start again.
pub type Progress = Arc<dyn Fn(u64, u64) + Send + Sync>;

#[derive(Clone, Debug)]
pub enum UploadSource {
    File(PathBuf),
    /// Something that is not on the disk, such as a pasted image.
    Memory(Bytes),
}

/// A file to attach.
#[derive(Clone, Debug)]
pub struct Upload {
    pub source: UploadSource,
    /// Prefixed with `SPOILER_` to hide it until clicked.
    pub filename: String,
    pub description: Option<String>,
    /// For a voice message, which holds nothing else.
    pub voice: Option<VoiceInfo>,
}

/// What a voice message says of its file, besides the flag of the message.
#[derive(Clone, PartialEq, Debug, Default, Serialize)]
pub struct VoiceInfo {
    pub duration_secs: f64,
    /// Its shape: one byte for each moment, 256 at most, in base64.
    pub waveform: String,
}

impl Upload {
    /// `None` when the path does not end with a file name.
    pub fn file(path: impl Into<PathBuf>) -> Option<Self> {
        let path = path.into();
        let filename = path.file_name()?.to_string_lossy().into_owned();
        Some(Self { source: UploadSource::File(path), filename, description: None, voice: None })
    }

    async fn size(&self) -> Result<u64> {
        match &self.source {
            UploadSource::Memory(bytes) => Ok(bytes.len() as u64),
            UploadSource::File(path) => {
                let info = tokio::fs::metadata(path).await.map_err(Error::File)?;
                if !info.is_file() {
                    return Err(Error::File(std::io::ErrorKind::InvalidInput.into()));
                }
                Ok(info.len())
            }
        }
    }

    async fn body(&self, size: u64, meter: &Meter) -> Result<Body> {
        let meter = meter.clone();
        Ok(match &self.source {
            UploadSource::Memory(bytes) => {
                const CHUNK: usize = 64 * 1024;
                let bytes = bytes.clone();
                let chunks = (0..bytes.len().div_ceil(CHUNK)).map(move |i| {
                    let chunk = bytes.slice(i * CHUNK..bytes.len().min((i + 1) * CHUNK));
                    meter.add(chunk.len());
                    Ok::<_, std::io::Error>(chunk)
                });
                Body::wrap_stream(futures::stream::iter(chunks))
            }
            UploadSource::File(path) => {
                let file = tokio::fs::File::open(path).await.map_err(Error::File)?;
                // A file still being written must not exceed the announced size.
                let stream = ReaderStream::with_capacity(file.take(size), 64 * 1024);
                Body::wrap_stream(stream.inspect_ok(move |chunk| meter.add(chunk.len())))
            }
        })
    }
}

/// A file the server already received, ready to be attached to a message.
#[derive(Clone, Debug, Serialize)]
pub(super) struct Uploaded {
    pub id: String,
    pub filename: String,
    /// Absent when the file travels within the message itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uploaded_filename: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(flatten)]
    pub voice: Option<VoiceInfo>,
}

/// Files received by the server, which deletes them unless they are [`used`](Self::used):
/// a message may be refused, or given up.
pub(super) struct Sent {
    rest: Rest,
    files: Vec<Uploaded>,
}

impl Sent {
    pub fn files(&self) -> Vec<Uploaded> {
        self.files.clone()
    }

    pub fn used(mut self) {
        self.files.clear();
    }
}

impl Drop for Sent {
    fn drop(&mut self) {
        let names: Vec<_> = std::mem::take(&mut self.files).into_iter().filter_map(|f| f.uploaded_filename).collect();
        let (false, Ok(runtime)) = (names.is_empty(), tokio::runtime::Handle::try_current()) else { return };
        let rest = self.rest.clone();
        runtime.spawn(async move {
            for name in names {
                // Otherwise the server gets rid of them by itself, later.
                let _ = rest.delete(format!("/attachments/{}", encode(&name))).done().await;
            }
        });
    }
}

impl Uploaded {
    fn new(index: usize, file: &Upload, uploaded_filename: Option<String>) -> Self {
        Self {
            id: index.to_string(),
            filename: file.filename.clone(),
            uploaded_filename,
            description: file.description.clone(),
            voice: file.voice.clone(),
        }
    }
}

#[derive(Clone)]
struct Meter {
    sent: Arc<AtomicU64>,
    total: u64,
    report: Option<Progress>,
}

impl Meter {
    fn new(total: u64, report: Option<Progress>) -> Self {
        Self { sent: Arc::default(), total, report }
    }

    fn add(&self, bytes: usize) {
        let sent = self.sent.fetch_add(bytes as u64, Ordering::Relaxed) + bytes as u64;
        if let Some(report) = &self.report {
            report(sent, self.total);
        }
    }

    fn set(&self, sent: u64) {
        self.sent.store(sent, Ordering::Relaxed);
    }
}

/// A `multipart/form-data` body, built again for each attempt.
pub(crate) struct Form<'a> {
    fields: Vec<(&'static str, String)>,
    /// With the name of their field.
    files: Vec<(String, &'a Upload, u64)>,
    meter: Meter,
}

impl<'a> Form<'a> {
    pub async fn new(
        fields: Vec<(&'static str, String)>,
        files: Vec<(String, &'a Upload)>,
        progress: Option<Progress>,
    ) -> Result<Self> {
        let mut sized = Vec::new();
        for (name, file) in files {
            sized.push((name, file, file.size().await?));
        }
        let total = sized.iter().map(|(.., size)| size).sum();
        Ok(Self { fields, files: sized, meter: Meter::new(total, progress) })
    }

    pub fn size(&self) -> u64 {
        self.meter.total
    }

    pub fn describe(&self) -> String {
        let names: Vec<_> = self.files.iter().map(|(_, file, size)| format!("{} ({size} B)", file.filename)).collect();
        format!("multipart/form-data: {}", names.join(", "))
    }

    pub async fn attach(&self, request: RequestBuilder) -> Result<RequestBuilder> {
        self.meter.set(0);
        let mut form = multipart::Form::new();
        for (name, value) in &self.fields {
            let mut part = Part::text(value.clone());
            if *name == "payload_json" {
                part = part.mime_str("application/json")?;
            }
            form = form.part(*name, part);
        }
        for (name, file, size) in &self.files {
            let part = Part::stream_with_length(file.body(*size, &self.meter).await?, *size)
                .file_name(file.filename.clone())
                .mime_str(content_type(&file.filename))?;
            form = form.part(name.clone(), part);
        }
        Ok(request.timeout(patience(self.meter.total)).multipart(form))
    }
}

/// Long enough for a slow line, finite for a dead one.
fn patience(size: u64) -> Duration {
    Duration::from_secs(60 + size / (16 * 1024))
}

fn content_type(filename: &str) -> &'static str {
    match filename.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).as_deref() {
        Some("png" | "apng") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("json") => "application/json",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mp3") => "audio/mpeg",
        Some("ogg") => "audio/ogg",
        _ => "application/octet-stream",
    }
}

impl Rest {
    /// Sends a message with files. Dropping the future cancels the transfer.
    pub async fn send_files(
        &self,
        channel: Snowflake,
        message: &NewMessage,
        files: &[Upload],
        progress: Option<Progress>,
    ) -> Result<Message> {
        if files.is_empty() {
            return self.send_message(channel, message).await;
        }
        let path = format!("/channels/{channel}/messages");
        let mut message = message.clone();
        if let Some(sent) = self.upload(channel, files, progress.clone()).await? {
            message.attachments = sent.files();
            let message = self.post(path).json(&message).ordered().receive("message").await?;
            sent.used();
            return Ok(message);
        }
        message.attachments = inline(files);
        let form = with_files(&message, files, progress).await?;
        self.post(path).form(form).ordered().receive("message").await
    }

    /// Transfers files ahead of the message using them. `None` when this server
    /// only accepts them within the message.
    pub(super) async fn upload(
        &self,
        channel: Snowflake,
        files: &[Upload],
        progress: Option<Progress>,
    ) -> Result<Option<Sent>> {
        #[derive(Serialize)]
        struct Announced<'a> {
            id: String,
            filename: &'a str,
            file_size: u64,
        }
        #[derive(Deserialize)]
        struct Slots {
            attachments: Vec<Slot>,
        }
        #[derive(Deserialize)]
        struct Slot {
            upload_url: String,
            upload_filename: String,
        }

        if !self.inner.cloud_uploads.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let mut announced = Vec::with_capacity(files.len());
        for (i, file) in files.iter().enumerate() {
            announced.push(Announced { id: i.to_string(), filename: &file.filename, file_size: file.size().await? });
        }
        let body = serde_json::json!({ "files": announced });
        let slots: Slots =
            match self.post(format!("/channels/{channel}/attachments")).json(&body).receive("upload").await {
                Ok(slots) => slots,
                // The route does not exist, as opposed to the channel (code 10003).
                Err(e @ Error::Api { status: 404 | 405 | 501, .. }) if e.api_code() < 10_000 => {
                    self.inner.cloud_uploads.store(false, Ordering::Relaxed);
                    return Ok(None);
                }
                Err(e) => return Err(e),
            };
        if slots.attachments.len() != files.len() {
            return Err(Error::Protocol("the server prepared another number of files"));
        }
        let meter = Meter::new(announced.iter().map(|a| a.file_size).sum(), progress);
        let mut sent = Sent { rest: self.clone(), files: Vec::with_capacity(files.len()) };
        for (i, (file, slot)) in files.iter().zip(slots.attachments).enumerate() {
            let url = Url::parse(&slot.upload_url).map_err(|_| Error::Protocol("not an upload address"))?;
            sent.files.push(Uploaded::new(i, file, Some(slot.upload_filename)));
            self.transfer(file, announced[i].file_size, url, &meter).await?;
        }
        Ok(Some(sent))
    }

    /// The address belongs to a storage service: the token must not go there.
    async fn transfer(&self, file: &Upload, size: u64, url: Url, meter: &Meter) -> Result<()> {
        if !is_encrypted(&url) && !(is_local(&url) && is_local(&self.inner.endpoints.api)) {
            return Err(Error::InsecureAddress);
        }
        let before = meter.sent.load(Ordering::Relaxed);
        let mut attempt = 1;
        loop {
            meter.set(before);
            let sent = self.inner.http.put(url.clone()).header(CONTENT_TYPE, content_type(&file.filename));
            let sent = sent.header(CONTENT_LENGTH, size).timeout(patience(size)).body(file.body(size, meter).await?);
            let (status, retry) = match sent.send().await {
                Ok(answer) if answer.status().is_success() => return Ok(()),
                Ok(answer) => (Some(answer.status()), answer.status().is_server_error()),
                Err(e) if attempt == 3 => return Err(e.into()),
                Err(_) => (None, true),
            };
            if let Some(status) = status.filter(|_| !retry || attempt == 3) {
                let body = if status == StatusCode::PAYLOAD_TOO_LARGE { TOO_LARGE } else { "" };
                return Err(Error::from_response(status, body.as_bytes(), false));
            }
            tokio::time::sleep(super::backoff(attempt)).await;
            attempt += 1;
        }
    }
}

/// What the API itself answers for a file over the limit.
const TOO_LARGE: &str = r#"{"code":40005,"message":"Request entity too large"}"#;

pub(super) fn inline(files: &[Upload]) -> Vec<Uploaded> {
    files.iter().enumerate().map(|(i, file)| Uploaded::new(i, file, None)).collect()
}

pub(super) async fn with_files<'a>(
    payload: &impl Serialize,
    files: &'a [Upload],
    progress: Option<Progress>,
) -> Result<Form<'a>> {
    let json = serde_json::to_string(payload).map_err(|e| Error::decode("request", &e))?;
    let named = files.iter().enumerate().map(|(i, file)| (format!("files[{i}]"), file)).collect();
    Form::new(vec![("payload_json", json)], named, progress).await
}
