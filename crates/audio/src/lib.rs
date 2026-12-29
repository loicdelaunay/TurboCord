//! Sound of a call: devices, cleaning, Opus, one buffer per person against the delays of the
//! network, mixing. It knows no network: it hands encoded frames to a [`Host`], and is given
//! those of the others through a [`Playback`].
//!
//! Not written yet: these are the types and signatures that `turbocord-core` relies on.

#![expect(unused_variables, reason = "bodies are still to come")]

mod device;
mod engine;
pub mod synthetic;

pub use device::{Backend, Device, DeviceId, Devices, Format, Input, OpenDevice, Output, system};
pub use engine::{
    Activation, Controls, Cue, DeviceState, Encoded, Engine, Event, Host, Levels, Noise, Playback, Received, Settings,
    Source,
};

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
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
