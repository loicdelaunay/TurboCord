//! The packs: what can be downloaded, and what is on the disk.
//!
//! A file keeps the name of its hash and stays compressed as it came. It is checked each
//! time it is read, so that a damaged disk cannot be mistaken for a bad translation.

use crate::Language;
use flate2::read::GzDecoder;
use reqwest::{Client, StatusCode, header::RANGE};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::{io::AsyncWriteExt, time::timeout};

/// Where Mozilla publishes its models.
const PUBLISHER: &str = "https://storage.googleapis.com/moz-fx-translations-data--303e-prod-translations-data";
/// Of the models.
pub const LICENCE: &str = "MPL-2.0";
/// Between two pieces of a file.
const PATIENCE: Duration = Duration::from_secs(30);

/// One file to download, compressed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct File {
    path: &'static str,
    pub size: u64,
    sha256: &'static str,
    unpacked: u64,
}

/// What translates in one direction.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Model {
    pub weights: File,
    pub source: File,
    pub target: File,
}

struct Pack {
    language: Language,
    to_english: Model,
    from_english: Model,
}

impl Pack {
    /// Each file once: both directions, or both ends of one, often share their vocabulary.
    fn files(&self) -> Vec<File> {
        let mut files: Vec<File> = Vec::new();
        for model in [&self.to_english, &self.from_english] {
            for file in [model.weights, model.source, model.target] {
                if !files.iter().any(|f| f.sha256 == file.sha256) {
                    files.push(file);
                }
            }
        }
        files
    }
}

/// Written by `scripts/packs.py`.
static PACKS: LazyLock<Vec<Pack>> = LazyLock::new(|| read_list(include_str!("../packs.tsv")));

fn read_list(list: &'static str) -> Vec<Pack> {
    let lines: Vec<Vec<&str>> = list.lines().map(|l| l.split('\t').collect()).collect();
    let mut codes: Vec<_> = lines.iter().map(|l| l[0]).collect();
    codes.dedup();
    let file = |language, direction, role| {
        let line = lines.iter().find(|l| l[..3] == [language, direction, role]).expect("a complete list");
        let number = |i: usize| line[i].parse().expect("a size");
        File { path: line[3], size: number(4), sha256: line[5], unpacked: number(6) }
    };
    let model = |language, direction| Model {
        weights: file(language, direction, "model"),
        source: file(language, direction, "source"),
        target: file(language, direction, "target"),
    };
    let pack =
        |code| Pack { language: Language::new(code), to_english: model(code, "from"), from_english: model(code, "to") };
    codes.into_iter().map(pack).collect()
}

fn pack(language: Language) -> Option<&'static Pack> {
    PACKS.iter().find(|p| p.language == language)
}

pub(crate) fn languages() -> impl Iterator<Item = Language> {
    PACKS.iter().map(|p| p.language)
}

/// The models to go through, one or two.
pub(crate) fn route(from: Language, to: Language) -> Vec<&'static Model> {
    let first = pack(from).map(|p| &p.to_english);
    let second = pack(to).map(|p| &p.from_english);
    first.into_iter().chain(second).collect()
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

/// What there is of a pack on the disk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Absent,
    /// The download stopped there, in bytes, and can go on.
    Begun(u64),
    Installed,
}

/// The folder of the packs.
#[derive(Clone)]
pub struct Packs {
    dir: Arc<Path>,
    publisher: Arc<str>,
}

impl Packs {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into().into(), publisher: PUBLISHER.into() }
    }

    fn whole(&self, file: &File) -> PathBuf {
        self.dir.join(format!("{}.gz", file.sha256))
    }

    fn part(&self, file: &File) -> PathBuf {
        self.dir.join(format!("{}.part", file.sha256))
    }

    fn has(&self, file: &File) -> bool {
        length(&self.whole(file)) == Some(file.size)
    }

    /// What a language weighs to download.
    pub fn size(language: Language) -> u64 {
        pack(language).map_or(0, |p| p.files().iter().map(|f| f.size).sum())
    }

    pub fn state(&self, language: Language) -> State {
        let Some(pack) = pack(language) else { return State::Installed };
        let files = pack.files();
        if files.iter().all(|f| self.has(f)) {
            return State::Installed;
        }
        match files.iter().map(|f| self.received(f)).sum() {
            0 => State::Absent,
            received => State::Begun(received),
        }
    }

    fn received(&self, file: &File) -> u64 {
        if self.has(file) { file.size } else { length(&self.part(file)).unwrap_or(0) }
    }

    pub fn has_language(&self, language: Language) -> bool {
        self.state(language) == State::Installed
    }

    /// What is missing to go from one language to the other.
    pub fn missing(&self, from: Language, to: Language) -> Vec<Language> {
        [from, to].into_iter().filter(|l| !self.has_language(*l)).collect()
    }

    /// Bytes taken on the disk.
    pub fn used(&self) -> u64 {
        let Ok(entries) = fs::read_dir(&self.dir) else { return 0 };
        entries.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
    }

    pub fn delete(&self, language: Language) -> io::Result<()> {
        for file in pack(language).map(Pack::files).unwrap_or_default() {
            for path in [self.whole(&file), self.part(&file)] {
                match fs::remove_file(path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Deletes what no pack of this version uses.
    pub fn tidy(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else { return };
        let known: Vec<_> = PACKS.iter().flat_map(Pack::files).flat_map(|f| [self.whole(&f), self.part(&f)]).collect();
        for path in entries.flatten().map(|e| e.path()).filter(|p| !known.contains(p)) {
            if let Err(e) = fs::remove_file(&path) {
                tracing::warn!("cannot delete an old language pack: {e}");
            }
        }
    }

    /// Downloads what is missing of a language; `progress` is told the bytes received, of
    /// [`Self::size`]. Stopped halfway, by an error or by dropping it, it goes on from there.
    pub async fn download(&self, http: &Client, language: Language, progress: impl FnMut(u64)) -> Result<(), Error> {
        let files = pack(language).map(Pack::files).unwrap_or_default();
        self.fetch_all(http, &files, progress).await
    }

    async fn fetch_all(&self, http: &Client, files: &[File], mut progress: impl FnMut(u64)) -> Result<(), Error> {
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
    pub(crate) fn read(&self, file: &File) -> Result<Vec<u8>, Error> {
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

    #[test]
    fn the_list_is_complete_and_only_leads_to_the_publisher() {
        let codes: Vec<_> = Language::all().map(Language::code).collect();
        for code in ["en", "fr", "de", "es", "it", "pt"] {
            assert!(codes.contains(&code), "{code}");
        }
        for file in PACKS.iter().flat_map(Pack::files) {
            assert!(file.path.starts_with("models/") && !file.path.contains(".."), "{}", file.path);
            assert_eq!(file.sha256.len(), 64);
            assert!((100 << 10..64 << 20).contains(&file.size) && file.unpacked < 64 << 20, "{file:?}");
        }
    }

    #[test]
    fn english_is_in_the_middle() {
        let l = |code| Language::from_code(code).unwrap();
        assert_eq!(route(l("fr"), l("en")), [&pack(l("fr")).unwrap().to_english]);
        assert_eq!(route(l("en"), l("fr")), [&pack(l("fr")).unwrap().from_english]);
        assert_eq!(route(l("fr"), l("de")), [&pack(l("fr")).unwrap().to_english, &pack(l("de")).unwrap().from_english]);
        assert_eq!(route(l("en"), l("en")), Vec::<&Model>::new());
    }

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
        let packs = Packs { publisher: address.into(), ..Packs::new(dir.path()) };
        let progress = AtomicU64::new(0);
        let http = Client::new();
        let run = || packs.fetch_all(&http, std::slice::from_ref(&file), |n| progress.store(n, Ordering::Relaxed));
        assert!(run().await.is_err());
        assert_eq!((packs.received(&file), packs.has(&file)), (3000, false));
        run().await.unwrap();
        assert_eq!(*asked.lock().unwrap(), ["", "bytes=3000-"]);
        assert_eq!(progress.load(Ordering::Relaxed), file.size);
        assert_eq!(packs.read(&file).unwrap(), content);
        assert_eq!(packs.used(), file.size);
        // It is in no list: an older version left it.
        packs.tidy();
        assert_eq!(packs.used(), 0);
    }

    #[tokio::test]
    async fn what_is_not_the_expected_file_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (file, mut packed) = sample(&[7; 5000]);
        *packed.last_mut().unwrap() ^= 1;
        // The same length, then more than expected.
        for _ in 0..2 {
            let (address, _) = serve(packed.clone(), usize::MAX).await;
            let packs = Packs { publisher: address.into(), ..Packs::new(dir.path()) };
            let got = packs.fetch_all(&Client::new(), std::slice::from_ref(&file), |_| ()).await;
            assert!(matches!(got, Err(Error::Damaged)), "{got:?}");
            assert_eq!(packs.used(), 0);
            packed.push(0);
        }
    }

    #[test]
    fn a_file_altered_on_the_disk_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (file, mut packed) = sample(&[7; 5000]);
        let packs = Packs::new(dir.path());
        packed[100] ^= 1;
        fs::write(packs.whole(&file), packed).unwrap();
        assert!(matches!(packs.read(&file), Err(Error::Damaged)));
        assert!(!packs.has(&file));
        // Larger than announced once unpacked.
        let (mut file, packed) = sample(&[7; 5000]);
        file.unpacked = 100;
        fs::write(packs.whole(&file), packed).unwrap();
        assert!(matches!(packs.read(&file), Err(Error::Damaged)));
    }
}
