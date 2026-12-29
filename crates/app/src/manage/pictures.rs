//! Pictures chosen for a guild, a role, an emoji or an account: cut to their
//! shape and made smaller here, so that what leaves is what will be seen.

use crate::{
    i18n::{Text, Translate, manage as t},
    overlay,
};
use gpui_kit::*;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, imageops::FilterType};
use std::{io::Cursor, path::Path, sync::Arc};
use turbocord_core::client::{ImageData, Upload, UploadSource};
use turbocord_ui::media::Source;

/// What a picture becomes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    /// Cuts what sticks out, instead of leaving the picture whole.
    pub crop: bool,
    /// Largest animated picture, which is sent as it is.
    max_animated: usize,
}

const MB: usize = 1 << 20;

pub const AVATAR: Shape = Shape { width: 512, height: 512, crop: true, max_animated: 8 * MB };
pub const BANNER: Shape = Shape { width: 1200, height: 480, crop: true, max_animated: 8 * MB };
pub const GUILD_BANNER: Shape = Shape { width: 960, height: 540, crop: true, max_animated: 8 * MB };
pub const EVENT: Shape = Shape { width: 880, height: 352, crop: true, max_animated: 0 };
pub const ROLE: Shape = Shape { width: 128, height: 128, crop: true, max_animated: 0 };
pub const EMOJI: Shape = Shape { width: 128, height: 128, crop: false, max_animated: 256 << 10 };
pub const STICKER: Shape = Shape { width: 320, height: 320, crop: false, max_animated: 512 << 10 };

/// Larger files are not even read.
const MAX_FILE: u64 = 32 << 20;

#[derive(Clone)]
pub struct Picture {
    pub bytes: Vec<u8>,
    /// The file as it was chosen, for the screen.
    pub preview: Source,
    /// The name of the file without its extension.
    pub name: String,
}

impl Picture {
    /// `None` cannot happen for what [`prepare`] made.
    pub fn data(&self) -> Option<ImageData> {
        ImageData::new(&self.bytes).ok()
    }

    pub fn upload(&self) -> Option<Upload> {
        let extension = if self.bytes.starts_with(b"GIF8") { "gif" } else { "png" };
        let mut upload = Upload::file(format!("{}.{extension}", self.name))?;
        upload.source = UploadSource::Memory(self.bytes.clone().into());
        Some(upload)
    }
}

/// Asks for a file, or several, and gives each as soon as it is ready.
pub fn pick(
    shape: Shape,
    several: bool,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(Picture, &mut Window, &mut App) + 'static,
) {
    let options = PathPromptOptions { files: true, directories: false, multiple: several, prompt: None };
    let chosen = cx.prompt_for_paths(options);
    window
        .spawn(cx, async move |cx| {
            let paths = match chosen.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(e)) => {
                    // Without a file chooser, files can still be dropped.
                    tracing::warn!("no file chooser: {e:#}");
                    match fallback() {
                        Some(path) => vec![path],
                        None => {
                            let _ = cx.update(|_, cx| overlay::toast(cx.t(t::NO_CHOOSER), cx));
                            return;
                        }
                    }
                }
                _ => return,
            };
            let _ = cx.update(|window, cx| read(paths, shape, window, cx, done));
        })
        .detach();
}

/// A picture given by the environment, to try these screens where there is no
/// file chooser. See docs/DEVELOPMENT.md.
#[cfg(debug_assertions)]
fn fallback() -> Option<std::path::PathBuf> {
    std::env::var_os("TURBOCORD_DEV_PICTURE").map(Into::into)
}
#[cfg(not(debug_assertions))]
fn fallback() -> Option<std::path::PathBuf> {
    None
}

/// Prepares files that were chosen or dropped.
pub fn read(
    paths: Vec<std::path::PathBuf>,
    shape: Shape,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(Picture, &mut Window, &mut App) + 'static,
) {
    window
        .spawn(cx, async move |cx| {
            for path in paths {
                let from = path.clone();
                let prepared = cx.background_spawn(async move { load(&from, shape) }).await;
                let _ = cx.update(|window, cx| match prepared {
                    Ok(bytes) => {
                        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        done(Picture { bytes, preview: Source::File(Arc::from(&*path)), name }, window, cx);
                    }
                    Err(e) => overlay::toast(cx.t(e), cx),
                });
            }
        })
        .detach();
}

fn load(path: &Path, shape: Shape) -> Result<Vec<u8>, Text> {
    let size = std::fs::metadata(path).map_err(|_| t::BAD_PICTURE)?.len();
    if size > MAX_FILE {
        return Err(t::PICTURE_TOO_BIG);
    }
    prepare(std::fs::read(path).map_err(|_| t::BAD_PICTURE)?, shape)
}

/// Cuts and shrinks a picture. Animated ones are kept as they are when they fit.
fn prepare(data: Vec<u8>, shape: Shape) -> Result<Vec<u8>, Text> {
    let bad = |_| t::BAD_PICTURE;
    if image::guess_format(&data).map_err(bad)? == ImageFormat::Gif && shape.max_animated > 0 {
        return if data.len() <= shape.max_animated { Ok(data) } else { Err(t::ANIMATION_TOO_BIG) };
    }
    let mut reader = ImageReader::new(Cursor::new(&data)).with_guessed_format().map_err(|_| t::BAD_PICTURE)?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(16_384), Some(16_384), Some(512 << 20));
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(bad)?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(bad)?;
    picture.apply_orientation(orientation);
    let Shape { width, height, crop, .. } = shape;
    let picture = if crop {
        let (x, y, w, h) = centred(picture.width(), picture.height(), width, height);
        let cut = picture.crop_imm(x, y, w, h);
        if w > width { cut.resize_exact(width, height, FilterType::Triangle) } else { cut }
    } else if picture.width() > width || picture.height() > height {
        picture.resize(width, height, FilterType::Triangle)
    } else {
        picture
    };
    let mut out = Cursor::new(Vec::new());
    let transparent = picture.color().has_alpha() && picture.to_rgba8().pixels().any(|p| p.0[3] < 255);
    if transparent || !crop {
        picture.write_to(&mut out, ImageFormat::Png).map_err(bad)?;
    } else {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
        picture.to_rgb8().write_with_encoder(encoder).map_err(bad)?;
    }
    Ok(out.into_inner())
}

/// The largest part of a picture, in its middle, with the proportions of `to`.
fn centred(width: u32, height: u32, to_width: u32, to_height: u32) -> (u32, u32, u32, u32) {
    let (width, height, w, h) = (u64::from(width), u64::from(height), u64::from(to_width), u64::from(to_height));
    let (cut_width, cut_height) =
        if width * h > height * w { ((height * w / h).max(1), height) } else { (width, (width * h / w).max(1)) };
    let half = |all: u64, part: u64| ((all - part) / 2) as u32;
    (half(width, cut_width), half(height, cut_height), cut_width as u32, cut_height as u32)
}

#[cfg(test)]
mod tests {
    use super::{AVATAR, BANNER, EMOJI, STICKER, centred, prepare};
    use crate::i18n::manage as t;
    use image::{DynamicImage, ImageFormat};
    use std::io::Cursor;

    fn png(image: DynamicImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn size(data: &[u8]) -> (u32, u32) {
        let image = image::load_from_memory(data).unwrap();
        (image.width(), image.height())
    }

    #[test]
    fn pictures_take_their_shape() {
        let wide = png(DynamicImage::new_rgb8(3000, 1000));
        assert_eq!(size(&prepare(wide.clone(), AVATAR).unwrap()), (512, 512));
        assert_eq!(size(&prepare(wide.clone(), BANNER).unwrap()), (1200, 480));
        assert_eq!(size(&prepare(wide, EMOJI).unwrap()), (128, 43), "whole");
        // Nothing is made larger.
        let small = png(DynamicImage::new_rgba8(40, 60));
        let avatar = prepare(small.clone(), AVATAR).unwrap();
        assert_eq!((size(&avatar), image::guess_format(&avatar).unwrap()), ((40, 40), ImageFormat::Png));
        assert_eq!(size(&prepare(small, STICKER).unwrap()), (40, 60));
        assert_eq!(prepare(b"<svg/>".to_vec(), AVATAR), Err(t::BAD_PICTURE));
        assert_eq!(prepare([&b"GIF89a"[..], &[0; 300 << 10]].concat(), EMOJI), Err(t::ANIMATION_TOO_BIG));
    }

    #[test]
    fn the_middle_is_kept() {
        assert_eq!(centred(300, 100, 1, 1), (100, 0, 100, 100));
        assert_eq!(centred(100, 300, 2, 1), (0, 125, 100, 50));
        assert_eq!(centred(1, 5000, 4, 1), (0, 2499, 1, 1));
    }
}
