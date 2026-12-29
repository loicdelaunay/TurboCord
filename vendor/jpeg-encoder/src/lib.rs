//! Stands for `jpeg-encoder`, which `moq-video` needs to be built and we never call. See README.md.

use std::{error, fmt};

pub enum ColorType {
    Rgba,
}

pub struct Encoder;

#[derive(Debug)]
pub struct Unavailable;

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("this program makes no JPEG")
    }
}

impl error::Error for Unavailable {}

impl Encoder {
    pub fn new(_: &mut Vec<u8>, _quality: u8) -> Self {
        Self
    }

    pub fn encode(self, _: &[u8], _width: u16, _height: u16, _: ColorType) -> Result<(), Unavailable> {
        Err(Unavailable)
    }
}
