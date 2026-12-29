use super::{alsa, pulse};
use crate::{Backend, DeviceId, Devices, Input, OpenDevice, Output, Result};

/// The sound server of the desktop, PulseAudio or PipeWire which speaks its language, and the
/// sound cards themselves where there is none. Neither is needed for the application to start.
pub struct System;

impl Backend for System {
    fn devices(&mut self) -> Result<Devices> {
        match pulse::Link::open() {
            Ok(link) => link.devices(),
            Err(_) => Ok(alsa::devices()),
        }
    }

    fn open_input(&mut self, device: Option<&DeviceId>, input: Box<dyn Input>) -> Result<Box<dyn OpenDevice>> {
        match pulse::Link::open() {
            Ok(link) => link.record(device, input),
            Err(_) => alsa::record(device, input),
        }
    }

    fn open_output(&mut self, device: Option<&DeviceId>, output: Box<dyn Output>) -> Result<Box<dyn OpenDevice>> {
        match pulse::Link::open() {
            Ok(link) => link.play(device, output),
            Err(_) => alsa::play(device, output),
        }
    }
}
