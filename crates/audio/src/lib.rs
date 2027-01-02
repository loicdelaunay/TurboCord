//! Sound of a call: devices, cleaning, Opus, one buffer per person against the delays of the
//! network, mixing. It knows no network: it hands encoded frames to a [`Host`], and is given
//! those of the others through a [`Playback`].

mod clip;
pub mod convert;
mod cue;
mod decoder;
mod device;
mod engine;
pub mod file;
mod limiter;
mod microphone;
mod mixer;
mod opener;
mod pace;
mod port;
mod priority;
mod record;
mod resample;
mod run;
pub mod share;
pub mod synthetic;
mod system;
mod words;

pub use clip::{Clip, ClipError, Track};
pub use device::{Backend, Device, DeviceId, Devices, Format, Input, OpenDevice, Output, system};
pub use engine::{
    Activation, Controls, Cue, DeviceState, Encoded, Engine, Event, Host, Levels, Measures, Noise, Playback, Received,
    Ring, Settings, Source,
};
pub use record::{Progress, RecordState, Recorded, Recorder};
pub use words::{Said, Sentences, WORDS_RATE};

/// Samples per second, everywhere past the devices.
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples in a frame of 20 ms, for each channel.
pub const FRAME: usize = 960;
/// Of a volume: four times the amplitude, 400 %.
pub const MAX_VOLUME: f32 = 4.0;

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum Error {
    #[error("no such device")]
    NoDevice,
    /// By the system. On some, a refused microphone only gives silence.
    #[error("access refused by the system")]
    Refused,
    #[error("the device is used by another program")]
    Busy,
    /// Unplugged, or the sound server stopped.
    #[error("the device went away")]
    Lost,
    /// It may still, later.
    #[error("the sound system does not answer")]
    NoAnswer,
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// 0 is a tone as loud as it can be, and nothing goes above.
fn decibels(level: f32) -> f32 {
    (20.0 * level.max(1e-5).log10()).min(0.0)
}

/// The amplitude of the tone that would be as strong.
fn loudness(samples: impl ExactSizeIterator<Item = f32>) -> f32 {
    let count = samples.len().max(1) as f32;
    (2.0 * samples.map(|sample| sample * sample).sum::<f32>() / count).sqrt()
}
