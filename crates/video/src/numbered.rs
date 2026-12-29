//! Pictures that tell their number, for tests: still read after real codecs, other sizes and other
//! colours, unlike the plain ones of [`crate::synthetic`].

use crate::Image;

/// Squares across and down: 32 for the number, and as many for its opposite.
const ACROSS: u32 = 8;
const DOWN: u32 = 8;

fn is_white(number: u32, square: u32) -> bool {
    let bit = number >> (square % 32) & 1 == 1;
    bit == (square < 32)
}

/// Two pictures one after the other have most of their squares in common, as on a real screen.
pub fn draw(number: u32, (width, height): (u32, u32), timestamp: u32) -> Image {
    let row = |y: u32| {
        let down = y * DOWN / height;
        (0..width).flat_map(move |x| {
            let white = is_white(number, down * ACROSS + x * ACROSS / width);
            // Never pure black or white: screens have other colours, and codecs round them.
            if white { [235, 240, 230, 255] } else { [40, 20, 25, 255] }
        })
    };
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    let mut last = None;
    for y in 0..height {
        let down = y * DOWN / height;
        match last {
            // The same as the row above.
            Some(before) if before == down => pixels.extend_from_within(pixels.len() - width as usize * 4..),
            _ => pixels.extend(row(y)),
        }
        last = Some(down);
    }
    Image { width, height, timestamp, pixels }
}

/// `None` when a square is not what it should be: another picture, or two of them mixed.
pub fn read(image: &Image) -> Option<u32> {
    let white = |square: u32| {
        let x = (2 * (square % ACROSS) + 1) * image.width / (2 * ACROSS);
        let y = (2 * (square / ACROSS) + 1) * image.height / (2 * DOWN);
        let from = (y as usize * image.width as usize + x as usize) * 4;
        match *image.pixels.get(from + 1)? {
            180.. => Some(true),
            ..=80 => Some(false),
            _ => None,
        }
    };
    let mut number = 0;
    for bit in 0..32 {
        if white(bit)? == white(bit + 32)? {
            return None;
        }
        number |= u32::from(white(bit)?) << bit;
    }
    Some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_read_again() {
        for number in [0, 1, 77, 0x8000_0001, u32::MAX] {
            for size in [(1920, 1080), (321, 180), (64, 64)] {
                let mut image = draw(number, size, 5);
                assert_eq!((image.width, image.height), size);
                assert_eq!(read(&image), Some(number));
                image.pixels.iter_mut().for_each(|byte| *byte = 128);
                assert_eq!(read(&image), None);
            }
        }
    }
}
