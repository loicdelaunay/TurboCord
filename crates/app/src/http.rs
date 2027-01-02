//! Downloads of pictures and files, on the network runtime of the core. No
//! token ever goes with them.

use crate::{cache::Cache, net::Fetcher};
use anyhow::{Context as _, Result, bail, ensure};
use futures::future::BoxFuture;
use gpui_kit::http_client::{AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue};
use std::{
    fs::File,
    io::ErrorKind,
    path::{Path, PathBuf},
    pin::Pin,
    task::{Context, Poll},
};
use tempfile::NamedTempFile;
use tokio::{io::AsyncWriteExt, runtime::Handle, task::JoinHandle};
use turbocord_core::Core;

const MAX_PICTURE: usize = 32 << 20;

#[derive(Clone)]
pub struct Downloads {
    http: Fetcher,
    runtime: Handle,
    /// Of pictures only.
    pub cache: Cache,
}

/// Stops the download when nobody waits for it any more.
pub struct Aborting<T>(pub JoinHandle<T>);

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
    pub fn new(core: &Core, cache: Cache) -> Result<Self> {
        let weak = core.downgrade();
        // A stand-in for the GIF providers, as in the core.
        let stand_in = std::env::var("TURBOCORD_DEV_GIFS").ok().filter(|_| cfg!(debug_assertions));
        let stand_in = stand_in.and_then(|url| Some(url::Url::parse(&url).ok()?.origin()));
        let http = Fetcher::new(move |url| {
            let origin = url.origin();
            let own = |core: Core| {
                core.read(|s| {
                    let mut all = s.instances.iter().map(|i| &i.config.endpoints);
                    all.any(|e| e.api.origin() == origin || e.cdn.origin() == origin)
                })
            };
            stand_in.as_ref() == Some(&origin) || weak.upgrade().is_some_and(own)
        })?;
        Ok(Self { http, runtime: core.runtime().clone(), cache })
    }

    /// The whole of a small file. One that is over `most` is refused.
    pub async fn bytes(&self, url: String, most: u64) -> Result<Vec<u8>> {
        let http = self.http.clone();
        Aborting(self.runtime.spawn(async move {
            let mut response = http.get(&url).await?;
            let mut all = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                anyhow::ensure!((all.len() + chunk.len()) as u64 <= most, "this file is too large");
                all.extend_from_slice(&chunk);
            }
            Ok(all)
        }))
        .await
    }

    /// Saves a file, removing what was written if it does not arrive whole. Without
    /// `replace`, it takes another name when there is already a file: the answer is where
    /// it went. `progress` is told the bytes received and expected.
    pub async fn save(
        &self,
        url: String,
        to: &Path,
        replace: bool,
        mut progress: impl FnMut(u64, Option<u64>) + Send + 'static,
    ) -> Result<PathBuf> {
        let (http, to) = (self.http.clone(), to.to_owned());
        Aborting(self.runtime.spawn(async move {
            let mut response = http.get(&url).await?;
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
            if replace {
                partial.persist(&to)?;
                return Ok(to);
            }
            put(partial, &to)
        }))
        .await
    }
}

/// Gives a file its name, or the next one that is free.
fn put(file: NamedTempFile, to: &Path) -> Result<PathBuf> {
    let stem = to.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let extension = to.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let others = (1..1000).map(|i| to.with_file_name(format!("{stem} ({i}){extension}")));
    for path in std::iter::once(to.to_owned()).chain(others) {
        // Takes the name first: many removable and network disks have no way to rename a
        // file only where there is none.
        match File::create_new(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
        if let Err(e) = file.persist(&path) {
            _ = std::fs::remove_file(&path);
            return Err(e.error.into());
        }
        return Ok(path);
    }
    bail!("too many files of this name")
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
            let mut response = http.get(&url).await?;
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                ensure!(body.len() + chunk.len() <= MAX_PICTURE, "picture over {MAX_PICTURE} bytes");
                body.extend_from_slice(&chunk);
            }
            let copy = body.clone();
            tokio::task::spawn_blocking(move || cache.write(&url, &copy));
            Ok(Response::builder().status(200).body(AsyncBody::from(body))?)
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_overwritten_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cat.png");
        let put = |text: &str| {
            let file = NamedTempFile::new_in(dir.path()).unwrap();
            std::fs::write(file.path(), text).unwrap();
            put(file, &path).unwrap()
        };
        assert_eq!(put("a"), path);
        assert_eq!(put("b"), dir.path().join("cat (1).png"));
        assert_eq!(put("c"), dir.path().join("cat (2).png"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a");
    }
}
