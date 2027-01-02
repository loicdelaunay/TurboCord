//! Files waiting to be sent with the next message.

use crate::{
    format,
    i18n::{Lang, chat as t},
};
use gpui_kit::{Image, ImageFormat};
use std::{io::Write, path::Path, sync::Arc};
use tempfile::NamedTempFile;
use turbocord_core::client::Upload;
use turbocord_ui::{composer::Upload as Card, media::Source};

pub struct Pending {
    pub upload: Upload,
    size: u64,
    preview: Option<Source>,
    /// A pasted picture, on the disk for its preview only.
    _file: Option<NamedTempFile>,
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
        Some(Self { upload, size: info.len(), preview, _file: None })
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
        let source = turbocord_core::client::UploadSource::Memory(bytes.into());
        let upload = Upload { source, filename: format!("image.{extension}"), description: None, voice: None };
        let preview = file.as_ref().map(|f| Source::File(Arc::from(f.path())));
        Self { upload, size, preview, _file: file }
    }

    /// A message too long to be one.
    pub fn text(text: &str) -> Self {
        let bytes = text.as_bytes().to_vec();
        let size = bytes.len() as u64;
        let source = turbocord_core::client::UploadSource::Memory(bytes.into());
        let upload = Upload { source, filename: "message.txt".into(), description: None, voice: None };
        Self { upload, size, preview: None, _file: None }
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
            detail: if failed { t::TOO_BIG.get(lang).into() } else { format::bytes(lang, self.size).into() },
            preview: self.preview.clone(),
            progress: None,
            failed,
            spoiler: self.is_spoiler(),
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
        assert_eq!(file.card(Some(10), Lang::English).detail, t::TOO_BIG.en);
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
