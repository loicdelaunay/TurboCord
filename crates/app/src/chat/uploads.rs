//! Files waiting to be sent with the next message.

use crate::{
    format,
    i18n::{Lang, lighten as l},
};
use gpui_kit::{Image, ImageFormat};
use std::{
    io::Write,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tempfile::{NamedTempFile, TempPath};
use turbocord_core::client::{Upload, UploadSource};
use turbocord_shrink::{self as shrink, Control, Done, Kind};
use turbocord_ui::{composer::Upload as Card, media::Source};

pub struct Pending {
    /// It keeps it wherever it goes.
    pub id: u64,
    pub upload: Upload,
    size: u64,
    preview: Option<Source>,
    /// A pasted picture, on the disk for its preview only, or a lighter file.
    file: Option<TempPath>,
    work: Option<Work>,
    /// What it was before it was made lighter.
    original: Option<Original>,
}

struct Original {
    source: UploadSource,
    extension: String,
    size: u64,
    preview: Option<Source>,
    _file: Option<TempPath>,
}

/// Being made lighter, until this goes away.
struct Work(Control);

impl Drop for Work {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// A new one each time.
fn number() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

/// How servers know that a file is hidden until asked for.
const SPOILER: &str = "SPOILER_";

/// What a message may hold at most.
pub const MAX_FILES: usize = 10;

fn is_picture(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    matches!(extension.as_deref(), Some("png" | "jpg" | "jpeg" | "gif" | "webp"))
}

impl Pending {
    /// `None` for a folder or for what cannot be read.
    pub fn file(path: &Path) -> Option<Self> {
        let info = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        let upload = Upload::file(path)?;
        let preview = is_picture(&upload.filename).then(|| Source::File(Arc::from(path)));
        Some(Self::new(upload, info.len(), preview, None))
    }

    /// Gives the picture back when it first has to become one that everybody can see.
    pub fn pasted(image: Image) -> Result<Self, Image> {
        let extension = match image.format {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Webp => "webp",
            ImageFormat::Gif => "gif",
            _ => return Err(image),
        };
        Ok(Self::picture(image.bytes, extension))
    }

    /// `extension` without its dot.
    pub fn picture(bytes: Vec<u8>, extension: &str) -> Self {
        let file = tempfile::Builder::new().suffix(&format!(".{extension}")).tempfile().ok();
        let file = file.and_then(|mut f| f.write_all(&bytes).ok().map(|()| f));
        let size = bytes.len() as u64;
        let source = UploadSource::Memory(bytes.into());
        let upload = Upload { source, filename: format!("image.{extension}"), description: None, voice: None };
        let file = file.map(NamedTempFile::into_temp_path);
        let preview = file.as_ref().map(|f| Source::File(Arc::from(f.as_ref())));
        Self::new(upload, size, preview, file)
    }

    /// A message too long to be one.
    pub fn text(text: &str) -> Self {
        let bytes = text.as_bytes().to_vec();
        let size = bytes.len() as u64;
        let source = UploadSource::Memory(bytes.into());
        let upload = Upload { source, filename: "message.txt".into(), description: None, voice: None };
        Self::new(upload, size, None, None)
    }

    fn new(upload: Upload, size: u64, preview: Option<Source>, file: Option<TempPath>) -> Self {
        Self { id: number(), upload, size, preview, file, work: None, original: None }
    }

    // ---- Made lighter ----

    /// What it is, for those that can be made lighter.
    pub fn kind(&self) -> Option<Kind> {
        let kind = turbocord_shrink::kind(&self.upload.filename)?;
        // Only pictures are read from the memory.
        (kind == Kind::Picture || matches!(self.source(), UploadSource::File(_))).then_some(kind)
    }

    /// As it was given, whatever was done to it since.
    fn source(&self) -> &UploadSource {
        self.original.as_ref().map_or(&self.upload.source, |original| &original.source)
    }

    #[cfg(test)]
    pub fn size(&self) -> u64 {
        self.size
    }

    /// What it weighed when it was given.
    pub fn whole_size(&self) -> u64 {
        self.original.as_ref().map_or(self.size, |original| original.size)
    }

    pub fn is_lighter(&self) -> bool {
        self.original.is_some()
    }

    pub fn is_working(&self) -> bool {
        self.work.is_some()
    }

    /// Something begins to make it lighter, from what it was at first. What was going on stops.
    pub fn begin(&mut self) -> Option<(shrink::Source, Kind, Control)> {
        let kind = self.kind()?;
        let source = match self.source() {
            UploadSource::File(path) => shrink::Source::File(path.clone()),
            UploadSource::Memory(bytes) => shrink::Source::Memory(Arc::from(&bytes[..])),
        };
        let control = Control::default();
        self.work = Some(Work(control.clone()));
        Some((source, kind, control))
    }

    /// Whether that work is still the one it waits for.
    pub fn waits_for(&self, control: &Control) -> bool {
        self.work.as_ref().is_some_and(|work| work.0.is(control))
    }

    pub fn give_up(&mut self) {
        self.work = None;
    }

    pub fn become_lighter(&mut self, done: Done) {
        self.work = None;
        self.restore();
        let (stem, extension) = match self.upload.filename.rsplit_once('.') {
            Some((stem, extension)) => (stem.to_owned(), extension.to_owned()),
            None => (self.upload.filename.clone(), String::new()),
        };
        self.upload.filename = format!("{stem}.{}", done.extension);
        let picture = is_picture(&self.upload.filename);
        let path: &Path = &done.file;
        let preview = picture.then(|| Source::File(Arc::from(path)));
        let source = std::mem::replace(&mut self.upload.source, UploadSource::File(path.to_owned()));
        self.original = Some(Original {
            source,
            extension,
            size: std::mem::replace(&mut self.size, done.size),
            preview: std::mem::replace(&mut self.preview, preview),
            _file: self.file.replace(done.file),
        });
    }

    /// As it was given.
    pub fn restore(&mut self) {
        let Some(original) = self.original.take() else { return };
        let stem = self.upload.filename.rsplit_once('.').map_or(self.upload.filename.as_str(), |(stem, _)| stem);
        self.upload.filename = format!("{stem}.{}", original.extension);
        (self.upload.source, self.size) = (original.source, original.size);
        (self.preview, self.file) = (original.preview, original._file);
    }

    /// It leaves. A lighter file stays on the disk until it has: the next start of the application removes it.
    pub fn into_upload(self) -> Upload {
        if self.original.is_some()
            && let Some(Err(e)) = self.file.map(TempPath::keep)
        {
            tracing::warn!("a lighter file may go away too early: {e}");
        }
        self.upload
    }

    pub fn is_spoiler(&self) -> bool {
        self.upload.filename.starts_with(SPOILER)
    }

    pub fn toggle_spoiler(&mut self) {
        let name = self.name().to_owned();
        self.rename(&name, !self.is_spoiler());
    }

    /// Without what marks it as a spoiler.
    pub fn name(&self) -> &str {
        self.upload.filename.strip_prefix(SPOILER).unwrap_or(&self.upload.filename)
    }

    pub fn rename(&mut self, name: &str, spoiler: bool) {
        // Only a name, never a path, and never nothing.
        let name = name.rsplit(['/', '\\']).next().map(str::trim).filter(|n| !n.is_empty());
        let name = name.unwrap_or(self.name()).to_owned();
        self.upload.filename = if spoiler { format!("{SPOILER}{name}") } else { name };
    }

    pub fn is_too_big(&self, limit: Option<u64>) -> bool {
        limit.is_some_and(|limit| self.size > limit)
    }

    pub fn card(&self, limit: Option<u64>, lang: Lang) -> Card {
        let failed = self.is_too_big(limit);
        Card {
            name: self.name().to_owned().into(),
            detail: match &self.work {
                Some(work) => l::working(lang, (work.0.progress() * 100.0) as u32).into(),
                None if failed => l::too_big(lang, format::bytes(lang, self.size)).into(),
                None if self.is_lighter() => {
                    l::lighter(lang, format::bytes(lang, self.size), format::bytes(lang, self.whole_size())).into()
                }
                None => format::bytes(lang, self.size).into(),
            },
            preview: self.preview.clone(),
            progress: self.work.as_ref().map(|work| work.0.progress()),
            failed: failed && self.work.is_none(),
            spoiler: self.is_spoiler(),
            heavy: self.kind().is_some() && self.work.is_none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_pasted_pictures() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Pending::file(dir.path()).is_none(), "a folder");
        assert!(Pending::file(&dir.path().join("missing")).is_none());
        let path = dir.path().join("Photo.PNG");
        std::fs::write(&path, [0; 2048]).unwrap();
        let file = Pending::file(&path).unwrap();
        assert!(file.preview.is_some());
        assert!(file.is_too_big(Some(2047)) && !file.is_too_big(Some(2048)) && !file.is_too_big(None));
        assert_eq!(file.card(Some(10), Lang::English).detail, "Too large, 2 KB");
        assert_eq!(file.card(None, Lang::English).detail, "2 KB");

        let pasted = Pending::pasted(Image { format: ImageFormat::Png, bytes: vec![1, 2, 3], id: 1 }).ok().unwrap();
        assert_eq!((pasted.upload.filename.as_str(), pasted.size), ("image.png", 3));
        let Some(Source::File(preview)) = pasted.preview.clone() else { panic!("no preview") };
        assert!(preview.exists());
        drop(pasted);
        assert!(!preview.exists(), "nothing stays on the disk");
    }

    #[test]
    fn names_and_spoilers() {
        let mut file = Pending::text("é");
        assert_eq!((file.name(), file.size, file.is_spoiler()), ("message.txt", 2, false));
        file.toggle_spoiler();
        assert_eq!((file.upload.filename.as_str(), file.name()), ("SPOILER_message.txt", "message.txt"));
        file.rename("../a b.txt", true);
        assert_eq!(file.upload.filename, "SPOILER_a b.txt");
        file.rename(" ", false);
        assert_eq!(file.upload.filename, "a b.txt", "a name is needed");
    }
}
