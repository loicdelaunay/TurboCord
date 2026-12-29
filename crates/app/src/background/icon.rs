//! The icon next to the clock, with a dot when something waits.

use super::Look;

const SIDE: u32 = 64;
/// Mentions, and unread messages without any: like the badges of the window.
const MENTION: [u8; 3] = [0xDA, 0x37, 0x3C];
const UNREAD: [u8; 3] = [0xF2, 0xF3, 0xF5];
/// The others see our screen or our camera, as the light of a camera says it.
const SEEN: [u8; 3] = [0x3B, 0xC4, 0x6B];

/// Width, height and RGBA bytes.
pub fn draw(look: Look) -> (u32, u32, Vec<u8>) {
    let logo = image::load_from_memory(include_bytes!("../../../../packaging/icon.png"));
    // The file is part of the program, and read by a test.
    let logo = logo.map(|i| i.resize_exact(SIDE, SIDE, image::imageops::FilterType::Triangle).into_rgba8());
    let mut icon = logo.unwrap_or_else(|_| image::RgbaImage::new(SIDE, SIDE));
    let dot = if look.mentions > 0 {
        Some(MENTION)
    } else if look.unread {
        Some(UNREAD)
    } else {
        None
    };
    if let Some(ink) = dot {
        mark(&mut icon, ink, false);
    }
    if look.sharing || look.camera {
        mark(&mut icon, SEEN, true);
    }
    (SIDE, SIDE, icon.into_raw())
}

/// A dot in a corner on the right.
fn mark(icon: &mut image::RgbaImage, ink: [u8; 3], top: bool) {
    let radius = SIDE as f32 * 0.22;
    let right = SIDE as f32 - radius - 1.0;
    let center = (right, if top { radius + 1.0 } else { right });
    for (x, y, pixel) in icon.enumerate_pixels_mut() {
        let distance = (x as f32 + 0.5 - center.0).hypot(y as f32 + 0.5 - center.1);
        // A gap around the dot keeps it apart from the logo at any size.
        if distance <= radius + 4.0 {
            let gap = (distance - radius - 3.0).clamp(0.0, 1.0);
            pixel.0[3] = (f32::from(pixel.0[3]) * gap) as u8;
        }
        let inside = (radius - distance + 0.5).clamp(0.0, 1.0);
        if inside > 0.0 {
            pixel.0 = [ink[0], ink[1], ink[2], (inside * 255.0) as u8];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    #[test]
    fn the_dot_says_what_waits() {
        let draw = |mentions, unread| {
            draw(Look {
                lang: Lang::English,
                mentions,
                unread,
                silent: false,
                calling: None,
                sharing: false,
                camera: false,
                called: false,
            })
            .2
        };
        let corner = |icon: &[u8]| {
            let at = ((SIDE - 15) * SIDE + SIDE - 15) as usize * 4;
            [icon[at], icon[at + 1], icon[at + 2]]
        };
        let plain = draw(0, false);
        assert!(plain.iter().any(|b| *b != 0), "the logo is readable");
        assert_eq!(corner(&draw(2, true)), MENTION);
        assert_eq!(corner(&draw(0, true)), UNREAD);
        assert_ne!(corner(&plain), MENTION);
        let look = Look {
            lang: Lang::English,
            mentions: 0,
            unread: false,
            silent: false,
            calling: Some(true),
            sharing: true,
            camera: false,
            called: false,
        };
        let sharing = super::draw(look).2;
        let at = (15 * SIDE + SIDE - 15) as usize * 4;
        assert_eq!(sharing[at..at + 3], SEEN);
    }
}
