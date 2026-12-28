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

    pub fn pasted(image: Image) -> Option<Self> {
        let extension = match image.format {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Webp => "webp",
            ImageFormat::Gif => "gif",
            _ => return None,
        };
        let file = tempfile::Builder::new().suffix(&format!(".{extension}")).tempfile().ok();
        let file = file.and_then(|mut f| f.write_all(&image.bytes).ok().map(|()| f));
        let mut upload = Upload::file(format!("image.{extension}"))?;
        let size = image.bytes.len() as u64;
        upload.source = turbocord_core::client::UploadSource::Memory(image.bytes.into());
        let preview = file.as_ref().map(|f| Source::File(Arc::from(f.path())));
        Some(Self { upload, size, preview, _file: file })
    }

    pub fn is_too_big(&self, limit: Option<u64>) -> bool {
        limit.is_some_and(|limit| self.size > limit)
    }

    pub fn card(&self, limit: Option<u64>, lang: Lang) -> Card {
        let failed = self.is_too_big(limit);
        Card {
            name: self.upload.filename.clone().into(),
            detail: if failed { t::TOO_BIG.get(lang).into() } else { format::bytes(lang, self.size).into() },
            preview: self.preview.clone(),
            progress: None,
            failed,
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

        let pasted = Pending::pasted(Image { format: ImageFormat::Png, bytes: vec![1, 2, 3], id: 1 }).unwrap();
        assert_eq!((pasted.upload.filename.as_str(), pasted.size), ("image.png", 3));
        let Some(Source::File(preview)) = pasted.preview.clone() else { panic!("no preview") };
        assert!(preview.exists());
        drop(pasted);
        assert!(!preview.exists(), "nothing stays on the disk");
    }
}
