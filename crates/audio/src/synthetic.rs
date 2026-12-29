//! Devices that only exist in memory, at the pace of real ones, for tests without a sound card:
//! here, and of whole calls in `turbocord-core`.

use crate::{Backend, DeviceId, Devices, Input, OpenDevice, Output, Result};
use std::time::Duration;

/// A microphone that hears one tone, and a speaker that a test can listen to.
pub struct Synthetic {
    _private: (),
}

/// Listens to the speaker of a [`Synthetic`].
#[derive(Clone)]
pub struct Ear {
    _private: (),
}

impl Synthetic {
    /// `tone` in hertz, one per person to tell them apart. `None` for a computer without a microphone.
    pub fn new(tone: Option<f32>) -> (Self, Ear) {
        todo!()
    }
}

impl Ear {
    /// How loud a tone was in the last moments played, in decibels, 0 being the loudest.
    pub fn level(&self, tone: f32, during: Duration) -> f32 {
        todo!()
    }

    /// The share of the last moments played, from 0 to 1, that is not the given tones: sound made
    /// up to fill gaps, or noise.
    pub fn invented(&self, tones: &[f32], during: Duration) -> f32 {
        todo!()
    }
}

impl Backend for Synthetic {
    fn devices(&mut self) -> Result<Devices> {
        todo!()
    }

    fn open_input(&mut self, device: Option<&DeviceId>, input: Box<dyn Input>) -> Result<Box<dyn OpenDevice>> {
        todo!()
    }

    fn open_output(&mut self, device: Option<&DeviceId>, output: Box<dyn Output>) -> Result<Box<dyn OpenDevice>> {
        todo!()
    }
}
