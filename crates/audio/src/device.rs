use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// Names a device across restarts, to be saved. Never shown.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceId(pub String);

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Device {
    pub id: DeviceId,
    /// As the system calls it.
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Devices {
    pub inputs: Vec<Device>,
    pub outputs: Vec<Device>,
}

/// How samples are laid out: channels one after the other, for each instant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Format {
    pub channels: u16,
    pub rate: u32,
}

/// The devices of the computer, or invented ones for tests.
///
/// Every call can block, forever with some sound servers: only the thread of the engine makes
/// them, or one that may be left behind. A stream stays on the thread that opened it.
pub trait Backend: Send {
    /// To be read when the settings are open, not watched.
    fn devices(&mut self) -> Result<Devices>;

    /// `None` is the default device, followed when the user chooses another one. A device that is
    /// not there gives [`Error::NoDevice`]: the engine then takes the default one. Never what a
    /// speaker plays: some systems offer it as a microphone, and it would send others to themselves.
    fn open_input(&mut self, device: Option<&DeviceId>, input: Box<dyn Input>) -> Result<Box<dyn OpenDevice>>;

    fn open_output(&mut self, device: Option<&DeviceId>, output: Box<dyn Output>) -> Result<Box<dyn OpenDevice>>;
}

/// Is given what a microphone hears, on a thread of the system: it must neither block nor allocate.
pub trait Input: Send {
    fn heard(&mut self, format: Format, samples: &[f32]);
    /// The last call: the device has to be opened again.
    fn failed(&mut self, error: Error);
}

/// Fills what a speaker plays, under the same conditions. The number of samples asked for changes
/// from one call to the next.
pub trait Output: Send {
    fn fill(&mut self, format: Format, samples: &mut [f32]);

    /// Whether as much as last time can be asked for without making a hole. Real devices do not
    /// wait: only invented ones ask.
    fn ready(&self) -> bool {
        true
    }

    fn failed(&mut self, error: Error);
}

/// Closes when dropped.
pub trait OpenDevice {
    /// The device really in use, which may not be the one that was asked for.
    fn name(&self) -> &str;

    /// Asked every few seconds: whether another device should be opened instead, because it became
    /// the default one and the system does not move sound by itself.
    fn outdated(&mut self) -> bool {
        false
    }
}

/// The devices of this computer. Opens nothing by itself.
pub fn system() -> Box<dyn Backend> {
    Box::new(crate::system::System)
}
