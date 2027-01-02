//! Pictures in the clipboard: the picture itself, for other programs, and not its address.

use crate::{
    chat::Medium,
    files,
    i18n::{Translate, media as t},
    overlay,
};
use anyhow::Result;
use gpui_kit::*;
use image::{
    ImageEncoder, RgbaImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use std::sync::atomic::{AtomicU64, Ordering};

/// The largest file that is fetched for that.
const HEAVIEST: u64 = 100 << 20;
/// Of the last picture asked for: a slow one does not replace those copied after it.
static LAST: AtomicU64 = AtomicU64::new(0);

/// What goes in the clipboard.
struct Ready {
    image: Image,
    /// What older programs of Windows read, such as Paint.
    #[cfg(windows)]
    bitmap: Vec<u8>,
    /// For the clipboard of Linux, which wants to write the file itself.
    #[cfg(target_os = "linux")]
    picture: RgbaImage,
}

/// It answers the other programs for as long as it is kept.
#[cfg(target_os = "linux")]
static LINUX: parking_lot::Mutex<Option<arboard::Clipboard>> = parking_lot::Mutex::new(None);

/// Copies a picture without saving it. It is fetched first, as large as it is.
pub fn copy_picture(medium: &Medium, cx: &mut App) {
    let (Some(url), Some(files)) = (medium.file(), cx.try_global::<files::Downloader>()) else { return };
    let (url, downloads) = (url.to_string(), files.downloads.clone());
    let number = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    cx.spawn(async move |cx| {
        let ready = async {
            let bytes = downloads.bytes(url, HEAVIEST).await?;
            let work = async move {
                let ready = prepare(bytes)?;
                anyhow::Ok(if LAST.load(Ordering::Relaxed) == number { put_aside(ready) } else { None })
            };
            cx.background_spawn(work).await
        };
        let ready = ready.await;
        cx.update(|cx| {
            if LAST.load(Ordering::Relaxed) != number {
                return;
            }
            let said = match ready {
                Ok(None) => t::PICTURE_COPIED,
                Ok(Some(ready)) => {
                    put(&ready, cx);
                    t::PICTURE_COPIED
                }
                Err(e) => {
                    tracing::warn!("a picture was not copied: {e:#}");
                    t::PICTURE_NOT_COPIED
                }
            };
            overlay::toast(cx.t(said), cx);
        });
    })
    .detach();
}

/// Text copied meanwhile is not replaced by a picture that was still coming.
pub fn text_was_copied() {
    LAST.fetch_add(1, Ordering::Relaxed);
}

fn prepare(bytes: Vec<u8>) -> Result<Ready> {
    let picture = turbocord_ui::media::whole(&bytes)?;
    // Windows holds it in several ways at once: one that moves still does where that is understood.
    let moves = cfg!(windows) && image::guess_format(&bytes)? == image::ImageFormat::Gif;
    // Everywhere else a single one is given, and every program reads this one. What was hidden in the file, such
    // as the place where a photograph was taken, does not follow.
    let image = if moves {
        Image::from_bytes(ImageFormat::Gif, bytes)
    } else {
        Image::from_bytes(ImageFormat::Png, png(&picture)?)
    };
    Ok(Ready {
        image,
        #[cfg(windows)]
        bitmap: bitmap(&picture),
        #[cfg(target_os = "linux")]
        picture,
    })
}

/// What is in the clipboard. Another program may hold it for an instant, such as the history of Windows when a
/// picture of the screen was just taken: it is asked again, for a twentieth of a second at most.
pub fn read(cx: &App) -> Option<ClipboardItem> {
    let mut tries = if cfg!(windows) { 6 } else { 1 };
    loop {
        let item = cx.read_from_clipboard();
        tries -= 1;
        if item.is_some() || tries == 0 {
            return item;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A picture as another program gave it, in a format that everybody can see in a message. Pictures of the screen
/// come as bitmaps on Windows.
pub fn readable(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut picture = turbocord_ui::media::whole(bytes)?;
    // Some programs leave a transparency that they do not use, and nothing would be seen.
    if picture.pixels().all(|pixel| pixel.0[3] == 0) {
        picture.pixels_mut().for_each(|pixel| pixel.0[3] = 255);
    }
    png(&picture)
}

fn png(picture: &RgbaImage) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    let encoder = PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive);
    encoder.write_image(picture, picture.width(), picture.height(), image::ExtendedColorType::Rgba8)?;
    Ok(png)
}

/// Where the clipboard can be filled from here, which takes a while for a large picture. Otherwise, what is left
/// to do in the window is given back.
fn put_aside(ready: Ready) -> Option<Ready> {
    #[cfg(target_os = "linux")]
    {
        let picture = &ready.picture;
        let image = arboard::ImageData {
            width: picture.width() as usize,
            height: picture.height() as usize,
            bytes: picture.as_raw().into(),
        };
        let mut place = LINUX.lock();
        let open = || arboard::Clipboard::new().map(|clipboard| place.insert(clipboard).set_image(image));
        match open().and_then(|done| done) {
            Ok(()) => return None,
            // It can still be pasted in this window.
            Err(e) => tracing::warn!("other programs will not have the picture: {e}"),
        }
    }
    Some(ready)
}

fn put(ready: &Ready, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_image(&ready.image));
    #[cfg(windows)]
    if let Err(e) = add_bitmap(&ready.bitmap) {
        // Most programs have what they need without it.
        tracing::warn!("no bitmap in the clipboard: {e}");
    }
}

/// Beside what is in the clipboard already.
#[cfg(windows)]
fn add_bitmap(bitmap: &[u8]) -> Result<(), clipboard_win::ErrorCode> {
    let _open = clipboard_win::Clipboard::new_attempts(10)?;
    clipboard_win::raw::set_without_clear(clipboard_win::formats::CF_DIB, bitmap)
}

/// A device-independent bitmap: a header of 40 bytes, then lines from the bottom to the top. It knows nothing of
/// transparency, which becomes white.
#[cfg(any(windows, test))]
fn bitmap(picture: &RgbaImage) -> Vec<u8> {
    let (width, height) = picture.dimensions();
    let size = width * height * 4;
    let mut bitmap = Vec::with_capacity(40 + size as usize);
    // Its size, those of the picture, one plane of 32 bits, no compression, then what may stay at zero.
    for part in [40, width, height, 1 | 32 << 16, 0, size, 0, 0, 0, 0] {
        bitmap.extend(part.to_le_bytes());
    }
    for row in picture.rows().rev() {
        for image::Rgba([red, green, blue, alpha]) in row {
            let over = |c: &u8| ((u32::from(*c) * u32::from(*alpha) + 255 * (255 - u32::from(*alpha))) / 255) as u8;
            bitmap.extend([over(blue), over(green), over(red), 0]);
        }
    }
    bitmap
}

#[cfg(test)]
mod tests {
    use super::{RgbaImage, bitmap, png, prepare, readable};
    use image::Rgba;

    fn picture() -> RgbaImage {
        // Red above, then half of blue.
        RgbaImage::from_fn(3, 2, |_, y| if y == 0 { Rgba([255, 0, 0, 255]) } else { Rgba([0, 0, 255, 128]) })
    }

    #[test]
    fn a_picture_is_ready_for_every_program() {
        let ready = prepare(png(&picture()).unwrap()).unwrap();
        assert_eq!(turbocord_ui::media::whole(ready.image.bytes()).unwrap(), picture(), "the same one");
        assert!(prepare(b"no picture".to_vec()).is_err());
    }

    #[test]
    fn old_programs_get_a_bitmap() {
        let bitmap = bitmap(&picture());
        assert_eq!(bitmap.len(), 40 + 3 * 2 * 4);
        assert_eq!(bitmap[..16], [40, 0, 0, 0, 3, 0, 0, 0, 2, 0, 0, 0, 1, 0, 32, 0]);
        assert_eq!(bitmap[40..44], [255, 127, 127, 0], "the last line first, over white");
        assert_eq!(bitmap[52..56], [0, 0, 255, 0]);
    }

    #[test]
    fn a_picture_of_the_screen_can_be_sent() {
        // As Windows gives it, once GPUI put the header of a file before it.
        let plain = bitmap(&picture());
        // The key for that says besides where each colour is.
        let mut masks = plain.clone();
        masks[16] = 3;
        let places = [0x00ff_0000_u32, 0xff00, 0xff].map(u32::to_le_bytes).concat();
        masks.splice(40..40, places);
        for (bitmap, pixels) in [(plain, 54), (masks, 66)] {
            let mut file = b"BM".to_vec();
            for part in [14 + bitmap.len() as u32, 0, pixels] {
                file.extend(part.to_le_bytes());
            }
            file.extend(&bitmap);
            let png = readable(&file).unwrap();
            assert_eq!(image::guess_format(&png).unwrap(), image::ImageFormat::Png);
            let sent = turbocord_ui::media::whole(&png).unwrap();
            assert_eq!((sent.dimensions(), sent.get_pixel(0, 0).0), ((3, 2), [255, 0, 0, 255]), "{pixels}");
            assert_eq!(sent.get_pixel(0, 1).0, [127, 127, 255, 255], "the lines are in order");
        }

        // Nothing of it would be seen.
        let clear = RgbaImage::from_pixel(2, 2, Rgba([10, 20, 30, 0]));
        let sent = readable(&super::png(&clear).unwrap()).unwrap();
        assert_eq!(turbocord_ui::media::whole(&sent).unwrap().get_pixel(0, 0).0, [10, 20, 30, 255]);
        assert!(readable(b"no picture").is_err());
    }

    /// With the clipboard of the computer, which it replaces: only when asked to.
    #[cfg(windows)]
    #[test]
    #[ignore = "it takes the clipboard"]
    fn windows_has_both() {
        use clipboard_win::{Clipboard, formats::CF_DIB, raw};
        let ready = prepare(png(&picture()).unwrap()).unwrap();
        {
            let _open = Clipboard::new_attempts(10).unwrap();
            raw::empty().unwrap();
            let name = raw::register_format("PNG").unwrap().get();
            raw::set_without_clear(name, ready.image.bytes()).unwrap();
        }
        super::add_bitmap(&ready.bitmap).unwrap();
        let _open = Clipboard::new_attempts(10).unwrap();
        let mut read = Vec::new();
        raw::get_vec(CF_DIB, &mut read).unwrap();
        assert_eq!(read[..ready.bitmap.len()], ready.bitmap);
        assert!(raw::is_format_avail(raw::register_format("PNG").unwrap().get()), "it is still there");
    }
}
