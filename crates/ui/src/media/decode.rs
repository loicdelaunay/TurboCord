//! Turns downloaded bytes into frames of the size they are shown at.

use super::Fit;
use anyhow::{Context, Result, bail};
use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::imageops::{FilterType, resize};
use image::metadata::Orientation;
use image::{AnimationDecoder, Delay, DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use std::io::Cursor;
use std::time::{Duration, Instant};

/// Above this, every other frame of an animation is dropped.
const MAX_ANIMATION_BYTES: usize = 24 << 20;
const MAX_SIDE: u32 = 16_384;
const MAX_ALLOC: u64 = 256 << 20;
/// What decoding an animation may cost. A few kilobytes can hold thousands of tiny
/// frames on a huge canvas, each as long to compose as a whole picture, and nothing
/// interrupts a decoder: the end of such an animation is not shown.
#[derive(Clone, Copy)]
struct Budget {
    frames: usize,
    /// Of the canvas, for every frame, shown or not.
    pixels: u64,
    time: Duration,
}

const BUDGET: Budget = Budget {
    frames: 5000,
    pixels: 1 << 30,
    // Of the clock, whatever else runs: 150 ordinary frames of 800 by 600 take two seconds
    // on a busy computer. Decoders are many times slower without optimisation.
    time: Duration::from_secs(if cfg!(debug_assertions) { 40 } else { 10 }),
};
/// Browsers slow down animations faster than this too.
const MIN_DELAY: Duration = Duration::from_millis(33);

/// Decodes and scales an image to cover or fit `target`, in device pixels.
/// Frames are in the BGRA order GPUI expects. Never enlarges.
pub(super) fn decode(bytes: &[u8], target: (u32, u32), fit: Fit, animated: bool) -> Result<Vec<Frame>> {
    let format = image::guess_format(bytes).context("unknown image format")?;
    if animated && let Some(frames) = animation(bytes, format, target, fit, BUDGET)? {
        return Ok(frames);
    }
    Ok(vec![self::fit(whole(bytes)?, target, fit)])
}

/// A picture as large as it is, upright. Only the first image of one that moves.
pub fn whole(bytes: &[u8]) -> Result<RgbaImage> {
    let format = image::guess_format(bytes).context("unknown image format")?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits());
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

/// The size of the picture itself, upright. Only its header is read.
pub(super) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    reader.limits(limits());
    let mut decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    let turned = matches!(
        decoder.orientation().ok()?,
        Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH
    );
    Some(if turned { (height, width) } else { (width, height) })
}

/// Scales a picture and gives it the channel order of GPUI.
pub(super) fn fit(image: RgbaImage, target: (u32, u32), fit: Fit) -> Frame {
    let (width, height) = scaled(image.dimensions(), target, fit);
    let same = (width, height) == image.dimensions();
    Frame::new(bgra(if same { image } else { resize(&image, width, height, FilterType::Triangle) }))
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    limits
}

/// `None` when the image does not move.
fn animation(
    bytes: &[u8],
    format: ImageFormat,
    target: (u32, u32),
    fit: Fit,
    budget: Budget,
) -> Result<Option<Vec<Frame>>> {
    let start = Instant::now();
    let source = Cursor::new(bytes);
    let area = |(width, height): (u32, u32)| u64::from(width) * u64::from(height);
    let (canvas, frames) = match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(source)?;
            decoder.set_limits(limits())?;
            (area(decoder.dimensions()), decoder.into_frames())
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(source)?;
            decoder.set_limits(limits())?;
            if !decoder.has_animation() {
                return Ok(None);
            }
            (area(decoder.dimensions()), decoder.into_frames())
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::with_limits(source, limits())?;
            if !decoder.is_apng()? {
                return Ok(None);
            }
            (area(decoder.dimensions()), decoder.apng()?.into_frames())
        }
        _ => return Ok(None),
    };
    let mut kept: Vec<Frame> = Vec::new();
    let (mut bytes, mut stride, mut skipped) = (0, 1, Duration::ZERO);
    let affordable = |index: &usize| {
        let spent = *index >= budget.frames || canvas * (*index as u64 + 1) > budget.pixels;
        *index == 0 || !(spent || start.elapsed() > budget.time)
    };
    // Looked at before each frame: asking for one composes it.
    for (index, frame) in (0..).take_while(affordable).zip(frames) {
        let frame = match frame {
            Ok(frame) => frame,
            // A truncated animation still shows its beginning.
            Err(_) if !kept.is_empty() => break,
            Err(e) => return Err(e.into()),
        };
        let delay = Duration::from(frame.delay());
        if index % stride != 0 {
            skipped += delay;
            continue;
        }
        extend_last(&mut kept, std::mem::take(&mut skipped));
        let image = self::fit(frame.into_buffer(), target, fit).into_buffer();
        bytes += image.len();
        kept.push(Frame::from_parts(image, 0, 0, Delay::from_saturating_duration(delay.max(MIN_DELAY))));
        if bytes > MAX_ANIMATION_BYTES {
            stride *= 2;
            bytes = halve(&mut kept);
        }
    }
    extend_last(&mut kept, skipped);
    if kept.is_empty() {
        bail!("animation without frames");
    }
    Ok(Some(kept))
}

fn extend_last(frames: &mut [Frame], by: Duration) {
    if let Some(last) = frames.last_mut() {
        let delay = Duration::from(last.delay()) + by;
        let buffer = std::mem::take(last.buffer_mut());
        *last = Frame::from_parts(buffer, 0, 0, Delay::from_saturating_duration(delay));
    }
}

/// Drops every other frame, keeping the duration. Returns the bytes left.
fn halve(frames: &mut Vec<Frame>) -> usize {
    let all = std::mem::take(frames);
    for (index, frame) in all.into_iter().enumerate() {
        if index % 2 == 0 {
            frames.push(frame);
        } else {
            extend_last(frames, frame.delay().into());
        }
    }
    frames.iter().map(|f| f.buffer().len()).sum()
}

fn scaled((width, height): (u32, u32), target: (u32, u32), fit: Fit) -> (u32, u32) {
    let (x, y) = (target.0 as f32 / width.max(1) as f32, target.1 as f32 / height.max(1) as f32);
    let scale = match fit {
        Fit::Cover => x.max(y),
        Fit::Contain => x.min(y),
    }
    .min(1.0);
    let side = |s: u32| ((s as f32 * scale).round() as u32).max(1);
    (side(width), side(height))
}

fn bgra(mut image: RgbaImage) -> RgbaImage {
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use image::codecs::gif::GifEncoder;

    pub fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        RgbaImage::from_pixel(width, height, Rgba([200, 100, 50, 255])).write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn gif(frames: u32, side: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = GifEncoder::new(&mut out);
        for i in 0..frames {
            let image = RgbaImage::from_pixel(side, side, Rgba([(i * 7) as u8, 0, 0, 255]));
            encoder.encode_frame(Frame::from_parts(image, 0, 0, Delay::from_numer_denom_ms(50, 1))).unwrap();
        }
        drop(encoder);
        out
    }

    #[test]
    fn scales_to_the_display_size() {
        let cover = decode(&png(400, 200), (100, 100), Fit::Cover, false).unwrap();
        assert_eq!(cover[0].buffer().dimensions(), (200, 100));
        let contain = decode(&png(400, 200), (100, 100), Fit::Contain, false).unwrap();
        assert_eq!(contain[0].buffer().dimensions(), (100, 50));
        assert_eq!(contain[0].buffer().get_pixel(1, 1).0, [50, 100, 200, 255]);
        let small = decode(&png(10, 10), (100, 100), Fit::Cover, true).unwrap();
        assert_eq!(small[0].buffer().dimensions(), (10, 10));
    }

    #[test]
    fn the_size_of_the_picture_itself() {
        assert_eq!(dimensions(&png(40, 20)), Some((40, 20)));
        assert_eq!(dimensions(&gif(2, 8)), Some((8, 8)));
        assert_eq!(dimensions(b"<html>"), None);
    }

    #[test]
    fn plays_or_freezes_animations() {
        let bytes = gif(5, 8);
        assert_eq!(decode(&bytes, (8, 8), Fit::Cover, true).unwrap().len(), 5);
        assert_eq!(decode(&bytes, (8, 8), Fit::Cover, false).unwrap().len(), 1);
    }

    #[test]
    fn long_animations_lose_frames_but_not_time() {
        // 60 frames of 1 MiB.
        let frames = decode(&gif(60, 512), (512, 512), Fit::Cover, true).unwrap();
        let bytes: usize = frames.iter().map(|f| f.buffer().len()).sum();
        assert!(bytes <= MAX_ANIMATION_BYTES, "{bytes}");
        let total: Duration = frames.iter().map(|f| Duration::from(f.delay())).sum();
        assert_eq!(total, Duration::from_millis(60 * 50));
    }

    /// Frames of one pixel on a large canvas: 23 bytes each.
    fn tiny_frames(count: usize, side: u16) -> Vec<u8> {
        let [low, high] = side.to_le_bytes();
        let mut out = b"GIF89a".to_vec();
        out.extend([low, high, low, high, 0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
        for _ in 0..count {
            out.extend([0x21, 0xf9, 4, 4, 5, 0, 0, 0]);
            out.extend([0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0]);
        }
        out.push(0x3b);
        out
    }

    #[test]
    fn an_animation_costs_no_more_than_agreed() {
        let bytes = tiny_frames(40, 100);
        let play = |budget| {
            let target = (100, 100);
            animation(&bytes, ImageFormat::Gif, target, Fit::Cover, budget).unwrap().unwrap().len()
        };
        assert_eq!(play(BUDGET), 40);
        assert_eq!(play(Budget { frames: 7, ..BUDGET }), 7);
        assert_eq!(play(Budget { pixels: 100 * 100 * 9, ..BUDGET }), 9);
        assert_eq!(play(Budget { time: Duration::ZERO, ..BUDGET }), 1, "always a picture");
        // Nothing is decoded once it is spent: this would take minutes.
        let start = Instant::now();
        let hostile = tiny_frames(100_000, 2000);
        let budget = Budget { time: Duration::from_millis(500), ..BUDGET };
        assert!(animation(&hostile, ImageFormat::Gif, (100, 100), Fit::Cover, budget).unwrap().is_some());
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
    }

    #[test]
    fn rejects_what_is_not_an_image() {
        assert!(decode(b"<html>", (8, 8), Fit::Cover, true).is_err());
        assert!(decode(&png(8, 8)[..40], (8, 8), Fit::Cover, true).is_err());
        assert!(decode(&[], (8, 8), Fit::Cover, true).is_err());
    }
}
