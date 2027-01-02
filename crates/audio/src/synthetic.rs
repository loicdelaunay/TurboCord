//! Devices that only exist in memory, at the pace of real ones, for tests without a sound card:
//! here, and of whole calls in `turbocord-core`.

use crate::{
    Activation, Backend, Device, DeviceId, Devices, Error, FRAME, Format, Input, Noise, OpenDevice, Output, Result,
    SAMPLE_RATE, Settings, decibels,
    pace::{self, Ask},
    share::{Encoder, Listener, Why},
};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Duration;

/// How loud the tone of a microphone is: -12 decibels.
pub const LOUDNESS: f32 = 0.25;
/// What a device gives or takes at once: 10 ms.
const PERIOD: usize = FRAME / 2;
/// How much an [`Ear`] remembers.
const MEMORY: usize = SAMPLE_RATE as usize * 60;

/// What a microphone hears.
#[derive(Clone, Copy)]
pub(crate) enum Sound {
    Tone(f32),
    Voice(f32),
    /// At [`crate::WORDS_RATE`].
    Said(&'static [f32]),
}

/// A microphone that hears one tone, and a speaker that a test can listen to.
pub struct Synthetic {
    sound: Option<Sound>,
    ear: Ear,
}

/// Listens to the speaker of a [`Synthetic`], and disturbs its devices.
#[derive(Clone)]
pub struct Ear {
    world: Arc<World>,
}

#[derive(Default)]
struct World {
    /// The left side of the last minute.
    played: Mutex<VecDeque<f32>>,
    /// The microphone hears nothing meanwhile.
    quiet: AtomicBool,
    /// Counts the times devices were pulled out.
    pulled: AtomicU32,
    absent: AtomicBool,
    inputs: AtomicU32,
    outputs: AtomicU32,
    /// Periods played since the start.
    periods: AtomicU32,
}

impl Synthetic {
    /// `tone` in hertz, one per person to tell them apart. `None` for a computer without a microphone.
    pub fn new(tone: Option<f32>) -> (Self, Ear) {
        Self::hearing(tone.map(Sound::Tone))
    }

    /// Something close enough to a voice of that pitch, in hertz, to be taken for one: syllables
    /// with pauses, rich in harmonics. An [`Ear`] cannot recognise it.
    pub fn voice(pitch: f32) -> (Self, Ear) {
        Self::hearing(Some(Sound::Voice(pitch)))
    }

    /// Someone who says the same again and again, with a pause between: samples in one channel at
    /// [`crate::WORDS_RATE`], which are never given back.
    pub fn saying(words: Vec<f32>) -> (Self, Ear) {
        Self::hearing(Some(Sound::Said(words.leak())))
    }

    fn hearing(sound: Option<Sound>) -> (Self, Ear) {
        let ear = Ear { world: Arc::default() };
        (Self { sound, ear: ear.clone() }, ear)
    }

    /// Settings that let tones through: cleaning takes them for noise, and recognising voices
    /// finds none.
    pub fn settings() -> Settings {
        Settings {
            echo_cancellation: false,
            noise: Noise::Off,
            activation: Activation::Voice { threshold: Some(-40.0) },
            ..Default::default()
        }
    }
}

impl Ear {
    /// How loud a tone was in the last moments played, in decibels, 0 being the loudest.
    pub fn level(&self, tone: f32, during: Duration) -> f32 {
        decibels(measure(&self.played(during), SAMPLE_RATE, &[tone]).0[0])
    }

    /// The share of the last moments played, from 0 to 1, that is not the given tones: sound made
    /// up to fill gaps, or noise.
    pub fn invented(&self, tones: &[f32], during: Duration) -> f32 {
        measure(&self.played(during), SAMPLE_RATE, tones).1
    }

    /// The last moments played, on one side, at [`SAMPLE_RATE`].
    pub fn played(&self, during: Duration) -> Vec<f32> {
        let played = self.world.played.lock();
        let count = (during.as_secs_f32() * SAMPLE_RATE as f32) as usize;
        played.iter().skip(played.len().saturating_sub(count)).copied().collect()
    }

    /// How much was played since the start. This time goes slower than ours on a busy computer.
    pub fn time(&self) -> Duration {
        self.world.periods.load(Relaxed) * pace::PERIOD
    }

    /// Whether the microphone is open now, and the speaker.
    pub fn open(&self) -> (bool, bool) {
        (self.world.inputs.load(Relaxed) > 0, self.world.outputs.load(Relaxed) > 0)
    }

    /// Makes the person say nothing, or speak again.
    pub fn hush(&self, quiet: bool) {
        self.world.quiet.store(quiet, Relaxed);
    }

    /// Pulls the devices out, or plugs them in again.
    pub fn unplug(&self, absent: bool) {
        self.world.absent.store(absent, Relaxed);
        if absent {
            self.world.pulled.fetch_add(1, Relaxed);
        }
    }
}

/// What [`crate::share::Sharing`] would record on a computer that plays one tone.
pub fn share(tone: f32, bitrate: u32, listener: Box<dyn Listener>) -> Result<Box<dyn Send>, Why> {
    let mut encoder = Encoder::new(bitrate, listener).map_err(|error| Error::Other(error.to_string()))?;
    let (sound, mut at) = (Sound::Tone(tone), 0u64);
    let step = move |ask| {
        if ask == Ask::Tick {
            let samples: [f32; PERIOD] = std::array::from_fn(|index| LOUDNESS * sound.at(at + index as u64));
            at += PERIOD as u64;
            encoder.heard(Format { channels: 1, rate: SAMPLE_RATE }, &samples);
        }
        true
    };
    Ok(Box::new(pace::paced("Synthetic computer".into(), step)?))
}

/// One more device open, until dropped.
struct Counted {
    world: Arc<World>,
    count: fn(&World) -> &AtomicU32,
    /// As many times as when it was opened: pulled out otherwise.
    pulled: u32,
}

impl Counted {
    fn new(world: &Arc<World>, count: fn(&World) -> &AtomicU32) -> Self {
        count(world).fetch_add(1, Relaxed);
        Self { world: world.clone(), count, pulled: world.pulled.load(Relaxed) }
    }

    fn plugged(&self) -> bool {
        self.world.pulled.load(Relaxed) == self.pulled
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        (self.count)(&self.world).fetch_sub(1, Relaxed);
    }
}

impl Sound {
    /// A sample, up to about 1.
    pub fn at(self, sample: u64) -> f32 {
        let seconds = sample as f64 / f64::from(SAMPLE_RATE);
        let wave = |frequency: f64| ((frequency * seconds).fract() as f32 * TAU).sin();
        match self {
            Self::Tone(tone) => wave(tone.into()),
            Self::Said(words) => {
                let pause = crate::WORDS_RATE as usize * 3;
                let at = (sample / u64::from(SAMPLE_RATE / crate::WORDS_RATE)) as usize % (words.len() + pause);
                // As loud as it was, once the microphone made it softer.
                words.get(at).map_or(0.0, |word| word / LOUDNESS)
            }
            Self::Voice(pitch) => {
                // Four syllables, then a breath; each one is another vowel.
                let syllable = (seconds / 0.22) as u64;
                let vowels = [[700.0, 1200.0], [350.0, 2200.0], [500.0, 900.0], [600.0, 1800.0]];
                let vowel: [f32; 2] = vowels[(syllable / 5 + syllable) as usize % 4];
                let shape = ((seconds / 0.22).fract() as f32 * TAU / 2.0).sin().sqrt();
                if syllable % 5 == 4 {
                    return 0.0;
                }
                let sum: f32 = (1..=28u8)
                    .map(|harmonic| {
                        let frequency = pitch * f32::from(harmonic);
                        let near = |center: &f32| (-((frequency - center) / 180.0).powi(2)).exp();
                        wave(f64::from(frequency)) * (0.6 / f32::from(harmonic) + vowel.iter().map(near).sum::<f32>())
                    })
                    .sum();
                0.35 * shape * sum
            }
        }
    }
}

const MICROPHONE: &str = "Synthetic microphone";
const SPEAKER: &str = "Synthetic speaker";

impl Synthetic {
    /// The only device has two names: that of the default one, and its own.
    fn check(&self, asked: Option<&DeviceId>, name: &str) -> Result<()> {
        if self.ear.world.absent.load(Relaxed) || asked.is_some_and(|asked| asked.0 != name) {
            return Err(Error::NoDevice);
        }
        Ok(())
    }
}

impl Backend for Synthetic {
    fn devices(&mut self) -> Result<Devices> {
        if self.ear.world.absent.load(Relaxed) {
            return Ok(Devices::default());
        }
        let device = |name: &str| Device { id: DeviceId(name.into()), name: name.into(), is_default: true };
        Ok(Devices {
            inputs: self.sound.map(|_| device(MICROPHONE)).into_iter().collect(),
            outputs: vec![device(SPEAKER)],
        })
    }

    fn open_input(&mut self, device: Option<&DeviceId>, mut input: Box<dyn Input>) -> Result<Box<dyn OpenDevice>> {
        self.check(device, MICROPHONE)?;
        let sound = self.sound.ok_or(Error::NoDevice)?;
        let (counted, mut at) = (Counted::new(&self.ear.world, |world| &world.inputs), 0u64);
        pace::start(MICROPHONE.into(), move |ask| {
            if ask == Ask::Ready {
                return true;
            }
            if !counted.plugged() {
                input.failed(Error::Lost);
                return false;
            }
            let loudness = if counted.world.quiet.load(Relaxed) { 0.0 } else { LOUDNESS };
            let samples: [f32; PERIOD] = std::array::from_fn(|index| loudness * sound.at(at + index as u64));
            at += PERIOD as u64;
            input.heard(Format { channels: 1, rate: SAMPLE_RATE }, &samples);
            true
        })
    }

    fn open_output(&mut self, device: Option<&DeviceId>, mut output: Box<dyn Output>) -> Result<Box<dyn OpenDevice>> {
        self.check(device, SPEAKER)?;
        let counted = Counted::new(&self.ear.world, |world| &world.outputs);
        pace::start(SPEAKER.into(), move |ask| {
            if ask == Ask::Ready {
                return output.ready();
            }
            if !counted.plugged() {
                output.failed(Error::Lost);
                return false;
            }
            let mut samples = [0.0; 2 * PERIOD];
            output.fill(Format { channels: 2, rate: SAMPLE_RATE }, &mut samples);
            let mut played = counted.world.played.lock();
            let over = (played.len() + PERIOD).saturating_sub(MEMORY);
            played.drain(..over);
            played.extend(samples.iter().step_by(2));
            counted.world.periods.fetch_add(1, Relaxed);
            true
        })
    }
}

/// The amplitude of each tone, and the share of the whole that is none of them. Looks at windows of
/// 40 ms on their own, since what is played is sometimes a little stretched.
pub(crate) fn measure(samples: &[f32], rate: u32, tones: &[f32]) -> (Vec<f32>, f32) {
    let length = rate as usize / 25;
    let turn = |at: usize, frequency: f64| std::f64::consts::TAU * frequency * at as f64;
    // The edges count for less, or each tone would spill over the others.
    let weights: Vec<f64> = (0..length).map(|at| 0.5 - 0.5 * turn(at, 1.0 / length as f64).cos()).collect();
    let waves: Vec<Vec<f64>> = tones
        .iter()
        .map(|tone| f64::from(*tone) / f64::from(rate))
        .flat_map(|tone| {
            [f64::sin as fn(f64) -> f64, f64::cos].map(|wave| (0..length).map(|at| wave(turn(at, tone))).collect())
        })
        .collect();
    let mut strengths = vec![0.0f64; tones.len()];
    let (mut whole, mut rest, mut windows) = (0.0f64, 0.0f64, 0);
    for window in samples.chunks_exact(length) {
        let window: Vec<f64> = window.iter().map(|sample| f64::from(*sample)).collect();
        // The mix of sines and cosines closest to the window, by least squares.
        let alike = |a: &[f64], b: &[f64]| a.iter().zip(b).zip(&weights).map(|((a, b), weight)| a * b * weight).sum();
        let mut system: Vec<Vec<f64>> =
            waves.iter().map(|row| waves.iter().chain([&window]).map(|other| alike(row, other)).collect()).collect();
        let factors = solve(&mut system);
        for (strength, pair) in strengths.iter_mut().zip(factors.as_chunks::<2>().0) {
            *strength += pair[0].powi(2) + pair[1].powi(2);
        }
        let left: Vec<f64> = window
            .iter()
            .enumerate()
            .map(|(at, sample)| {
                sample - waves.iter().zip(&factors).map(|(wave, factor)| wave[at] * factor).sum::<f64>()
            })
            .collect();
        whole += alike(&window, &window);
        rest += alike(&left, &left);
        windows += 1;
    }
    let levels = strengths.iter().map(|strength| (strength / f64::from(windows.max(1))).sqrt() as f32).collect();
    (levels, if whole > 0.0 { (rest / whole) as f32 } else { 0.0 })
}

/// Gauss: a few lines, for a few unknowns.
fn solve(system: &mut [Vec<f64>]) -> Vec<f64> {
    let count = system.len();
    for column in 0..count {
        let best = (column..count)
            .max_by(|a, b| system[*a][column].abs().total_cmp(&system[*b][column].abs()))
            .unwrap_or(column);
        system.swap(column, best);
        let pivot = system[column].clone();
        for (row, line) in system.iter_mut().enumerate() {
            if row != column && pivot[column] != 0.0 {
                let factor = line[column] / pivot[column];
                line.iter_mut().zip(&pivot).for_each(|(value, pivot)| *value -= factor * pivot);
            }
        }
    }
    (0..count).map(|row| if system[row][row] == 0.0 { 0.0 } else { system[row][count] / system[row][row] }).collect()
}
