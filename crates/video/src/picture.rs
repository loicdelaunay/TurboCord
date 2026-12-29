//! Sizes, and what turns the pictures of a codec into those of the window.

use crate::Image;
use moq_video::{
    Color, Frame, I420, Size, Surface,
    color::{Matrix, Range},
};
use yuv::{YuvPlanarImage, YuvRange, YuvStandardMatrix};

/// The largest size of the same shape that is in neither way beyond `most`. Even, as H.264 wants.
pub fn fit((width, height): (u32, u32), most: (u32, u32)) -> (u32, u32) {
    let ratio = (f64::from(most.0) / f64::from(width)).min(f64::from(most.1) / f64::from(height)).min(1.0);
    let side = |length: u32| ((f64::from(length) * ratio / 2.0).round() as u32 * 2).max(2);
    (side(width), side(height))
}

/// Bytes of a picture of that size in one plane of light and two of colour, half as large.
pub fn planar_len((width, height): (u32, u32)) -> usize {
    width as usize * height as usize * 3 / 2
}

/// How colours are written in a picture, in one byte. Only what changes how it looks here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Colours(u8);

const FULL: u8 = 1;
const BT709: u8 = 2;
const BT2020: u8 = 4;

impl Colours {
    pub fn of(color: Option<Color>, (width, height): (u32, u32)) -> Self {
        let color = color.unwrap_or_else(|| Color::infer(Size::new(width, height)));
        let matrix = match color.matrix {
            Matrix::Bt709 => BT709,
            Matrix::Bt2020 => BT2020,
            _ => 0,
        };
        Self(matrix | if color.range == Range::Full { FULL } else { 0 })
    }

    pub fn to_byte(self) -> u8 {
        self.0
    }

    pub fn from_byte(byte: u8) -> Self {
        Self(byte)
    }
}

/// Ready to be drawn. `None` when `planar` is not as long as the size says.
pub fn image(planar: &[u8], size: (u32, u32), colours: Colours, timestamp: u32) -> Option<Image> {
    let (width, height) = size;
    if planar.len() != planar_len(size) || width % 2 + height % 2 > 0 || planar.is_empty() {
        return None;
    }
    let (y, colour) = planar.split_at(width as usize * height as usize);
    let (u, v) = colour.split_at(colour.len() / 2);
    let planes = YuvPlanarImage {
        y_plane: y,
        y_stride: width,
        u_plane: u,
        u_stride: width / 2,
        v_plane: v,
        v_stride: width / 2,
        width,
        height,
    };
    let range = if colours.0 & FULL > 0 { YuvRange::Full } else { YuvRange::Limited };
    let matrix = match colours.0 & !FULL {
        BT709 => YuvStandardMatrix::Bt709,
        BT2020 => YuvStandardMatrix::Bt2020,
        _ => YuvStandardMatrix::Bt601,
    };
    let mut pixels = vec![0; width as usize * height as usize * 4];
    yuv::yuv420_to_bgra(&planes, &mut pixels, width * 4, range, matrix).ok()?;
    Some(Image { width, height, timestamp, pixels })
}

/// At another size, by the graphics card when it holds the picture.
pub fn resized(frame: &Frame, (width, height): (u32, u32)) -> Result<Frame, moq_video::Error> {
    frame.resize(Size::new(width, height), &moq_video::resize::Config::default())
}

/// The picture at that size, in the memory of the processor, wherever it was.
pub fn planar(frame: &Frame, size: (u32, u32)) -> Result<I420, moq_video::Error> {
    if frame.size() == Size::new(size.0, size.1) {
        return Ok(frame.surface.to_i420()?.into_owned());
    }
    resized(frame, size)?.surface.into_i420()
}

/// What a frame looks like, no larger than `most`.
pub fn shown(frame: &Frame, most: (u32, u32), timestamp: u32) -> Option<Image> {
    let from = frame.size();
    let size = fit((from.width, from.height), most);
    let planar = planar(frame, size).ok()?;
    let colours = Colours::of(planar.color().or_else(|| frame.surface.color()), (from.width, from.height));
    image(planar.data(), size, colours, timestamp)
}

pub fn frame(planar: I420, micros: u64) -> Option<Frame> {
    Some(Frame::new(moq_net::Timestamp::from_micros(micros).ok()?, Surface::I420(planar)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_are_kept() {
        assert_eq!(fit((1920, 1080), (1280, 720)), (1280, 720));
        assert_eq!(fit((640, 480), (1280, 720)), (640, 480), "never larger");
        assert_eq!(fit((1000, 3000), (1280, 720)), (240, 720));
        assert_eq!(fit((5000, 1), (1280, 720)), (1280, 2));
    }

    #[test]
    fn colours_come_back() {
        for (pixel, name) in [([0, 0, 255, 255], "red"), ([255, 255, 255, 255], "white"), ([200, 40, 10, 255], "blue")]
        {
            for color in [Color::BT601, Color::BT709] {
                let bgra = pixel.repeat(64 * 32);
                let planar = I420::from_bgra(&bgra, 256, Size::new(64, 32), color).unwrap();
                let colours = Colours::from_byte(Colours::of(Some(color), (64, 32)).to_byte());
                let image = image(planar.data(), (64, 32), colours, 9).unwrap();
                let far = image.pixels.chunks(4).flat_map(|p| p.iter().zip(&pixel)).map(|(a, b)| a.abs_diff(*b)).max();
                assert!(far < Some(5), "{name}: {far:?}");
                assert_eq!((image.width, image.height, image.timestamp), (64, 32, 9));
            }
        }
        assert!(image(&[0; 10], (64, 32), Colours::from_byte(0), 0).is_none());
        assert!(image(&[], (0, 0), Colours::from_byte(255), 0).is_none());
    }
}
