//! Windows and macOS, through `cpal`.

use crate::{Device, DeviceId, Devices, Error, Format, Input, OpenDevice, Output, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Data, ErrorKind, FromSample, SampleFormat, SizedSample, SupportedStreamConfig};
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;

/// A system that takes longer is stuck.
const PATIENCE: Duration = Duration::from_secs(5);

pub struct System;

impl crate::Backend for System {
    fn devices(&mut self) -> Result<Devices> {
        let host = cpal::default_host();
        let list = |devices: Vec<cpal::Device>, default: Option<cpal::Device>| {
            let default = default.and_then(|device| identifier(&device));
            devices
                .iter()
                .filter_map(|device| {
                    let id = identifier(device)?;
                    Some(Device { name: name(device), is_default: default.as_ref() == Some(&id), id })
                })
                .collect()
        };
        Ok(Devices {
            inputs: list(host.input_devices().map_err(error)?.collect(), host.default_input_device()),
            outputs: list(host.output_devices().map_err(error)?.collect(), host.default_output_device()),
        })
    }

    fn open_input(&mut self, wanted: Option<&DeviceId>, input: Box<dyn Input>) -> Result<Box<dyn OpenDevice>> {
        let host = cpal::default_host();
        // Only among microphones: given a speaker, cpal would record what it plays.
        let device = match wanted {
            Some(wanted) => find(host.input_devices().map_err(error)?, wanted),
            None => host.default_input_device(),
        }
        .ok_or(Error::NoDevice)?;
        // The rate the device has: on macOS another one would change it for every program.
        let config = device.default_input_config().map_err(error)?;
        let format = Format { channels: config.channels(), rate: config.sample_rate() };
        let input = Arc::new(Mutex::new(input));
        let failing = input.clone();
        let mut samples = Vec::new();
        let stream = device
            .build_input_stream_raw(
                config.config(),
                config.sample_format(),
                move |data, _| {
                    if read(data, &mut samples) {
                        input.lock().heard(format, &samples);
                    }
                },
                move |failure| {
                    if is_fatal(&failure) {
                        failing.lock().failed(error(failure));
                    }
                },
                Some(PATIENCE),
            )
            .map_err(error)?;
        known(&config)?;
        stream.play().map_err(error)?;
        let follows = wanted.is_none().then(|| identifier(&device)).flatten();
        Ok(Box::new(Stream { name: name(&device), follows, _stream: stream }))
    }

    fn open_output(&mut self, wanted: Option<&DeviceId>, output: Box<dyn Output>) -> Result<Box<dyn OpenDevice>> {
        let host = cpal::default_host();
        let device = match wanted {
            Some(wanted) => find(host.output_devices().map_err(error)?, wanted),
            None => host.default_output_device(),
        }
        .ok_or(Error::NoDevice)?;
        let config = device.default_output_config().map_err(error)?;
        let format = Format { channels: config.channels(), rate: config.sample_rate() };
        let output = Arc::new(Mutex::new(output));
        let failing = output.clone();
        let mut samples = Vec::new();
        let stream = device
            .build_output_stream_raw(
                config.config(),
                config.sample_format(),
                move |data, _| {
                    samples.clear();
                    samples.resize(data.len(), 0.0);
                    output.lock().fill(format, &mut samples);
                    write(data, &samples);
                },
                move |failure| {
                    if is_fatal(&failure) {
                        failing.lock().failed(error(failure));
                    }
                },
                Some(PATIENCE),
            )
            .map_err(error)?;
        known(&config)?;
        stream.play().map_err(error)?;
        // The stream follows the default device by itself, or ends when it changes.
        Ok(Box::new(Stream { name: name(&device), follows: None, _stream: stream }))
    }
}

struct Stream {
    name: String,
    /// The default device when it was opened, if that is what was wanted.
    follows: Option<DeviceId>,
    _stream: cpal::Stream,
}

impl OpenDevice for Stream {
    fn name(&self) -> &str {
        &self.name
    }

    fn outdated(&mut self) -> bool {
        self.follows.as_ref().is_some_and(|follows| {
            let default = cpal::default_host().default_input_device();
            default.and_then(|device| identifier(&device)).is_some_and(|default| default != *follows)
        })
    }
}

fn find(devices: impl Iterator<Item = cpal::Device>, wanted: &DeviceId) -> Option<cpal::Device> {
    devices.into_iter().find(|device| identifier(device).as_ref() == Some(wanted))
}

fn identifier(device: &cpal::Device) -> Option<DeviceId> {
    device.id().ok().map(|id| DeviceId(id.to_string()))
}

fn name(device: &cpal::Device) -> String {
    device.description().map_or_else(|_| "?".into(), |description| description.name().to_owned())
}

/// Whether [`read`] and [`write`] can do something with it.
fn known(config: &SupportedStreamConfig) -> Result<()> {
    match config.sample_format() {
        SampleFormat::F32 | SampleFormat::I16 | SampleFormat::I32 | SampleFormat::U16 => Ok(()),
        format => Err(Error::Other(format!("unknown sample format {format}"))),
    }
}

fn read(data: &Data, samples: &mut Vec<f32>) -> bool {
    fn copy<T: SizedSample>(data: &Data, samples: &mut Vec<f32>) -> bool
    where
        f32: FromSample<T>,
    {
        let Some(data) = data.as_slice::<T>() else { return false };
        samples.clear();
        samples.extend(data.iter().map(|sample| f32::from_sample_(*sample)));
        true
    }
    match data.sample_format() {
        SampleFormat::F32 => copy::<f32>(data, samples),
        SampleFormat::I16 => copy::<i16>(data, samples),
        SampleFormat::I32 => copy::<i32>(data, samples),
        SampleFormat::U16 => copy::<u16>(data, samples),
        _ => false,
    }
}

fn write(data: &mut Data, samples: &[f32]) {
    fn copy<T: SizedSample + FromSample<f32>>(data: &mut Data, samples: &[f32]) {
        for (to, from) in data.as_slice_mut::<T>().unwrap_or_default().iter_mut().zip(samples) {
            *to = T::from_sample_(*from);
        }
    }
    match data.sample_format() {
        SampleFormat::F32 => copy::<f32>(data, samples),
        SampleFormat::I16 => copy::<i16>(data, samples),
        SampleFormat::I32 => copy::<i32>(data, samples),
        SampleFormat::U16 => copy::<u16>(data, samples),
        _ => {}
    }
}

/// Others are only news.
fn is_fatal(failure: &cpal::Error) -> bool {
    !matches!(failure.kind(), ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied)
}

fn error(failure: cpal::Error) -> Error {
    match failure.kind() {
        ErrorKind::DeviceBusy => Error::Busy,
        ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => Error::NoDevice,
        ErrorKind::PermissionDenied => Error::Refused,
        ErrorKind::StreamInvalidated => Error::Lost,
        _ => Error::Other(failure.to_string()),
    }
}
