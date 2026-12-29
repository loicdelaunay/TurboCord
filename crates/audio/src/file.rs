//! A file for a microphone and another for speakers, at the pace of real devices: to try a call
//! with a real voice on a computer without a sound card, and to listen to the result.

use crate::{
    Backend, DeviceId, Devices, Error, Format, Input, OpenDevice, Output, Result, SAMPLE_RATE,
    pace::{self, Ask},
};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use std::path::{Path, PathBuf};

/// Both are WAV files.
pub struct Files {
    /// Heard once, then followed by silence.
    pub microphone: Option<PathBuf>,
    /// Written again from the start each time the speakers are opened.
    pub speakers: Option<PathBuf>,
}

fn wrong(error: impl std::fmt::Display) -> Error {
    Error::Other(error.to_string())
}

fn read(path: &Path) -> Result<(Format, Vec<f32>)> {
    let mut reader = WavReader::open(path).map_err(wrong)?;
    let spec = reader.spec();
    let samples: Result<Vec<f32>, hound::Error> = match spec.sample_format {
        SampleFormat::Float => reader.samples::<f32>().collect(),
        SampleFormat::Int => {
            let full = 2f32.powi(i32::from(spec.bits_per_sample) - 1);
            reader.samples::<i32>().map(|sample| sample.map(|sample| sample as f32 / full)).collect()
        }
    };
    Ok((Format { channels: spec.channels, rate: spec.sample_rate }, samples.map_err(wrong)?))
}

impl Backend for Files {
    fn devices(&mut self) -> Result<Devices> {
        Ok(Devices::default())
    }

    fn open_input(&mut self, _: Option<&DeviceId>, mut input: Box<dyn Input>) -> Result<Box<dyn OpenDevice>> {
        let path = self.microphone.as_deref().ok_or(Error::NoDevice)?;
        let (format, samples) = read(path)?;
        let size = usize::from(format.channels) * format.rate as usize / 100;
        let mut at = 0;
        pace::start(path.display().to_string(), move |ask| {
            if ask == Ask::Ready {
                return true;
            }
            let mut period = vec![0.0; size];
            let part = &samples[at.min(samples.len())..(at + size).min(samples.len())];
            period[..part.len()].copy_from_slice(part);
            at += size;
            input.heard(format, &period);
            true
        })
    }

    fn open_output(&mut self, _: Option<&DeviceId>, mut output: Box<dyn Output>) -> Result<Box<dyn OpenDevice>> {
        let path = self.speakers.as_deref().ok_or(Error::NoDevice)?;
        let spec =
            WavSpec { channels: 2, sample_rate: SAMPLE_RATE, bits_per_sample: 16, sample_format: SampleFormat::Int };
        let mut writer = WavWriter::create(path, spec).map_err(wrong)?;
        // It completes the file by itself when it is dropped.
        pace::start(path.display().to_string(), move |ask| {
            if ask == Ask::Ready {
                return output.ready();
            }
            let mut period = [0.0; 960];
            output.fill(Format { channels: 2, rate: SAMPLE_RATE }, &mut period);
            for sample in period {
                if let Err(error) = writer.write_sample((sample * 32767.0) as i16) {
                    output.failed(wrong(error));
                    return false;
                }
            }
            true
        })
    }
}
