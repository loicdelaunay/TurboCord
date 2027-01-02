//! Videos, as H.264 in an MP4 file: every program and every phone plays it. Encoders are large, and those of the
//! system use the graphics card: nothing of them comes with the program.

#[cfg(not(windows))]
mod ffmpeg;
// In the tests of Linux as well, where what does not need macOS is tried.
#[cfg(any(target_os = "macos", all(test, not(windows))))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod mac;
#[cfg(windows)]
mod windows;

use crate::{Control, Done, Failure, Level, Wish, output};
#[cfg(not(any(windows, target_os = "macos")))]
use ffmpeg as tool;
#[cfg(target_os = "macos")]
use mac as tool;
use std::path::Path;
#[cfg(windows)]
use windows as tool;

/// Of the sound of a video, in bits per second.
const SOUND: u32 = 96_000;
/// The least that can be looked at, for the picture.
const LOWEST: f64 = 70_000.0;

/// What a video is, as far as it is known.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct About {
    pub seconds: f64,
    /// Upright.
    pub size: (u32, u32),
}

/// What it becomes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Plan {
    /// In bits per second, without the sound.
    pub bitrate: u32,
    /// The smallest side at most.
    pub side: u32,
    pub size: (u32, u32),
}

/// Whether this computer can encode videos.
pub fn is_available() -> bool {
    tool::is_available()
}

pub fn shrink(path: &Path, wish: &Wish, folder: &Path, control: &Control) -> Result<Done, Failure> {
    if !is_available() {
        return Err(Failure::NoTool);
    }
    let about = tool::about(path)?;
    let own = path.metadata()?.len() as f64 * 8.0 / about.seconds;
    let mut plan = plan(about, own, wish).ok_or(Failure::TooLarge)?;
    for _ in 0..4 {
        // Closed: another program writes it.
        let file = output(folder, "mp4")?.into_temp_path();
        tool::encode(path, &file, &about, &plan, control)?;
        let done = Done::closed(file, "mp4")?;
        if done.size == 0 {
            return Err(Failure::Broken("nothing was written".into()));
        }
        let Some(limit) = wish.limit.filter(|limit| done.size > *limit) else { return Ok(done) };
        // Encoders do not keep their word to the byte.
        let less = f64::from(plan.bitrate) * limit as f64 / done.size as f64 * 0.9;
        plan = self::with(about, less, wish).ok_or(Failure::TooLarge)?;
    }
    Err(Failure::TooLarge)
}

/// `own` is what the whole file takes now, in bits per second.
fn plan(about: About, own: f64, wish: &Wish) -> Option<Plan> {
    // Of each pixel, thirty times a second.
    let detail = match wish.level {
        Level::Light => 0.035,
        Level::Balanced => 0.065,
        Level::High => 0.11,
    };
    let (width, height) = crate::picture::fit(about.size, wish.side);
    let wanted = f64::from(width) * f64::from(height) * 30.0 * detail;
    let sound = f64::from(SOUND);
    let allowed = wish.limit.map_or(f64::MAX, |limit| limit as f64 * 8.0 * 0.94 / about.seconds - sound);
    // More than there is would only take room.
    with(about, wanted.min(allowed).min((own * 0.8 - sound).max(LOWEST)), wish)
}

fn with(about: About, bitrate: f64, wish: &Wish) -> Option<Plan> {
    if bitrate < LOWEST {
        return None;
    }
    // Few details that are right, rather than many that are not.
    let enough = match bitrate {
        ..350_000.0 => 360,
        ..1_000_000.0 => 480,
        ..2_500_000.0 => 720,
        ..6_000_000.0 => 1080,
        _ => 2160,
    };
    let own = about.size.0.min(about.size.1);
    let side = wish.side.unwrap_or(u32::MAX).min(enough).min(own);
    let (width, height) = crate::picture::fit(about.size, Some(side));
    // Encoders only know even ones.
    let size = ((width / 2 * 2).max(2), (height / 2 * 2).max(2));
    Some(Plan { bitrate: bitrate as u32, side, size })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Source};

    const MEGA: u64 = 1 << 20;

    #[test]
    fn a_plan_keeps_to_the_limit() {
        let about = About { seconds: 60.0, size: (1920, 1080) };
        let wish = |limit| Wish { limit, ..Default::default() };
        let free = plan(about, 20e6, &wish(None)).unwrap();
        assert_eq!((free.side, free.size), (1080, (1920, 1080)));
        let tight = plan(about, 20e6, &wish(Some(10 * MEGA))).unwrap();
        assert!(f64::from(tight.bitrate + SOUND) * 60.0 / 8.0 < 10.0 * MEGA as f64, "{tight:?}");
        assert_eq!(tight.size, (1280, 720));
        // Upright, and with sides that are even.
        let phone = About { seconds: 10.0, size: (1080, 2340) };
        let small = plan(phone, 20e6, &Wish { side: Some(481), ..wish(None) }).unwrap();
        assert_eq!(small.size, (480, 1040));
        // An hour does not fit in so little, and what is light already is not made heavier.
        assert_eq!(plan(About { seconds: 3600.0, ..about }, 20e6, &wish(Some(10 * MEGA))), None);
        assert!(plan(about, 1e6, &wish(None)).unwrap().bitrate < 800_000);
    }

    /// A real one, with what this computer has: three seconds of a test card, with a tone.
    #[test]
    fn a_video_gets_lighter() {
        if !is_available() {
            // Nothing can be said of it here, unless someone counts on it.
            assert!(std::env::var_os("TURBOCORD_TEST_VIDEOS").is_none(), "no encoder of videos");
            return;
        }
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/card.mp4");
        let about = tool::about(&path).unwrap();
        assert!((about.seconds - 3.0).abs() < 0.2 && about.size == (640, 360), "{about:?}");
        let (folder, control) = (tempfile::tempdir().unwrap(), Control::default());
        let (source, own) = (Source::File(path.clone()), path.metadata().unwrap().len());
        let wish = Wish { limit: Some(own / 2), ..Default::default() };
        let done = crate::shrink(&source, Kind::Video, &wish, folder.path(), &control).unwrap();
        assert!(done.size <= own / 2, "{} of {own}", done.size);
        let after = tool::about(&done.file).unwrap();
        assert!((after.seconds - 3.0).abs() < 0.3 && after.size.0 <= 640, "{after:?}");
        assert!(control.progress() > 0.5, "{}", control.progress());
        // The sound is still there.
        assert!(turbocord_audio::convert::length(&done.file).unwrap().as_secs_f32() > 2.5);

        assert!(matches!(
            crate::shrink(&source, Kind::Video, &Wish { limit: Some(2000), ..wish }, folder.path(), &control),
            Err(Failure::TooLarge)
        ));
        let words = folder.path().join("words.mp4");
        std::fs::write(&words, "words").unwrap();
        let broken = crate::shrink(&Source::File(words), Kind::Video, &Wish::default(), folder.path(), &control);
        assert!(matches!(broken, Err(Failure::Unreadable | Failure::Broken(_))));
        control.stop();
        let stopped = crate::shrink(&source, Kind::Video, &Wish::default(), folder.path(), &control);
        assert!(matches!(stopped, Err(Failure::Stopped)));
    }
}
