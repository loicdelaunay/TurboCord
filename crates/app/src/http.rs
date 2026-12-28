//! Downloads of pictures and files, on the network runtime of the core. No
//! token ever goes with them.

use crate::cache::Cache;
use anyhow::{Context as _, Result, ensure};
use futures::future::BoxFuture;
use gpui_kit::http_client::{AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue};
use std::{
    path::Path,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::{io::AsyncWriteExt, runtime::Handle, task::JoinHandle};

const MAX_PICTURE: usize = 32 << 20;

#[derive(Clone)]
pub struct Downloads {
    http: reqwest::Client,
    runtime: Handle,
    /// Of pictures only.
    pub cache: Cache,
}

/// Stops the download when nobody waits for it any more.
struct Aborting<T>(JoinHandle<T>);

impl<T> Drop for Aborting<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl<T> Future for Aborting<Result<T>> {
    type Output = Result<T>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(cx).map(|r| r.context("download interrupted")?)
    }
}

impl Downloads {
    pub fn new(runtime: Handle, cache: Cache) -> Result<Self> {
        let http = reqwest::Client::builder().user_agent(turbocord_core::client::USER_AGENT).referer(false).build()?;
        Ok(Self { http, runtime, cache })
    }

    async fn get(http: reqwest::Client, url: String) -> Result<reqwest::Response> {
        Ok(http.get(url).send().await?.error_for_status()?)
    }

    /// Saves a file, removing what was written if it does not arrive whole.
    /// `progress` is told the bytes received and expected.
    pub async fn save(
        &self,
        url: String,
        to: &Path,
        mut progress: impl FnMut(u64, Option<u64>) + Send + 'static,
    ) -> Result<()> {
        let (http, to) = (self.http.clone(), to.to_owned());
        Aborting(self.runtime.spawn(async move {
            let mut response = Self::get(http, url).await?;
            let total = response.content_length();
            // Under another name until it is whole: giving up leaves nothing behind.
            let folder = to.parent().unwrap_or(Path::new("."));
            let mut partial = tempfile::Builder::new();
            // With the usual rights of a file of the user, not those of a secret.
            #[cfg(unix)]
            partial.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
            let partial = partial.prefix(".turbocord-").tempfile_in(folder)?;
            let mut file = tokio::fs::File::from_std(partial.reopen()?);
            let mut received = 0;
            progress(received, total);
            while let Some(chunk) = response.chunk().await? {
                file.write_all(&chunk).await?;
                received += chunk.len() as u64;
                progress(received, total);
            }
            file.flush().await?;
            partial.persist(&to)?;
            anyhow::Ok(())
        }))
        .await
    }
}

impl HttpClient for Downloads {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(&self, request: Request<AsyncBody>) -> BoxFuture<'static, Result<Response<AsyncBody>>> {
        let (http, url, cache) = (self.http.clone(), request.uri().to_string(), self.cache.clone());
        Box::pin(Aborting(self.runtime.spawn(async move {
            let (kept, asked) = (cache.clone(), url.clone());
            if let Some(body) = tokio::task::spawn_blocking(move || kept.read(&asked)).await? {
                return Ok(Response::builder().status(200).body(AsyncBody::from(body))?);
            }
            let asked = url.clone();
            let mut response = Self::get(http, url).await?;
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                ensure!(body.len() + chunk.len() <= MAX_PICTURE, "picture over {MAX_PICTURE} bytes");
                body.extend_from_slice(&chunk);
            }
            let copy = body.clone();
            tokio::task::spawn_blocking(move || cache.write(&asked, &copy));
            Ok(Response::builder().status(200).body(AsyncBody::from(body))?)
        })))
    }
}
