use crate::manifest::Signed;
use crate::{Asset, Error, Kind, Manifest, PublicKey, Repo, Result};
use reqwest::header::{ACCEPT_ENCODING, CONTENT_RANGE, ETAG, IF_NONE_MATCH, RANGE};
use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const MAX_MANIFEST: usize = 256 << 10;
/// A post-quantum signature is about 10 KB.
const MAX_SIGNATURE: usize = 16 << 10;
const MAX_KEY: usize = 1 << 10;
/// No release of the app comes close; a signed mistake must not fill the disk.
const MAX_ASSET: u64 = 512 << 20;
/// For a whole small file, and between two pieces of a big one.
const TIMEOUT: Duration = Duration::from_secs(30);
const ATTEMPTS: u32 = 3;

/// Reads releases from GitHub's ordinary download addresses, not from its API,
/// which allows 60 requests an hour. Unchanged files cost a 304.
#[derive(Clone)]
pub struct Fetcher {
    http: Client,
    cache: PathBuf,
    github: String,
    raw: String,
    retry_delay: Duration,
}

/// A small file as last seen, to ask the server only whether it changed.
#[derive(Serialize, Deserialize)]
struct Cached<T> {
    etag: String,
    content: T,
}

pub(crate) struct Body {
    pub bytes: Vec<u8>,
    pub etag: Option<String>,
}

/// A manifest that has not been verified yet.
pub(crate) struct Fetched {
    pub signed: Signed,
    /// `None` when it came from the cache.
    etag: Option<String>,
}

impl Fetcher {
    /// `http` is the app's client; `cache` a folder that can be deleted any time.
    pub fn new(http: Client, cache: PathBuf) -> Self {
        Self {
            http,
            cache,
            github: "https://github.com".into(),
            raw: "https://raw.githubusercontent.com".into(),
            retry_delay: Duration::from_secs(2),
        }
    }

    #[cfg(test)]
    pub(crate) fn at(server: &str, cache: PathBuf) -> Self {
        let mut fetcher = Self::new(Client::new(), cache);
        (fetcher.github, fetcher.raw) = (server.into(), server.into());
        fetcher.retry_delay = Duration::from_millis(1);
        fetcher
    }

    fn latest(&self, repo: &Repo, file: &str) -> String {
        format!("{}/{}/{}/releases/latest/download/{file}", self.github, repo.owner(), repo.name())
    }

    /// The latest manifest of `repo`, signed by one of `keys`.
    pub(crate) async fn manifest(
        &self,
        repo: &Repo,
        keys: &[PublicKey],
        kind: Kind,
        id: Option<&str>,
    ) -> Result<(Manifest, Signed)> {
        let fetched = self.signed(repo).await?;
        let manifest = fetched.signed.open(keys, kind, id)?;
        self.remember(repo, &fetched);
        Ok((manifest, fetched.signed))
    }

    pub(crate) async fn signed(&self, repo: &Repo) -> Result<Fetched> {
        let url = self.latest(repo, &repo.file("json"));
        let cached: Option<Cached<Signed>> = self.read_cache(repo, "json");
        let etag = cached.as_ref().map(|c| c.etag.as_str());
        match (self.get(&url, etag, MAX_MANIFEST).await?, cached) {
            (Some(body), _) => {
                let signature = self.get(&format!("{url}.minisig"), None, MAX_SIGNATURE).await?;
                let signature = text(signature.ok_or(Error::Status(304))?.bytes)?;
                Ok(Fetched {
                    signed: Signed { manifest: text(body.bytes)?, signature },
                    etag: Some(body.etag.unwrap_or_default()),
                })
            }
            (None, Some(cached)) => Ok(Fetched { signed: cached.content, etag: None }),
            (None, None) => Err(Error::Status(304)),
        }
    }

    /// Keeps a verified manifest, so that the next check can cost a 304. Never
    /// called before verification: a wrong pair would otherwise stay.
    pub(crate) fn remember(&self, repo: &Repo, fetched: &Fetched) {
        if let Some(etag) = &fetched.etag {
            self.write_cache(repo, "json", etag, &fetched.signed);
        }
    }

    /// The key a repository claims to sign with.
    pub(crate) async fn public_key(&self, repo: &Repo) -> Result<PublicKey> {
        let body = self.get(&self.latest(repo, &repo.file("pub")), None, MAX_KEY).await?;
        PublicKey::parse(&text(body.ok_or(Error::NotFound)?.bytes)?)
    }

    /// A file of the default branch of a repository, through the cache.
    pub(crate) async fn raw_file(&self, repo: &Repo, path: &str, max: usize) -> Result<String> {
        let url = format!("{}/{}/{}/HEAD/{path}", self.raw, repo.owner(), repo.name());
        let name = path.replace('/', "-");
        let cached: Option<Cached<String>> = self.read_cache(repo, &name);
        match self.get(&url, cached.as_ref().map(|c| c.etag.as_str()), max).await? {
            Some(body) => {
                let content = text(body.bytes)?;
                self.write_cache(repo, &name, &body.etag.unwrap_or_default(), &content);
                Ok(content)
            }
            None => cached.map(|c| c.content).ok_or(Error::Status(304)),
        }
    }

    /// `None` when the file still has this `etag`.
    async fn get(&self, url: &str, etag: Option<&str>, max: usize) -> Result<Option<Body>> {
        let mut request = self.http.get(url).timeout(TIMEOUT);
        if let Some(etag) = etag.filter(|etag| !etag.is_empty()) {
            request = request.header(IF_NONE_MATCH, etag);
        }
        let mut response = request.send().await?;
        match response.status() {
            StatusCode::NOT_MODIFIED => return Ok(None),
            status => check(status)?,
        }
        let etag = response.headers().get(ETAG).and_then(|v| v.to_str().ok()).map(Into::into);
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if bytes.len() + chunk.len() > max {
                return Err(Error::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Some(Body { bytes, etag }))
    }

    /// Release files only come from GitHub, whatever a manifest says.
    fn asset_url<'a>(&self, asset: &'a Asset) -> Result<&'a str> {
        let path = asset.url.strip_prefix(&self.github).filter(|path| path.starts_with('/'));
        match path {
            Some(path) if path.contains("/releases/download/") => Ok(&asset.url),
            _ => Err(Error::Manifest("a file is not in a GitHub release".into())),
        }
    }

    /// Downloads a small asset in memory and checks it.
    pub(crate) async fn asset_bytes(&self, asset: &Asset, max: usize) -> Result<Vec<u8>> {
        if asset.size > max as u64 {
            return Err(Error::TooLarge);
        }
        let body = self.get(self.asset_url(asset)?, None, asset.size as usize).await?;
        let bytes = body.ok_or(Error::Status(304))?.bytes;
        if bytes.len() as u64 != asset.size {
            return Err(Error::Truncated);
        }
        if !asset.sha256.eq_ignore_ascii_case(&hex(&Sha256::digest(&bytes))) {
            return Err(Error::Checksum);
        }
        Ok(bytes)
    }

    /// Downloads a big asset to `to`, continuing where an earlier attempt, even by
    /// another run of the app, stopped. The file only appears once complete and
    /// checked. `progress` gets the bytes received so far.
    pub(crate) async fn asset_file(&self, asset: &Asset, to: &Path, mut progress: impl FnMut(u64)) -> Result<()> {
        let url = self.asset_url(asset)?;
        if asset.size > MAX_ASSET {
            return Err(Error::TooLarge);
        }
        // Named after its content, so that a newer version never continues this one.
        let mut part = OsString::from(to);
        part.push(format!(".{}.part", &asset.sha256[..16]));
        let part = PathBuf::from(part);

        let mut attempt = 0;
        loop {
            attempt += 1;
            let error = match self.transfer(url, asset.size, &part, &mut progress).await {
                Ok(resumed) => {
                    let (path, expected) = (part.clone(), asset.clone());
                    let valid = tokio::task::spawn_blocking(move || matches(&path, &expected));
                    if valid.await.map_err(io::Error::other)?? {
                        return Ok(tokio::fs::rename(&part, to).await?);
                    }
                    tokio::fs::remove_file(&part).await?;
                    // Pieces of different files can only come from a resumption;
                    // otherwise the file itself is wrong and will stay so.
                    if !resumed {
                        return Err(Error::Checksum);
                    }
                    Error::Checksum
                }
                Err(error) => error,
            };
            let temporary = match &error {
                Error::Http(_) | Error::Stalled | Error::Truncated | Error::Checksum => true,
                Error::Status(status) => *status >= 500,
                _ => false,
            };
            if !temporary || attempt == ATTEMPTS {
                return Err(error);
            }
            tracing::debug!(%error, attempt, "download interrupted, trying again");
            tokio::time::sleep(self.retry_delay * attempt).await;
        }
    }

    /// Completes `part`, and says whether it had been started before.
    async fn transfer(&self, url: &str, size: u64, part: &Path, progress: &mut impl FnMut(u64)) -> Result<bool> {
        let have = tokio::fs::metadata(part).await.map_or(0, |m| m.len());
        if have == size && size > 0 {
            return Ok(true);
        }
        // Compression would make byte ranges meaningless.
        let mut request = self.http.get(url).header(ACCEPT_ENCODING, "identity");
        if have > 0 && have < size {
            request = request.header(RANGE, format!("bytes={have}-"));
        }
        let mut response = stall(request.send()).await??;
        if response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
            tokio::fs::remove_file(part).await?;
            return Err(Error::Truncated);
        }
        check(response.status())?;
        let resumed = continues_at(&response, have);
        let mut written = if resumed { have } else { 0 };
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(part)
            .await?;
        progress(written);
        while let Some(chunk) = stall(response.chunk()).await?? {
            written += chunk.len() as u64;
            if written > size {
                drop(file);
                tokio::fs::remove_file(part).await?;
                return Err(Error::TooLarge);
            }
            file.write_all(&chunk).await?;
            progress(written);
        }
        file.sync_all().await?;
        if written < size { Err(Error::Truncated) } else { Ok(resumed) }
    }

    fn cache_file(&self, repo: &Repo, name: &str) -> PathBuf {
        // `Repo` only contains characters that are safe in a file name.
        let repo = repo.to_string().to_lowercase().replace(['/', '#'], "+");
        self.cache.join(format!("{repo}+{name}"))
    }

    fn read_cache<T: serde::de::DeserializeOwned>(&self, repo: &Repo, name: &str) -> Option<Cached<T>> {
        serde_json::from_slice(&std::fs::read(self.cache_file(repo, name)).ok()?).ok()
    }

    fn write_cache<T: Serialize>(&self, repo: &Repo, name: &str, etag: &str, content: &T) {
        let write = || {
            let bytes = serde_json::to_vec(&Cached { etag: etag.into(), content })?;
            std::fs::create_dir_all(&self.cache)?;
            write_atomic(&self.cache_file(repo, name), &bytes)
        };
        // Without a cache the next check is only a little slower.
        if let Err(error) = write() {
            tracing::warn!(%error, "cannot write the update cache");
        }
    }
}

fn check(status: StatusCode) -> Result<()> {
    match status {
        status if status.is_success() => Ok(()),
        StatusCode::NOT_FOUND => Err(Error::NotFound),
        status => Err(Error::Status(status.as_u16())),
    }
}

fn continues_at(response: &Response, have: u64) -> bool {
    let range = response.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok());
    have > 0
        && response.status() == StatusCode::PARTIAL_CONTENT
        && range.is_some_and(|range| range.starts_with(&format!("bytes {have}-")))
}

async fn stall<T>(future: impl Future<Output = T>) -> Result<T> {
    tokio::time::timeout(TIMEOUT, future).await.map_err(|_| Error::Stalled)
}

fn text(bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes).map_err(|_| Error::Manifest("not text".into()))
}

/// Whether a file has the size and hash of `asset`.
pub(crate) fn matches(path: &Path, asset: &Asset) -> io::Result<bool> {
    let mut file = std::fs::File::open(path)?;
    if file.metadata()?.len() != asset.size {
        return Ok(false);
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 << 10];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(asset.sha256.eq_ignore_ascii_case(&hex(&hasher.finalize()))),
            n => hasher.update(&buffer[..n]),
        }
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// Replaces a file in one step: a crash leaves the old content or the new one.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
