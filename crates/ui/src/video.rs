//! Pictures of a video, which change many times a second.

use crate::theme::{ColorRole, color};
use gpui_kit::{prelude::*, *};
use std::sync::Arc;

/// A picture for [`frame`], from its pixels: blue, green, red and opacity, row after row. `None` when
/// there are not as many as the size says.
pub fn picture(width: u32, height: u32, pixels: Vec<u8>) -> Option<Arc<RenderImage>> {
    let buffer = image::RgbaImage::from_raw(width, height, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// The same, from left to right: how one sees oneself.
pub fn mirrored(width: u32, mut pixels: Vec<u8>) -> Vec<u8> {
    for row in pixels.chunks_exact_mut((width as usize * 4).max(4)) {
        row.as_chunks_mut::<4>().0.reverse();
    }
    pixels
}

/// Shows a picture in the room it is given: all of it, or enough to `cover`. The one who changes it
/// gives the former one back, with [`App::drop_image`].
pub fn frame(picture: Option<Arc<RenderImage>>, cover: bool) -> Div {
    let fit = if cover { ObjectFit::Cover } else { ObjectFit::Contain };
    div()
        .size_full()
        .overflow_hidden()
        .bg(black())
        .children(picture.map(|picture| img(ImageSource::Render(picture)).size_full().object_fit(fit)))
}

/// Rounds the corners of a picture that fills its place, which GPUI only cuts as a rectangle: draws
/// over them what is around, of the colour `ground`. Goes last, in a place that hides what overflows.
pub fn corners(radius: Pixels, ground: ColorRole) -> Div {
    let out = px(8.0);
    let ring = div().absolute().top(-out).bottom(-out).left(-out).right(-out);
    ring.border_8().border_color(color(ground)).rounded(radius + out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_mirror_turns_rows_and_not_colours() {
        let pixels: Vec<u8> = (0..24).collect();
        let turned = mirrored(3, pixels.clone());
        assert_eq!(turned[..12], [8, 9, 10, 11, 4, 5, 6, 7, 0, 1, 2, 3]);
        assert_eq!(mirrored(3, turned), pixels);
        assert!(mirrored(0, Vec::new()).is_empty());
        assert!(picture(3, 2, pixels).is_some() && picture(3, 3, vec![0; 24]).is_none());
    }
}
