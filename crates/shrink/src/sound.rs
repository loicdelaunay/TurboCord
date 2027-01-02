//! Sounds, as Opus.

use crate::{Control, Done, Failure, Level, Wish, output};
use std::{io::BufWriter, path::Path};
use turbocord_audio::convert::{ConvertError, HIGHEST, LOWEST, length, to_opus};

impl From<ConvertError> for Failure {
    fn from(e: ConvertError) -> Self {
        match e {
            ConvertError::Unreadable => Self::Unreadable,
            ConvertError::Stopped => Self::Stopped,
            ConvertError::Io(e) => Self::Io(e),
            ConvertError::Encoder(e) => Self::Broken(e),
        }
    }
}

pub fn shrink(path: &Path, wish: &Wish, folder: &Path, control: &Control) -> Result<Done, Failure> {
    let seconds = length(path)?.as_secs_f64().max(0.1);
    let wanted: u32 = match wish.level {
        Level::Light => 48_000,
        Level::Balanced => 96_000,
        Level::High => 160_000,
    };
    // Its pages take some room too, and some moments are harder than others.
    let allowed = wish.limit.map_or(f64::MAX, |limit| limit as f64 * 8.0 * 0.95 / seconds);
    let mut bitrate = wanted.min(allowed.min(f64::from(HIGHEST)) as u32);
    loop {
        if bitrate < LOWEST {
            return Err(Failure::TooLarge);
        }
        let file = output(folder, "ogg")?;
        let follow = |heard: std::time::Duration| control.reached((heard.as_secs_f64() / seconds) as f32).is_ok();
        to_opus(path, BufWriter::new(file.as_file()), bitrate, follow)?;
        let done = Done::new(file, "ogg")?;
        match wish.limit {
            Some(limit) if done.size > limit => {
                bitrate = (f64::from(bitrate) * limit as f64 / done.size as f64 * 0.95) as u32
            }
            _ => return Ok(done),
        }
    }
}
