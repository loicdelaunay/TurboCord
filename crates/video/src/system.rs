//! The screens, cameras and codecs of this computer, and the process that decodes.

use crate::{
    Backend, Codec, Codecs, Controls, Error, Host, Image, Missing, Offers, OpenH264, Recording, Result, Settings,
    Source, Viewer, Watching, openh264,
};
use std::{ffi::OsStr, path::PathBuf, process};

/// First argument of a process that decodes. The version follows: a program that was replaced on
/// the disk meanwhile must not be spoken to.
const DECODE_FLAG: &str = "--turbocord-decode-video";

/// The devices of this computer. Opens nothing by itself.
pub struct System {
    /// Started again to decode. It must call [`run_decoder`] first thing in `main`.
    #[expect(dead_code, reason = "step 6 of docs/VOICE.md starts it")]
    program: PathBuf,
    codec: OpenH264,
}

impl System {
    pub fn new(program: PathBuf, codec: OpenH264) -> Self {
        Self { program, codec }
    }
}

/// The program that is running, to be started again as a decoder. On Linux it is the very file
/// that runs, even when an update or a package replaced it since.
pub fn this_program() -> PathBuf {
    if cfg!(target_os = "linux") {
        return "/proc/self/exe".into();
    }
    // Without a path, decoding fails and says so: nothing else depends on it.
    std::env::current_exe().unwrap_or_default()
}

/// Turns this process into a decoder and never returns when it was started as one. Does nothing
/// otherwise. Before anything else in `main`: this process is about to read what strangers send.
pub fn run_decoder() {
    if std::env::args_os().nth(1).as_deref() == Some(OsStr::new(DECODE_FLAG)) {
        // Step 6 of docs/VOICE.md: open the codec, give up every right, then read.
        process::exit(2)
    }
}

/// Finds nothing yet: everything here is for steps 6 to 8 of docs/VOICE.md.
impl Backend for System {
    fn offers(&self) -> Result<Offers> {
        Err(Error::Unsupported)
    }

    fn preview(&self, _: &Source, _: (u32, u32)) -> Result<Image> {
        Err(Error::Unsupported)
    }

    fn codecs(&self) -> Codecs {
        let codec = || match openh264::BUILD {
            Some(_) if self.codec.is_installed() => Codec::OpenH264,
            Some(_) => Codec::None(Missing::NotDownloaded),
            None => Codec::None(Missing::Impossible),
        };
        Codecs { encode: codec(), decode: codec() }
    }

    fn record(&self, _: Source, _: Settings, _: Controls, _: Box<dyn Host>) -> Result<Box<dyn Recording>> {
        Err(Error::Unsupported)
    }

    fn watch(&self, _: Box<dyn Viewer>) -> Result<Box<dyn Watching>> {
        Err(Error::Unsupported)
    }
}
