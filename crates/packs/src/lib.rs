//! Files that the application downloads when they are needed, such as the models of languages: each one
//! comes from where the program says, and is only used once its hash is the expected one.
//!
//! A file keeps the name of its hash and stays compressed as it came. It is checked each time it is read,
//! so that a damaged disk cannot be mistaken for a bad answer.

use flate2::read::GzDecoder;
pub use reqwest::Client;
use reqwest::{StatusCode, header::RANGE};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, time::timeout};

/// Between two pieces of a file.
const PATIENCE: Duration = Duration::from_secs(30);

/// One file to download, compressed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct File {
    /// After the address of its publisher.
    pub path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub unpacked: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("the server stopped answering")]
    Stalled,
    #[error("the server answered with status {0}")]
    Status(StatusCode),
    #[error("a file is not the expected one")]
    Damaged,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// What there is of some files on the disk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Absent,
    /// The download stopped there, in bytes, and can go on.
    Begun(u64),
    Installed,
}

/// A folder of such files, all from the same publisher.
#[derive(Clone)]
pub struct Store {
    dir: Arc<Path>,
    publisher: Arc<str>,
}

/// For a client that only goes where it was told to.
pub fn no_redirect() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::none()
}

/// What files weigh to download.
pub fn size(files: &[File]) -> u64 {
    files.iter().map(|f| f.size).sum()
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>, publisher: &str) -> Self {
        Self { dir: dir.into().into(), publisher: publisher.into() }
    }

    fn whole(&self, file: &File) -> PathBuf {
        self.dir.join(format!("{}.gz", file.sha256))
    }

    fn part(&self, file: &File) -> PathBuf {
        self.dir.join(format!("{}.part", file.sha256))
    }

    pub fn has(&self, file: &File) -> bool {
        length(&self.whole(file)) == Some(file.size)
    }

    fn received(&self, file: &File) -> u64 {
        if self.has(file) { file.size } else { length(&self.part(file)).unwrap_or(0) }
    }

    pub fn state(&self, files: &[File]) -> State {
        if files.iter().all(|f| self.has(f)) {
            return State::Installed;
        }
        match files.iter().map(|f| self.received(f)).sum() {
            0 => State::Absent,
            received => State::Begun(received),
        }
    }

    /// Bytes taken on the disk.
    pub fn used(&self) -> u64 {
        let Ok(entries) = fs::read_dir(&self.dir) else { return 0 };
        entries.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
    }

    pub fn delete(&self, files: &[File]) -> io::Result<()> {
        for path in files.iter().flat_map(|file| [self.whole(file), self.part(file)]) {
            match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }

    /// Deletes everything but these files: this version has no use for the others.
    pub fn tidy(&self, known: &[File]) {
        let Ok(entries) = fs::read_dir(&self.dir) else { return };
        let known: Vec<_> = known.iter().flat_map(|f| [self.whole(f), self.part(f)]).collect();
        for path in entries.flatten().map(|e| e.path()).filter(|p| !known.contains(p)) {
            if let Err(e) = fs::remove_file(&path) {
                tracing::warn!("cannot delete an old file: {e}");
            }
        }
    }

    /// Downloads what is missing of some files; `progress` is told the bytes received, of [`size`].
    /// Stopped halfway, by an error or by dropping it, it goes on from there.
    pub async fn download(&self, http: &Client, files: &[File], mut progress: impl FnMut(u64)) -> Result<(), Error> {
        fs::create_dir_all(&self.dir)?;
        let mut before = 0;
        for file in files {
            if !self.has(file) {
                self.fetch(http, file, |received| progress(before + received)).await?;
            }
            before += file.size;
            progress(before);
        }
        Ok(())
    }

    async fn fetch(&self, http: &Client, file: &File, mut progress: impl FnMut(u64)) -> Result<(), Error> {
        let part = self.part(file);
        let mut received = length(&part).filter(|l| *l <= file.size).unwrap_or(0);
        if received < file.size {
            let mut request = http.get(format!("{}/{}", self.publisher, file.path));
            if received > 0 {
                request = request.header(RANGE, format!("bytes={received}-"));
            }
            let mut response = timeout(PATIENCE, request.send()).await.map_err(|_| Error::Stalled)??;
            match response.status() {
                StatusCode::PARTIAL_CONTENT if received > 0 => {}
                // From the start, whatever was asked.
                StatusCode::OK => received = 0,
                status => return Err(Error::Status(status)),
            }
            let mut options = tokio::fs::OpenOptions::new();
            let options = options.create(true).write(true).append(received > 0).truncate(received == 0);
            let mut out = options.open(&part).await?;
            let end = loop {
                match timeout(PATIENCE, response.chunk()).await {
                    Ok(Ok(Some(piece))) => {
                        received += piece.len() as u64;
                        if received > file.size {
                            break Err(Error::Damaged);
                        }
                        out.write_all(&piece).await?;
                        progress(received);
                    }
                    Ok(Ok(None)) if received == file.size => break Ok(()),
                    Ok(Err(e)) => break Err(e.into()),
                    _ => break Err(Error::Stalled),
                }
            };
            // What came is worth keeping, even if the rest did not.
            out.sync_all().await?;
            drop(out);
            if matches!(end, Err(Error::Damaged)) {
                fs::remove_file(&part)?;
            }
            end?;
        }
        let (from, to, sha256) = (part, self.whole(file), file.sha256);
        let kept = tokio::task::spawn_blocking(move || {
            if hash(&fs::read(&from)?) != sha256 {
                fs::remove_file(&from)?;
                return Err(Error::Damaged);
            }
            Ok(fs::rename(from, to)?)
        });
        kept.await.map_err(io::Error::other)?
    }

    /// The content of a file, once checked.
    pub fn read(&self, file: &File) -> Result<Vec<u8>, Error> {
        let packed = fs::read(self.whole(file))?;
        if hash(&packed) != file.sha256 {
            // Out of the way, to be offered again.
            fs::remove_file(self.whole(file))?;
            return Err(Error::Damaged);
        }
        let mut content = Vec::with_capacity(file.unpacked as usize);
        GzDecoder::new(&*packed).take(file.unpacked + 1).read_to_end(&mut content)?;
        if content.len() as u64 == file.unpacked { Ok(content) } else { Err(Error::Damaged) }
    }
}

fn length(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|m| m.len())
}

fn hash(content: &[u8]) -> String {
    Sha256::digest(content).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::{
        io::Write,
        sync::{
            Mutex,
            atomic::{AtomicU64, Ordering},
        },
    };
    use tokio::{io::AsyncReadExt, net::TcpListener};

    /// Serves one file, `cut` bytes at most per answer, and notes the ranges asked.
    async fn serve(content: Vec<u8>, cut: usize) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let seen = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = vec![0; 4096];
                let read = socket.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..read]).to_lowercase();
                let range = request.lines().find_map(|l| l.strip_prefix("range: ")).unwrap_or_default().to_owned();
                let start = range.trim_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0);
                seen.lock().unwrap().push(range);
                let rest = &content[start..];
                let status = if start == 0 { "200 OK" } else { "206 Partial Content" };
                let head = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", rest.len());
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&rest[..rest.len().min(cut)]).await;
            }
        });
        (address, asked)
    }

    fn sample(content: &[u8]) -> (File, Vec<u8>) {
        let mut packed = GzEncoder::new(Vec::new(), Compression::none());
        packed.write_all(content).unwrap();
        let packed = packed.finish().unwrap();
        let file = File {
            path: "models/x.gz",
            size: packed.len() as u64,
            sha256: hash(&packed).leak(),
            unpacked: content.len() as u64,
        };
        (file, packed)
    }

    #[tokio::test]
    async fn an_interrupted_download_goes_on_where_it_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let content = vec![7; 5000];
        let (file, packed) = sample(&content);
        let (address, asked) = serve(packed, 3000).await;
        let store = Store::new(dir.path(), &address);
        let progress = AtomicU64::new(0);
        let http = Client::new();
        let run = || store.download(&http, std::slice::from_ref(&file), |n| progress.store(n, Ordering::Relaxed));
        assert!(run().await.is_err());
        assert_eq!((store.received(&file), store.has(&file)), (3000, false));
        run().await.unwrap();
        assert_eq!(*asked.lock().unwrap(), ["", "bytes=3000-"]);
        assert_eq!(progress.load(Ordering::Relaxed), file.size);
        assert_eq!(store.read(&file).unwrap(), content);
        assert_eq!(store.used(), file.size);
        // It is in no list: an older version left it.
        store.tidy(&[]);
        assert_eq!(store.used(), 0);
    }

    #[tokio::test]
    async fn what_is_not_the_expected_file_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (file, mut packed) = sample(&[7; 5000]);
        *packed.last_mut().unwrap() ^= 1;
        // The same length, then more than expected.
        for _ in 0..2 {
            let (address, _) = serve(packed.clone(), usize::MAX).await;
            let store = Store::new(dir.path(), &address);
            let got = store.download(&Client::new(), std::slice::from_ref(&file), |_| ()).await;
            assert!(matches!(got, Err(Error::Damaged)), "{got:?}");
            assert_eq!(store.used(), 0);
            packed.push(0);
        }
    }

    #[test]
    fn a_file_altered_on_the_disk_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (file, mut packed) = sample(&[7; 5000]);
        let store = Store::new(dir.path(), "");
        packed[100] ^= 1;
        fs::write(store.whole(&file), packed).unwrap();
        assert!(matches!(store.read(&file), Err(Error::Damaged)));
        assert!(!store.has(&file));
        // Larger than announced once unpacked.
        let (mut file, packed) = sample(&[7; 5000]);
        file.unpacked = 100;
        fs::write(store.whole(&file), packed).unwrap();
        assert!(matches!(store.read(&file), Err(Error::Damaged)));
    }
}
