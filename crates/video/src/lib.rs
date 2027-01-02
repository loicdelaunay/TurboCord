//! Pictures of a call: screens, windows and cameras, H.264 both ways, conversion. It knows no
//! network: it hands encoded pictures to a [`Host`], and is given those of the others through a
//! [`Watching`]. Nothing of the crates it uses shows in its signatures.
//!
//! - [`System`]: the devices of this computer. `record` captures and encodes, on a thread for each
//!   capture; `watch` has each video decoded by a process of its own, which has given up its rights.
//! - [`synthetic`]: invented ones, for tests.
//!
//! See `docs/VOICE.md`.

mod backend;
#[cfg(any(test, feature = "testing"))]
pub mod numbered;
pub mod openh264;
mod picture;
mod record;
pub mod synthetic;
mod system;
#[cfg(feature = "testing")]
pub mod testing;
mod types;
mod watch;

pub use backend::{Backend, Host, Recording, Viewer, Watching};
pub use openh264::OpenH264;
pub use picture::fit;
pub use system::{System, run_decoder, this_program};
pub use types::{
    Codec, Codecs, Content, Controls, Encoded, Event, Format, Image, Missing, Offer, Offers, Received, Settings,
    Source, SourceId, ViewerEvent,
};

/// Of every timestamp, per second. They wrap.
pub const CLOCK: u32 = 90_000;
/// Qualities of one video, sent side by side. 0 is the best.
pub const MAX_LAYERS: usize = 2;
/// The largest encoded picture, both ways. Several seconds of a stream at its usual rate.
pub const MAX_ENCODED: usize = 1 << 20;
/// The largest picture that is decoded, whatever its shape: 3840 × 2160.
pub const MAX_PIXELS: u32 = 3840 * 2160;

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum Error {
    /// The screen, window or camera is not there.
    #[error("no such source")]
    NoSource,
    #[error("access refused by the system")]
    Refused,
    /// The desktop asked which screen to share, and the user closed the question. Nothing to say.
    #[error("nothing was chosen")]
    Cancelled,
    #[error("the camera is used by another program")]
    Busy,
    /// The window was closed, the camera unplugged, or the user stopped the capture from the desktop.
    #[error("the source went away")]
    Lost,
    #[error("no H.264 codec")]
    NoCodec(Missing),
    /// What someone sends stopped the decoder again and again.
    #[error("this video cannot be decoded")]
    Undecodable,
    /// Not on this system, or on this version of it.
    #[error("not supported by this system")]
    Unsupported,
    #[error("the system does not answer")]
    NoAnswer,
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
