use crate::{Backend, DeviceId, Devices, Error, Input, OpenDevice, Output, Result};

/// A system we know nothing of.
pub struct System;

impl Backend for System {
    fn devices(&mut self) -> Result<Devices> {
        Ok(Devices::default())
    }

    fn open_input(&mut self, _: Option<&DeviceId>, _: Box<dyn Input>) -> Result<Box<dyn OpenDevice>> {
        Err(Error::NoDevice)
    }

    fn open_output(&mut self, _: Option<&DeviceId>, _: Box<dyn Output>) -> Result<Box<dyn OpenDevice>> {
        Err(Error::NoDevice)
    }
}
