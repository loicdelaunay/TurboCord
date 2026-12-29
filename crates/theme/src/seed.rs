use crate::Rgb;
use image::imageops::FilterType;
use image::{ImageReader, Limits};
use material_colors::color::Rgb as McuRgb;
use material_colors::quantize::{Quantizer, QuantizerCelebi};
use material_colors::score::Score;
use std::path::Path;

/// Enough pixels to find the dominant colours; what Android uses for wallpapers.
const SAMPLE: u32 = 128;

#[derive(Debug, thiserror::Error)]
pub enum SeedError {
    #[error("cannot read the image: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot decode the image: {0}")]
    Decode(#[from] image::ImageError),
    #[error("the image has no usable colour, only greys")]
    NoColor,
}

/// The colours of an image that make the best seeds, best first, four at most.
/// Blocking, and takes tens of milliseconds: call it off the UI thread.
pub fn seed_from_image(path: &Path) -> Result<Vec<Rgb>, SeedError> {
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(16_384), Some(16_384));
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let image = reader.decode()?;
    let small = image.resize(SAMPLE, SAMPLE, FilterType::Triangle).into_rgba8();
    let pixels: Vec<_> =
        small.pixels().filter(|p| p.0[3] == 255).map(|p| McuRgb::new(p.0[0], p.0[1], p.0[2])).collect();
    if pixels.is_empty() {
        return Err(SeedError::NoColor);
    }

    // The library answers with this when it has nothing to suggest.
    const NOTHING: McuRgb = McuRgb::new(1, 2, 3);
    let colors = QuantizerCelebi::quantize(&pixels, 128).color_to_count;
    let seeds: Vec<_> = Score::score(&colors, Some(4), Some(NOTHING), Some(true))
        .into_iter()
        .filter(|color| *color != NOTHING)
        .map(|color| Rgb(color.red, color.green, color.blue))
        .collect();
    if seeds.is_empty() { Err(SeedError::NoColor) } else { Ok(seeds) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(paint: impl Fn(u32, u32) -> [u8; 4]) -> tempfile::NamedTempFile {
        let file = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
        image::RgbaImage::from_fn(300, 200, |x, y| image::Rgba(paint(x, y))).save(file.path()).unwrap();
        file
    }

    #[test]
    fn finds_the_colour_that_stands_out() {
        // Mostly grey with a blue area: the greys must not win.
        let file = image(|x, _| if x < 200 { [128, 128, 128, 255] } else { [30, 90, 220, 255] });
        let Rgb(r, g, b) = seed_from_image(file.path()).unwrap()[0];
        assert!(b > 180 && r < 90 && g < 130, "{r} {g} {b}");
    }

    #[test]
    fn offers_several_seeds() {
        let file = image(|x, _| if x < 150 { [200, 40, 40, 255] } else { [30, 160, 60, 255] });
        assert_eq!(seed_from_image(file.path()).unwrap().len(), 2);
    }

    #[test]
    fn refuses_greys_transparency_and_garbage() {
        let grey = image(|_, y| [y as u8, y as u8, y as u8, 255]);
        assert!(matches!(seed_from_image(grey.path()), Err(SeedError::NoColor)));
        let empty = image(|_, _| [255, 0, 0, 0]);
        assert!(matches!(seed_from_image(empty.path()), Err(SeedError::NoColor)));
        let garbage = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(garbage.path(), b"not an image").unwrap();
        assert!(matches!(seed_from_image(garbage.path()), Err(SeedError::Decode(_))));
        assert!(matches!(seed_from_image(Path::new("/nonexistent.png")), Err(SeedError::Io(_))));
    }
}
