//! Makes what is attached to a message lighter, on this computer: pictures, sounds and videos, each in a format
//! that everybody can see or hear. What a file says of its owner or of where it was made does not follow.
//!
//! Everything here blocks: it belongs to a thread of its own.

mod picture;
mod sound;
mod video;

pub use video::is_available as has_videos;

use std::{
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
};
use tempfile::{NamedTempFile, TempPath};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    /// One that moves, too.
    Picture,
    Sound,
    Video,
}

/// By its name: what is inside is only known once it is read.
pub fn kind(name: &str) -> Option<Kind> {
    let (_, extension) = name.rsplit_once('.')?;
    Some(match extension.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "jfif" | "webp" | "gif" | "bmp" | "tif" | "tiff" => Kind::Picture,
        "wav" | "flac" | "mp3" | "m4a" | "aac" | "ogg" | "oga" | "aif" | "aiff" => Kind::Sound,
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "wmv" => Kind::Video,
        _ => return None,
    })
}

#[derive(Clone)]
pub enum Source {
    File(PathBuf),
    /// Only a picture, such as one that was pasted.
    Memory(Arc<[u8]>),
}

impl Source {
    fn path(&self) -> Result<&Path, Failure> {
        match self {
            Self::File(path) => Ok(path),
            Self::Memory(_) => Err(Failure::Unreadable),
        }
    }

    fn size(&self) -> io::Result<u64> {
        Ok(match self {
            Self::File(path) => path.metadata()?.len(),
            Self::Memory(bytes) => bytes.len() as u64,
        })
    }
}

/// How much is lost for the sake of the size.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Level {
    /// The lightest.
    Light,
    #[default]
    Balanced,
    /// Hardly anything is lost.
    High,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PictureFormat {
    /// The lightest for the same look.
    #[default]
    WebP,
    /// Opens everywhere. What is transparent becomes white.
    Jpeg,
    /// Nothing is lost, and little is gained.
    Png,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Wish {
    pub level: Level,
    pub format: PictureFormat,
    /// The smallest side of pictures and videos, which are never made larger.
    pub side: Option<u32>,
    /// What it must fit in, in bytes, whatever is lost for that.
    pub limit: Option<u64>,
}

#[derive(Debug, thiserror::Error)]
pub enum Failure {
    #[error("this file cannot be read")]
    Unreadable,
    /// Nothing here knows how to: the system has no encoder.
    #[error("nothing on this computer can do it")]
    NoTool,
    /// However much is lost.
    #[error("it cannot fit")]
    TooLarge,
    /// It was light enough already.
    #[error("it would not be lighter")]
    NotLighter,
    #[error("stopped")]
    Stopped,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("{0}")]
    Broken(String),
}

/// How far it is, and the way to stop it, from any thread.
#[derive(Clone, Default)]
pub struct Control(Arc<(AtomicU32, AtomicBool)>);

impl Control {
    /// From 0 to 1.
    pub fn progress(&self) -> f32 {
        f32::from_bits(self.0.0.load(Relaxed))
    }

    pub fn stop(&self) {
        self.0.1.store(true, Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.0.1.load(Relaxed)
    }

    /// Whether both are about the same work.
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn reached(&self, part: f32) -> Result<(), Failure> {
        self.0.0.store(part.clamp(0.0, 1.0).to_bits(), Relaxed);
        if self.is_stopped() { Err(Failure::Stopped) } else { Ok(()) }
    }
}

/// A lighter file, which goes away with this unless it is kept.
pub struct Done {
    pub file: TempPath,
    pub size: u64,
    /// Without its dot.
    pub extension: &'static str,
}

impl Done {
    fn new(file: NamedTempFile, extension: &'static str) -> Result<Self, Failure> {
        Self::closed(file.into_temp_path(), extension)
    }

    fn closed(file: TempPath, extension: &'static str) -> Result<Self, Failure> {
        let size = file.metadata()?.len();
        Ok(Self { file, size, extension })
    }
}

/// Makes a file lighter, in a new one of `folder`.
pub fn shrink(source: &Source, kind: Kind, wish: &Wish, folder: &Path, control: &Control) -> Result<Done, Failure> {
    std::fs::create_dir_all(folder)?;
    control.reached(0.0)?;
    let done = match kind {
        Kind::Picture => picture::shrink(source, wish, folder, control),
        Kind::Sound => sound::shrink(source.path()?, wish, folder, control),
        Kind::Video => video::shrink(source.path()?, wish, folder, control),
    }?;
    if wish.limit.is_some_and(|limit| done.size > limit) {
        return Err(Failure::TooLarge);
    }
    if done.size >= source.size()? {
        return Err(Failure::NotLighter);
    }
    Ok(done)
}

fn output(folder: &Path, extension: &str) -> io::Result<NamedTempFile> {
    tempfile::Builder::new().prefix("light-").suffix(&format!(".{extension}")).tempfile_in(folder)
}

fn write(folder: &Path, extension: &'static str, bytes: &[u8]) -> Result<Done, Failure> {
    let mut file = output(folder, extension)?;
    file.write_all(bytes)?;
    file.flush()?;
    Done::new(file, extension)
}

fn read(source: &Source) -> Result<Vec<u8>, Failure> {
    /// No picture that can be shown is heavier.
    const HEAVIEST: u64 = 512 << 20;
    if source.size()? > HEAVIEST {
        return Err(Failure::Unreadable);
    }
    Ok(match source {
        Source::File(path) => {
            let mut bytes = Vec::new();
            io::Read::read_to_end(&mut File::open(path)?, &mut bytes)?;
            bytes
        }
        Source::Memory(bytes) => bytes.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_known_by_their_names() {
        assert_eq!(kind("Photo.JPG"), Some(Kind::Picture));
        assert_eq!(kind("a.b.flac"), Some(Kind::Sound));
        assert_eq!(kind("clip.mov"), Some(Kind::Video));
        assert_eq!((kind("notes.txt"), kind("mp4")), (None, None));
    }
}
