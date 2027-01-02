//! Pictures, still or not.

use crate::{Control, Done, Failure, Level, PictureFormat, Source, Wish, read, write};
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits, Rgba, RgbaImage,
    codecs::{
        gif::GifDecoder,
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType as PngFilter, PngEncoder},
        webp::WebPDecoder,
    },
    imageops::{FilterType, resize},
};
use std::{io::Cursor, path::Path, time::Duration};
use webp::{AnimEncoder, AnimFrame, Encoder, WebPConfig};

const MAX_SIDE: u32 = 16_383;
/// Below, hardly anything can be made out.
const LEAST_SIDE: u32 = 240;
/// What the frames of one that moves take in memory, twice.
const FRAMES: u64 = 256 << 20;

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(65_535);
    limits.max_image_height = Some(65_535);
    limits.max_alloc = Some(1 << 30);
    limits
}

fn unreadable(e: image::ImageError) -> Failure {
    tracing::debug!("a picture to be made lighter: {e}");
    Failure::Unreadable
}

/// From 0 to 100.
fn quality(level: Level) -> f32 {
    match level {
        Level::Light => 55.0,
        Level::Balanced => 78.0,
        Level::High => 92.0,
    }
}

pub fn shrink(source: &Source, wish: &Wish, folder: &Path, control: &Control) -> Result<Done, Failure> {
    let bytes = read(source)?;
    let format = image::guess_format(&bytes).map_err(unreadable)?;
    if let Some(frames) = frames(&bytes, format, wish.side, control)? {
        return moving(&frames, wish, folder, control);
    }
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    reader.limits(limits());
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    let orientation = decoder.orientation().map_err(unreadable)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    picture.apply_orientation(orientation);
    let mut picture = fitted(picture.into_rgba8(), wish.side);
    control.reached(0.3)?;
    let (mut quality, lowest) = (quality(wish.level), 40.0);
    for step in 1.. {
        let (bytes, extension) = encode(&picture, wish.format, quality)?;
        control.reached(0.3 + 0.1 * step.min(6) as f32)?;
        let Some(limit) = wish.limit.filter(|limit| bytes.len() as u64 > *limit) else {
            return write(folder, extension, &bytes);
        };
        // First what is hardly seen, then the size.
        if wish.format != PictureFormat::Png && quality > lowest {
            quality = (quality - 14.0).max(lowest);
            continue;
        }
        let less = (limit as f32 / bytes.len() as f32).sqrt().clamp(0.4, 0.9);
        picture = smaller(&picture, less).ok_or(Failure::TooLarge)?;
    }
    Err(Failure::TooLarge)
}

/// So that its smallest side is `side` at most, and that the format can hold it.
fn fitted(picture: RgbaImage, side: Option<u32>) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let (width, height) = fit((width, height), side);
    if (width, height) == picture.dimensions() {
        picture
    } else {
        resize(&picture, width, height, FilterType::Lanczos3)
    }
}

pub(crate) fn fit((width, height): (u32, u32), side: Option<u32>) -> (u32, u32) {
    let small = side.map_or(1.0, |side| f64::from(side) / f64::from(width.min(height).max(1)));
    let large = f64::from(MAX_SIDE) / f64::from(width.max(height).max(1));
    let scale = small.min(large);
    if scale >= 1.0 {
        return (width, height);
    }
    let scaled = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    (scaled(width), scaled(height))
}

fn smaller(picture: &RgbaImage, by: f32) -> Option<RgbaImage> {
    let scaled = |side: u32| ((side as f32 * by) as u32).max(1);
    let (width, height) = (scaled(picture.width()), scaled(picture.height()));
    (width.max(height) >= LEAST_SIDE).then(|| resize(picture, width, height, FilterType::Triangle))
}

fn encode(picture: &RgbaImage, format: PictureFormat, quality: f32) -> Result<(Vec<u8>, &'static str), Failure> {
    let (width, height) = picture.dimensions();
    let broken = |e: image::ImageError| Failure::Broken(e.to_string());
    match format {
        PictureFormat::WebP => {
            let encoded = Encoder::from_rgba(picture, width, height).encode_simple(false, quality);
            let encoded = encoded.map_err(|e| Failure::Broken(format!("{e:?}")))?;
            Ok((encoded.to_vec(), "webp"))
        }
        PictureFormat::Jpeg => {
            let flat: Vec<u8> = picture.pixels().flat_map(over_white).collect();
            let mut bytes = Vec::new();
            let encoder = JpegEncoder::new_with_quality(&mut bytes, quality as u8);
            encoder.write_image(&flat, width, height, image::ExtendedColorType::Rgb8).map_err(broken)?;
            Ok((bytes, "jpg"))
        }
        PictureFormat::Png => {
            let mut bytes = Vec::new();
            let encoder = PngEncoder::new_with_quality(&mut bytes, CompressionType::Best, PngFilter::Adaptive);
            let written = if picture.pixels().all(|pixel| pixel.0[3] == 255) {
                let flat: Vec<u8> = picture.pixels().flat_map(over_white).collect();
                encoder.write_image(&flat, width, height, image::ExtendedColorType::Rgb8)
            } else {
                encoder.write_image(picture, width, height, image::ExtendedColorType::Rgba8)
            };
            written.map_err(broken)?;
            Ok((bytes, "png"))
        }
    }
}

fn over_white(Rgba([red, green, blue, alpha]): &Rgba<u8>) -> [u8; 3] {
    let alpha = u32::from(*alpha);
    [red, green, blue].map(|c| ((u32::from(*c) * alpha + 255 * (255 - alpha)) / 255) as u8)
}

struct Frame {
    picture: RgbaImage,
    /// When it comes, in milliseconds.
    at: i32,
}

/// `None` for a picture that does not move.
fn frames(
    bytes: &[u8],
    format: ImageFormat,
    side: Option<u32>,
    control: &Control,
) -> Result<Option<Vec<Frame>>, Failure> {
    // Each time they take too much room, they are read again, smaller.
    let mut side = side;
    loop {
        let source = Cursor::new(bytes);
        let all = match format {
            ImageFormat::Gif => {
                let mut decoder = GifDecoder::new(source).map_err(unreadable)?;
                decoder.set_limits(limits()).map_err(unreadable)?;
                decoder.into_frames()
            }
            ImageFormat::WebP => {
                let decoder = WebPDecoder::new(source).map_err(unreadable)?;
                if !decoder.has_animation() {
                    return Ok(None);
                }
                decoder.into_frames()
            }
            _ => return Ok(None),
        };
        let (mut frames, mut at, mut room) = (Vec::<Frame>::new(), 0u64, FRAMES);
        let mut full = false;
        for frame in all {
            // One that is cut short goes as far as it can.
            let Ok(frame) = frame else { break };
            let delay = Duration::from(frame.delay());
            let picture = fitted(frame.into_buffer(), side);
            let size = picture.as_raw().len() as u64;
            if size > room {
                full = true;
                side = Some((picture.width().min(picture.height()) * 2 / 3).max(1));
                break;
            }
            room -= size;
            frames.push(Frame { picture, at: i32::try_from(at).unwrap_or(i32::MAX) });
            // As browsers do for those that are too short.
            at += if delay < Duration::from_millis(20) { 100 } else { delay.as_millis() as u64 };
            control.reached(0.3 * (1.0 - room as f32 / FRAMES as f32))?;
        }
        if full {
            if side.is_some_and(|side| side < LEAST_SIDE / 2) {
                return Err(Failure::TooLarge);
            }
            continue;
        }
        return Ok((frames.len() > 1).then_some(frames));
    }
}

/// Always WebP, which is the only light one of those that move.
fn moving(frames: &[Frame], wish: &Wish, folder: &Path, control: &Control) -> Result<Done, Failure> {
    let mut quality = quality(wish.level);
    let mut scaled: Option<Vec<Frame>> = None;
    for step in 1.. {
        let now = scaled.as_deref().unwrap_or(frames);
        let (width, height) = now[0].picture.dimensions();
        let mut config = WebPConfig::new().map_err(|()| Failure::Broken("WebP".into()))?;
        config.quality = quality;
        // The quickest ones: there may be hundreds of them.
        config.method = 2;
        let mut encoder = AnimEncoder::new(width, height, &config);
        for frame in now {
            encoder.add_frame(AnimFrame::from_rgba(&frame.picture, width, height, frame.at));
        }
        let bytes = encoder.try_encode().map_err(|e| Failure::Broken(format!("{e:?}")))?;
        control.reached(0.3 + 0.15 * step.min(4) as f32)?;
        let Some(limit) = wish.limit.filter(|limit| bytes.len() as u64 > *limit) else {
            return write(folder, "webp", &bytes);
        };
        if quality > 40.0 {
            quality = (quality - 20.0).max(40.0);
            continue;
        }
        let less = (limit as f32 / bytes.len() as f32).sqrt().clamp(0.4, 0.85);
        let pictures = now.iter().map(|frame| Some(Frame { picture: smaller(&frame.picture, less)?, at: frame.at }));
        scaled = Some(pictures.collect::<Option<_>>().ok_or(Failure::TooLarge)?);
    }
    Err(Failure::TooLarge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;
    use image::{Delay, codecs::gif::GifEncoder};
    use std::sync::Arc;

    /// Nothing in it is easy to compress.
    fn photograph(width: u32, height: u32, turn: u32) -> RgbaImage {
        let mut seed = 7u32 + turn;
        RgbaImage::from_fn(width, height, |x, y| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 27) as u8;
            let wave = (((x + turn * 9) as f32 / 31.0).sin() * 60.0 + (y as f32 / 17.0).cos() * 50.0 + 120.0) as u8;
            Rgba([wave.saturating_add(noise), (x * 255 / width) as u8, (y * 255 / height) as u8 ^ (noise >> 2), 255])
        })
    }

    fn png(picture: &RgbaImage) -> Source {
        let mut bytes = Cursor::new(Vec::new());
        picture.write_to(&mut bytes, ImageFormat::Png).unwrap();
        Source::Memory(bytes.into_inner().into())
    }

    /// The folder of a thread goes away with it.
    fn shrink(source: &Source, wish: &Wish) -> Result<Done, Failure> {
        thread_local!(static FOLDER: tempfile::TempDir = tempfile::tempdir().unwrap());
        FOLDER.with(|folder| crate::shrink(source, Kind::Picture, wish, folder.path(), &Control::default()))
    }

    #[test]
    fn a_picture_gets_lighter_in_every_format() {
        let source = png(&photograph(900, 600, 0));
        let dir = tempfile::tempdir().unwrap();
        for (format, extension) in [(PictureFormat::WebP, "webp"), (PictureFormat::Jpeg, "jpg")] {
            let mut sizes = Vec::new();
            for level in [Level::Light, Level::Balanced, Level::High] {
                let wish = Wish { level, format, ..Default::default() };
                let control = Control::default();
                let done = crate::shrink(&source, Kind::Picture, &wish, dir.path(), &control).unwrap();
                assert_eq!(done.extension, extension);
                let known = image::open(&done.file).unwrap();
                assert_eq!((known.width(), known.height()), (900, 600));
                sizes.push(done.size);
            }
            assert!(sizes.is_sorted() && sizes[2] < source.size().unwrap(), "{sizes:?}");
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing stays");
        let wish = Wish { format: PictureFormat::Png, side: Some(300), ..Default::default() };
        let done = shrink(&source, &wish).unwrap();
        assert_eq!(image::image_dimensions(&done.file).unwrap(), (450, 300));
    }

    #[test]
    fn it_fits_whatever_the_limit() {
        let source = png(&photograph(1200, 900, 0));
        for limit in [120_000, 30_000, 8_000] {
            for format in [PictureFormat::WebP, PictureFormat::Jpeg, PictureFormat::Png] {
                let wish = Wish { limit: Some(limit), format, level: Level::High, side: None };
                match shrink(&source, &wish) {
                    Ok(done) => assert!(done.size <= limit, "{format:?} {limit} {}", done.size),
                    Err(Failure::TooLarge) => {
                        assert!(format == PictureFormat::Png || limit < 10_000, "{format:?} {limit}")
                    }
                    Err(e) => panic!("{e}"),
                }
            }
        }
        assert!(matches!(shrink(&source, &Wish { limit: Some(50), ..Default::default() }), Err(Failure::TooLarge)));
    }

    #[test]
    fn one_that_moves_still_does() {
        let mut bytes = Vec::new();
        let mut encoder = GifEncoder::new(&mut bytes);
        for turn in 0..8 {
            let delay = Delay::from_numer_denom_ms(120, 1);
            encoder.encode_frame(image::Frame::from_parts(photograph(320, 240, turn), 0, 0, delay)).unwrap();
        }
        drop(encoder);
        let source = Source::Memory(bytes.into());
        for limit in [None, Some(60_000)] {
            let done = shrink(&source, &Wish { limit, ..Default::default() }).unwrap();
            assert!(limit.is_none_or(|limit| done.size <= limit));
            let bytes = std::fs::read(&done.file).unwrap();
            let decoder = WebPDecoder::new(Cursor::new(bytes)).unwrap();
            assert!(decoder.has_animation());
            let frames = decoder.into_frames().collect_frames().unwrap();
            let delay = Duration::from(frames[0].delay());
            assert_eq!((frames.len(), delay), (8, Duration::from_millis(120)));
        }
    }

    #[test]
    fn what_cannot_be_done_is_said() {
        let broken = Source::Memory(Arc::from(*b"words"));
        assert!(matches!(shrink(&broken, &Wish::default()), Err(Failure::Unreadable)));
        // Nothing is left to gain on one that is tiny.
        let tiny = png(&RgbaImage::new(1, 1));
        assert!(matches!(
            shrink(&tiny, &Wish { format: PictureFormat::Jpeg, ..Default::default() }),
            Err(Failure::NotLighter)
        ));
        let control = Control::default();
        control.stop();
        let folder = tempfile::tempdir().unwrap();
        let stopped = crate::shrink(&tiny, Kind::Picture, &Wish::default(), folder.path(), &control);
        assert!(matches!(stopped, Err(Failure::Stopped)));
    }

    #[test]
    fn what_is_transparent_stays_so_unless_it_cannot() {
        let mut picture = photograph(200, 200, 0);
        picture.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        for (x, y) in (0..40).flat_map(|x| (0..40).map(move |y| (x, y))) {
            picture.put_pixel(x, y, Rgba([0, 0, 0, 0]));
        }
        let corner = |format| {
            let done = shrink(&png(&picture), &Wish { format, ..Default::default() }).unwrap();
            image::open(&done.file).unwrap().into_rgba8().get_pixel(5, 5).0
        };
        assert_eq!(corner(PictureFormat::WebP)[3], 0);
        let white = corner(PictureFormat::Jpeg);
        assert!(white.iter().all(|c| *c > 245), "{white:?}");
    }
}
