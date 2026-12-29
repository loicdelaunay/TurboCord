//! The sound of what is shown to the others: of one program, or of the whole computer except this
//! one. What the call plays here is never part of it: people would hear themselves come back. Where
//! that cannot be done, there is no sound at all, and [`Why::Unsupported`] says so.
//!
//! It is sent next to the pictures, on a connection of its own, and played by the others as a
//! [`crate::Source`] whose `screen` is true.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod system {
    use super::*;

    pub fn open(_: Heard, _: Box<dyn Input>) -> Result<Box<dyn Send>, Why> {
        Err(Why::Unsupported)
    }
}

use crate::{Encoded, Error, FRAME, Format, Input, SAMPLE_RATE, mixer::SILENCE, resample::Resampler};
use std::time::Instant;

/// Why pictures go without their sound.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum Why {
    /// This version of the system cannot leave out what we play, or record programs at all.
    #[error("the sound of the computer cannot be shared without that of the call")]
    Unsupported,
    #[error(transparent)]
    Device(#[from] Error),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Heard {
    /// Everything that this computer plays, except what we play.
    Computer,
    /// One program, by the number of its process, with those that it started.
    Program(u32),
}

/// Is given the frames to send, from a thread that must not wait.
pub trait Listener: Send {
    /// Opus, stereo. As for the microphone, five frames of silence come before a pause.
    fn encoded(&mut self, frame: Encoded<'_>);
    /// The last call: it has to be started again.
    fn failed(&mut self, error: Error);
}

/// A sound being recorded. Dropping it ends that.
pub struct Sharing {
    _device: Box<dyn Send>,
}

/// In bits per second: music and films, where a voice makes do with half.
pub const BITRATE: u32 = 128_000;

impl Sharing {
    /// May take a second: never from the interface. Only after a click of the user.
    pub fn start(heard: Heard, bitrate: u32, listener: Box<dyn Listener>) -> Result<Self, Why> {
        let encoder = Encoder::new(bitrate, listener).map_err(|e| Error::Other(e.to_string()))?;
        Ok(Self { _device: system::open(heard, Box::new(encoder))? })
    }
}

/// Below it, nothing is played: some programs keep a stream open and silent.
const QUIET: f32 = 1e-4;
/// Frames of silence before a pause.
const ENDING: u8 = 5;

/// From what a device gives, whatever its format, to frames ready to leave.
pub(crate) struct Encoder {
    listener: Box<dyn Listener>,
    encoder: opus::Encoder,
    rate: u32,
    resampler: Option<Resampler>,
    /// Two channels, one after the other for each instant.
    waiting: Vec<f32>,
    stereo: Vec<f32>,
    /// The time of the next frame, in samples since the start.
    clock: u32,
    start: Instant,
    /// Frames of silence that are left to say. 0 during a pause.
    left: u8,
}

impl Encoder {
    pub fn new(bitrate: u32, listener: Box<dyn Listener>) -> Result<Self, opus::Error> {
        let mut encoder = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Stereo, opus::Application::Audio)?;
        encoder.set_bitrate(opus::Bitrate::Bits(bitrate as i32))?;
        Ok(Self {
            listener,
            encoder,
            rate: SAMPLE_RATE,
            resampler: None,
            waiting: Vec::new(),
            stereo: Vec::new(),
            clock: 0,
            start: Instant::now(),
            left: 0,
        })
    }

    fn frame(&mut self, elapsed: u32) {
        let frame = &self.waiting[..2 * FRAME];
        let quiet = frame.iter().all(|sample| sample.abs() < QUIET);
        if !quiet {
            if self.left == 0 {
                // Nothing may have come during the pause, not even silence.
                self.clock = self.clock.max(elapsed);
            }
            self.left = ENDING;
        }
        let mut data = [0; 1275];
        if self.left > 0 {
            let length = match quiet {
                true => {
                    self.left -= 1;
                    data[..3].copy_from_slice(&SILENCE);
                    Some(3)
                }
                false => self.encoder.encode_float(frame, &mut data).ok(),
            };
            if let Some(length) = length {
                self.listener.encoded(Encoded { data: &data[..length], timestamp: self.clock });
            }
        }
        self.clock = self.clock.wrapping_add(FRAME as u32);
        self.waiting.drain(..2 * FRAME);
    }
}

impl Input for Encoder {
    fn heard(&mut self, format: Format, samples: &[f32]) {
        let channels = usize::from(format.channels.max(1));
        self.stereo.clear();
        // The first two are the left and the right one in every layout.
        self.stereo.extend(samples.chunks_exact(channels).flat_map(|all| [all[0], all[channels.min(2) - 1]]));
        if format.rate != self.rate {
            self.rate = format.rate;
            self.resampler = (format.rate != SAMPLE_RATE).then(|| Resampler::new(format.rate, SAMPLE_RATE, 2));
        }
        match &mut self.resampler {
            Some(resampler) => resampler.push(&self.stereo, &mut self.waiting),
            None => self.waiting.extend_from_slice(&self.stereo),
        }
        let elapsed = (self.start.elapsed().as_millis() as u64 * u64::from(SAMPLE_RATE / 1000)) as u32;
        while self.waiting.len() >= 2 * FRAME {
            self.frame(elapsed);
        }
    }

    fn failed(&mut self, error: Error) {
        self.listener.failed(error);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::{f32::consts::TAU, sync::Arc};

    /// What was sent, decoded.
    #[derive(Clone, Default)]
    pub struct Log(pub Arc<Mutex<Sent>>);

    #[derive(Default)]
    pub struct Sent {
        pub frames: Vec<(u32, Vec<u8>)>,
        pub failed: Option<Error>,
    }

    impl Listener for Log {
        fn encoded(&mut self, frame: Encoded<'_>) {
            self.0.lock().frames.push((frame.timestamp, frame.data.to_vec()));
        }
        fn failed(&mut self, error: Error) {
            self.0.lock().failed = Some(error);
        }
    }

    impl Log {
        /// The left and the right one of the last frames.
        pub fn heard(&self, frames: usize) -> [Vec<f32>; 2] {
            let sent = self.0.lock();
            let mut decoder = opus::Decoder::new(SAMPLE_RATE, opus::Channels::Stereo).unwrap();
            let mut heard = [Vec::new(), Vec::new()];
            let from = sent.frames.len().saturating_sub(frames);
            for (_, data) in &sent.frames[from..] {
                let mut out = vec![0.0; 2 * FRAME];
                let count = decoder.decode_float(data, &mut out, false).unwrap();
                for both in out[..2 * count].as_chunks::<2>().0 {
                    heard[0].push(both[0]);
                    heard[1].push(both[1]);
                }
            }
            heard
        }
    }

    /// How strong a tone is among others, from 0 to 1.
    pub fn strength(samples: &[f32], tone: f32) -> f32 {
        let turn = TAU * tone / SAMPLE_RATE as f32;
        let (cos, sin) = samples.iter().enumerate().fold((0.0, 0.0), |(cos, sin), (i, sample)| {
            let (s, c) = (turn * i as f32).sin_cos();
            (cos + sample * c, sin + sample * s)
        });
        2.0 * f32::hypot(cos, sin) / samples.len().max(1) as f32
    }

    #[test]
    fn both_sides_arrive_and_silence_is_not_sent() {
        for (rate, channels) in [(48_000, 2), (44_100, 2), (48_000, 6), (48_000, 1)] {
            let log = Log::default();
            let mut encoder = Encoder::new(BITRATE, Box::new(log.clone())).unwrap();
            let format = Format { channels, rate };
            let tone = |hertz: f32, i: usize| 0.4 * (TAU * hertz * i as f32 / rate as f32).sin();
            let second: Vec<f32> = (0..rate as usize)
                .flat_map(|i| {
                    (0..channels)
                        .map(move |channel| [tone(440.0, i), tone(1000.0, i), 0.0][usize::from(channel).min(2)])
                })
                .collect();
            second.chunks(usize::from(channels) * 441).for_each(|part| encoder.heard(format, part));
            let [left, right] = log.heard(40);
            let expected = if channels == 1 { 440.0 } else { 1000.0 };
            assert!(strength(&left, 440.0) > 0.3 && strength(&right, expected) > 0.3, "{rate} {channels}");
            assert!(channels == 1 || strength(&left, 1000.0) < 0.05);

            let count = log.0.lock().frames.len();
            assert!((47..=50).contains(&count), "{count}");
            encoder.heard(format, &vec![0.0; second.len()]);
            let sent = log.0.lock();
            let after = &sent.frames[count..];
            assert!(after.len() <= 7, "a frame may hold the end of the sound, then five of silence: {}", after.len());
            assert!(after[after.len() - 5..].iter().all(|(_, data)| data == &SILENCE));
            assert!(sent.frames.windows(2).all(|two| two[1].0 - two[0].0 == FRAME as u32));
        }
    }
}
