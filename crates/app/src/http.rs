//! Downloads of pictures and files, on the network runtime of the core. No
//! token ever goes with them.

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
    pub fn new(runtime: Handle) -> Result<Self> {
        let http = reqwest::Client::builder().user_agent(turbocord_core::client::USER_AGENT).referer(false).build()?;
        Ok(Self { http, runtime })
    }

    async fn get(http: reqwest::Client, url: String) -> Result<reqwest::Response> {
        Ok(http.get(url).send().await?.error_for_status()?)
    }

    /// Saves a file, removing what was written if it does not arrive whole.
    pub async fn save(&self, url: String, to: &Path) -> Result<()> {
        let (http, to) = (self.http.clone(), to.to_owned());
        Aborting(self.runtime.spawn(async move {
            let mut response = Self::get(http, url).await?;
            let mut file = tokio::fs::File::create(&to).await?;
            let copy = async {
                while let Some(chunk) = response.chunk().await? {
                    file.write_all(&chunk).await?;
                }
                file.flush().await?;
                anyhow::Ok(())
            };
            let copied = copy.await;
            if copied.is_err() {
                let _ = tokio::fs::remove_file(&to).await;
            }
            copied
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
        let (http, url) = (self.http.clone(), request.uri().to_string());
        Box::pin(Aborting(self.runtime.spawn(async move {
            let mut response = Self::get(http, url).await?;
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                ensure!(body.len() + chunk.len() <= MAX_PICTURE, "picture over {MAX_PICTURE} bytes");
                body.extend_from_slice(&chunk);
            }
            Ok(Response::builder().status(200).body(AsyncBody::from(body))?)
        })))
    }
}
