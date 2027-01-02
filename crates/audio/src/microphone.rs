use crate::limiter::Limiter;
use crate::mixer::{SILENCE, clean_volume};
use crate::resample::Resampler;
use crate::{Activation, Encoded, FRAME, Noise, SAMPLE_RATE, Settings, decibels, loudness};
use nnnoiseless::DenoiseState;
use sonora::config::{AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter, MaxProcessingRate, Pipeline};
use sonora::{AudioProcessing, StreamConfig};
use std::collections::VecDeque;

/// Samples in 10 ms, the pace of every filter.
pub const BLOCK: usize = 480;
/// What is kept from before the microphone opens, in blocks: words start quietly. It is heard late,
/// so no more than needed.
const BEFORE: usize = 2;
/// Goes on after the last sound, in blocks: words end quietly, and have holes.
const AFTER: u32 = 30;
/// Below it nothing is a voice, whatever it looks like.
const FLOOR: f32 = -60.0;
/// The effort of the encoder, up to 10, 9 already giving the most. 7 saves 0.7 % of a processor. At
/// 64 kb/s that takes 0.1 off a score of 4.3 (PESQ, out of 4.6), but at 24 kb/s 0.2 off 3.5.
const EFFORT: i32 = 7;
const EFFORT_LOW: i32 = 9;
/// In bits per second.
const LOW: u32 = 48_000;
/// Losses to expect, in percent: decides how much of each frame repeats the previous one.
const LOSSES: i32 = 10;

/// From what a device hears to frames ready to leave.
pub struct Microphone {
    settings: Settings,
    rate: u32,
    resampler: Option<Resampler>,
    waiting: Vec<f32>,

    echo: Option<Box<AudioProcessing>>,
    noise: Option<Box<DenoiseState<'static>>>,
    gain: Option<Box<AudioProcessing>>,
    limiter: Limiter<1>,
    voice: Voice,

    encoder: opus::Encoder,
    bitrate: u32,
    /// Blocks not encoded yet: the last ones heard while nothing is sent.
    blocks: VecDeque<[f32; BLOCK]>,
    /// The time of the next block, in samples since the call started.
    clock: u32,
    /// Blocks left before stopping, 0 while closed.
    open: u32,
    sending: Sending,
    level: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sending {
    Nothing,
    Speech,
    /// The frames of silence still to give.
    Ending(u8),
}

/// What the gate depends on, besides the sound.
#[derive(Clone, Copy)]
pub struct Gate {
    pub talking: bool,
    /// During the test, one hears oneself without holding the key.
    pub monitor: bool,
}

impl Microphone {
    pub fn new(settings: Settings, bitrate: u32) -> Result<Self, opus::Error> {
        let mut encoder = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip)?;
        encoder.set_inband_fec(true)?;
        encoder.set_packet_loss_perc(LOSSES)?;
        let mut microphone = Self {
            settings: Settings {
                echo_cancellation: false,
                noise: Noise::Off,
                automatic_gain: false,
                ..settings.clone()
            },
            rate: SAMPLE_RATE,
            resampler: None,
            waiting: Vec::with_capacity(FRAME * 4),
            echo: None,
            noise: None,
            gain: None,
            limiter: Limiter::new(),
            voice: Voice::new(),
            encoder,
            bitrate: 0,
            blocks: VecDeque::with_capacity(BEFORE + 2),
            clock: 0,
            open: 0,
            sending: Sending::Nothing,
            level: 0.0,
        };
        microphone.set_bitrate(bitrate);
        microphone.configure(&settings);
        Ok(microphone)
    }

    pub fn set_bitrate(&mut self, bitrate: u32) {
        // The limits of Opus; a server can send anything.
        let bitrate = bitrate.clamp(6_000, 510_000);
        if bitrate != self.bitrate && self.encoder.set_bitrate(opus::Bitrate::Bits(bitrate as i32)).is_ok() {
            self.bitrate = bitrate;
            let _ = self.encoder.set_complexity(if bitrate < LOW { EFFORT_LOW } else { EFFORT });
        }
    }

    /// Only what changed starts afresh: the filters take a second or two to learn.
    pub fn configure(&mut self, settings: &Settings) {
        let before = std::mem::replace(&mut self.settings, settings.clone());
        if std::mem::discriminant(&settings.activation) != std::mem::discriminant(&before.activation) {
            self.shut();
        }
        if settings.echo_cancellation != before.echo_cancellation {
            self.echo = settings.echo_cancellation.then(|| {
                Box::new(processing(sonora::Config {
                    echo_canceller: Some(EchoCanceller::default()),
                    high_pass_filter: Some(HighPassFilter::default()),
                    ..Default::default()
                }))
            });
        }
        if settings.noise != before.noise {
            self.noise = (settings.noise == Noise::Standard).then(DenoiseState::new);
        }
        if settings.automatic_gain != before.automatic_gain {
            self.gain = settings.automatic_gain.then(|| {
                let adaptive_digital = Some(AdaptiveDigital { max_gain_db: 30.0, ..Default::default() });
                Box::new(processing(sonora::Config {
                    gain_controller2: Some(GainController2 { adaptive_digital, ..Default::default() }),
                    ..Default::default()
                }))
            });
        }
    }

    /// A device was opened, `time` samples after the start of the call.
    pub fn opened(&mut self, time: u32) {
        // Never back: a time used twice would hide the first words.
        if time.wrapping_sub(self.clock) < u32::MAX / 2 {
            self.clock = time;
        }
        self.waiting.clear();
        self.blocks.clear();
        self.resampler = None;
        self.rate = SAMPLE_RATE;
        self.voice = Voice::new();
        self.level = 0.0;
    }

    /// It was closed: nothing heard before leaves any more, and the others are told at once.
    pub fn closed(&mut self, give: &mut dyn FnMut(Encoded<'_>)) {
        self.blocks.clear();
        self.waiting.clear();
        self.open = 0;
        self.level = 0.0;
        if self.sending == Sending::Speech {
            self.sending = Sending::Ending(5);
        }
        while let Sending::Ending(_) = self.sending {
            self.end(self.clock, give);
            self.clock = self.clock.wrapping_add(FRAME as u32);
        }
    }

    /// What opened it does not count any more: the end of a test, or of the choice to talk by voice,
    /// must not leave it open as if a key had just been let go.
    pub fn shut(&mut self) {
        self.open = 0;
    }

    /// Time went by without sound, which was thrown away.
    pub fn skip(&mut self, samples: usize) {
        self.clock = self.clock.wrapping_add((samples as u64 * u64::from(SAMPLE_RATE) / u64::from(self.rate)) as u32);
    }

    pub fn is_sending(&self) -> bool {
        self.sending == Sending::Speech
    }

    /// Whether the last sound was let through, wherever it went.
    pub fn is_passing(&self) -> bool {
        self.open > 0
    }

    pub fn level(&self) -> f32 {
        decibels(self.level)
    }

    /// What the speakers are about to play, to be removed from what comes back.
    pub fn played(&mut self, stereo: &[f32]) {
        let Some(echo) = &mut self.echo else { return };
        let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
        for (frame, (left, right)) in stereo.as_chunks::<2>().0.iter().zip(left.iter_mut().zip(&mut right)) {
            (*left, *right) = (frame[0], frame[1]);
        }
        let (mut a, mut b) = ([0.0; BLOCK], [0.0; BLOCK]);
        if let Err(error) = echo.process_render_f32(&[&left, &right], &mut [&mut a, &mut b]) {
            tracing::debug!(%error, "echo canceller");
        }
    }

    /// Takes what a device heard, on one channel, at its own rate.
    pub fn heard(&mut self, samples: impl Iterator<Item = f32>, rate: u32) {
        let samples = samples.map(|sample| if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 });
        if rate != self.rate {
            self.rate = rate;
            self.resampler = (rate != SAMPLE_RATE).then(|| Resampler::new(rate, SAMPLE_RATE, 1));
        }
        match &mut self.resampler {
            None => self.waiting.extend(samples),
            Some(resampler) => {
                let samples: Vec<f32> = samples.collect();
                resampler.push(&samples, &mut self.waiting);
            }
        }
    }

    /// Cleans, recognises, and encodes what is ready. With `monitor`, gives it back to be played
    /// instead of encoding it.
    pub fn process(&mut self, gate: Gate, give: &mut dyn FnMut(Encoded<'_>), play: &mut dyn FnMut(&[f32])) {
        let mut waiting = std::mem::take(&mut self.waiting);
        let mut blocks = waiting.as_chunks::<BLOCK>().0.iter();
        for block in &mut blocks {
            let block = self.clean(*block);
            self.level = loudness(block.iter().copied());
            let wanted = self.gate(&block, gate);
            if gate.monitor {
                if self.sending != Sending::Nothing {
                    self.closed(give);
                }
                self.clock = self.clock.wrapping_add(BLOCK as u32);
                if wanted {
                    play(&block);
                }
            } else {
                self.advance(block, wanted, give);
            }
        }
        let done = waiting.len() - waiting.len() % BLOCK;
        waiting.drain(..done);
        self.waiting = waiting;
    }

    /// Only cleans what is ready, for a recording: silences are part of it.
    pub fn only_clean(&mut self, give: &mut dyn FnMut(&[f32; BLOCK])) {
        let waiting = std::mem::take(&mut self.waiting);
        let (blocks, rest) = waiting.as_chunks::<BLOCK>();
        for block in blocks {
            give(&self.clean(*block));
        }
        self.waiting.extend(rest);
    }

    fn clean(&mut self, mut block: [f32; BLOCK]) -> [f32; BLOCK] {
        if let Some(echo) = &mut self.echo {
            let source = block;
            if let Err(error) = echo.process_capture_f32(&[&source], &mut [&mut block]) {
                tracing::debug!(%error, "echo canceller");
            }
        }
        if let Some(noise) = &mut self.noise {
            let source = block.map(|sample| sample * 32768.0);
            noise.process_frame(&mut block, &source);
            block = block.map(|sample| sample / 32768.0);
        }
        let volume = clean_volume(self.settings.input_volume);
        if volume != 1.0 {
            block = block.map(|sample| sample * volume);
        }
        if let Some(gain) = &mut self.gain {
            let source = block;
            if let Err(error) = gain.process_capture_f32(&[&source], &mut [&mut block]) {
                tracing::debug!(%error, "automatic gain");
            }
        }
        self.limiter.run(&mut block);
        block
    }

    /// Whether this block belongs to what must be heard.
    fn gate(&mut self, block: &[f32; BLOCK], gate: Gate) -> bool {
        let level = decibels(self.level);
        let (heard, after) = match self.settings.activation {
            Activation::Voice { threshold: None } => match self.voice.hears(block, level) {
                Heard::Voice => (level > FLOOR, AFTER),
                Heard::Perhaps => (true, 5),
                Heard::Nothing => (false, 0),
            },
            // Closes a little lower than it opens, not to flutter around the limit.
            Activation::Voice { threshold: Some(threshold) } => {
                (level > if self.open > 0 { threshold - 3.0 } else { threshold }, AFTER)
            }
            Activation::PushToTalk { release } => (gate.talking || gate.monitor, u32::from(release).min(5000) / 10),
        };
        if heard {
            self.open = self.open.max(after + 1);
        } else {
            self.open = self.open.saturating_sub(1);
        }
        self.open > 0
    }

    fn advance(&mut self, block: [f32; BLOCK], wanted: bool, give: &mut dyn FnMut(Encoded<'_>)) {
        self.blocks.push_back(block);
        self.clock = self.clock.wrapping_add(BLOCK as u32);
        if wanted && self.sending != Sending::Speech {
            // The frames of others were silence meanwhile: what the encoder remembers is unknown
            // to them.
            let _ = self.encoder.reset_state();
            self.sending = Sending::Speech;
        }
        match self.sending {
            Sending::Nothing => {
                if self.blocks.len() > BEFORE {
                    self.blocks.pop_front();
                }
            }
            Sending::Speech => {
                while self.blocks.len() >= 2 {
                    self.encode(give);
                }
                if !wanted && self.blocks.is_empty() {
                    self.sending = Sending::Ending(5);
                }
            }
            // One each 20 ms, like any other.
            Sending::Ending(_) => {
                if self.blocks.len() >= 2 {
                    let time = self.time();
                    self.blocks.clear();
                    self.end(time, give);
                }
            }
        }
    }

    /// The time of the oldest block kept.
    fn time(&self) -> u32 {
        self.clock.wrapping_sub((self.blocks.len() * BLOCK) as u32)
    }

    fn encode(&mut self, give: &mut dyn FnMut(Encoded<'_>)) {
        let timestamp = self.time();
        let mut samples = [0.0; FRAME];
        for part in samples.as_chunks_mut::<BLOCK>().0 {
            if let Some(block) = self.blocks.pop_front() {
                *part = block;
            }
        }
        let mut data = [0; 1275];
        match self.encoder.encode_float(&samples, &mut data) {
            Ok(length) => give(Encoded { data: &data[..length], timestamp }),
            Err(error) => tracing::warn!(%error, "frame of sound not encoded"),
        }
    }

    fn end(&mut self, timestamp: u32, give: &mut dyn FnMut(Encoded<'_>)) {
        let Sending::Ending(left) = self.sending else { return };
        give(Encoded { data: &SILENCE, timestamp });
        self.sending = if left > 1 { Sending::Ending(left - 1) } else { Sending::Nothing };
    }
}

/// Recognises voices.
///
/// Being sure takes up to a tenth of a second, which is a whole consonant. So a sound that stands
/// out from the background is trusted at once, and dropped if it is still no voice a moment later:
/// others hear a door slam, briefly, rather than words without their start.
struct Voice {
    detector: Box<earshot::Detector>,
    /// It works at 16 kHz.
    lower: Resampler,
    waiting: Vec<f32>,
    sure: bool,
    /// The level of the background, in decibels.
    background: f32,
    /// For how many blocks something loud has not been recognised.
    doubt: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Heard {
    Nothing,
    Perhaps,
    Voice,
}

/// How much something has to stand out, in decibels, and for how long it is trusted, in blocks.
const STANDS_OUT: f32 = 12.0;
const TRUST: u32 = 20;

impl Voice {
    fn new() -> Self {
        Self {
            detector: earshot::Detector::default_boxed(),
            lower: Resampler::new(SAMPLE_RATE, 16_000, 1),
            waiting: Vec::with_capacity(1024),
            sure: false,
            background: FLOOR,
            doubt: 0,
        }
    }

    fn hears(&mut self, block: &[f32; BLOCK], level: f32) -> Heard {
        self.lower.push(block, &mut self.waiting);
        let mut done = 0;
        for frame in self.waiting.as_chunks::<{ earshot::FRAME_SIZE }>().0 {
            self.sure = self.detector.predict(frame.as_slice()).is_voice();
            done += frame.len();
        }
        self.waiting.drain(..done);
        // Falls at once, and rises by 3 decibels a second: there are holes between words.
        self.background = level.min(self.background + 0.03).max(FLOOR);
        let loud = level > (self.background + STANDS_OUT).max(FLOOR + STANDS_OUT);
        if self.sure {
            self.doubt = 0;
            Heard::Voice
        } else if loud {
            self.doubt = (self.doubt + 1).min(2 * TRUST);
            if self.doubt <= TRUST { Heard::Perhaps } else { Heard::Nothing }
        } else {
            self.doubt = self.doubt.saturating_sub(1);
            Heard::Nothing
        }
    }
}

fn processing(config: sonora::Config) -> AudioProcessing {
    let pipeline = Pipeline { maximum_internal_processing_rate: MaxProcessingRate::Rate48kHz, ..Default::default() };
    AudioProcessing::builder()
        .config(sonora::Config { pipeline, ..config })
        .capture_config(StreamConfig::new(SAMPLE_RATE, 1))
        .render_config(StreamConfig::new(SAMPLE_RATE, 2))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::Sound;

    const OPEN: Gate = Gate { talking: false, monitor: false };

    /// The times of the frames sent for ten seconds of a sound, silences included.
    fn sent(settings: Settings, sound: impl Fn(u64) -> f32) -> Vec<u32> {
        let mut microphone = Microphone::new(settings, 64_000).unwrap();
        microphone.opened(0);
        let mut times = Vec::new();
        for block in 0..1000 {
            microphone.heard((block * 480..(block + 1) * 480).map(&sound), 48_000);
            microphone.process(OPEN, &mut |frame| times.push(frame.timestamp), &mut |_| {});
        }
        times
    }

    #[test]
    fn a_word_keeps_its_start_and_a_pause_is_not_sent() {
        let raw = Settings { echo_cancellation: false, noise: Noise::Off, ..Default::default() };
        // One word each second, 400 ms long.
        let word = |at: u64| match at % 48_000 {
            at @ ..19_200 => 0.25 * Sound::Voice(130.0).at(at),
            _ => 0.0,
        };
        for (settings, late) in [(raw, 0), (Settings::default(), 960)] {
            let times = sent(settings, word);
            for second in 0..10 {
                let start = second * 48_000;
                let frame = times.iter().filter(|time| **time + 960 > start).min().unwrap();
                // The filters give everything a little later: the word is where they put it.
                assert!(*frame <= start + late, "{second}: starts {} samples late", frame - start);
            }
            assert!(times.len() < 470, "{} frames of 500", times.len());
            assert!(times.windows(2).all(|pair| pair[1] - pair[0] >= 960));
        }
    }

    #[test]
    fn a_noise_is_not_taken_for_a_voice() {
        let noise = |at: u64| {
            let mixed = (at + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            0.03 * ((mixed ^ (mixed >> 31)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 40) as f32 / (1 << 23) as f32 - 0.03
        };
        for settings in [Settings::default(), Settings { noise: Noise::Off, ..Default::default() }] {
            let times = sent(settings, noise);
            assert!(times.len() < 40, "{} frames of 500", times.len());
        }
    }

    #[test]
    fn a_missing_number_does_not_spread() {
        let mut microphone = Microphone::new(Settings::default(), 64_000).unwrap();
        microphone.heard([f32::NAN, f32::INFINITY, -1e30].into_iter().cycle().take(4800), 48_000);
        microphone.process(OPEN, &mut |_| {}, &mut |_| {});
        let voice = (0..48_000).map(|at| 0.25 * Sound::Voice(130.0).at(at));
        microphone.heard(voice, 48_000);
        let mut count = 0;
        microphone.process(OPEN, &mut |_| count += 1, &mut |_| {});
        assert!(count > 30 && microphone.level().is_finite());
    }

    #[test]
    fn a_microphone_opened_again_goes_on_later() {
        let mut microphone = Microphone::new(crate::synthetic::Synthetic::settings(), 64_000).unwrap();
        let mut times = Vec::new();
        for start in [u32::MAX - 48_000, 40_000, 40_500] {
            microphone.opened(start);
            microphone.heard((0..9600).map(|at| 0.25 * Sound::Tone(440.0).at(at)), 48_000);
            microphone.process(OPEN, &mut |frame| times.push(frame.timestamp), &mut |_| {});
            microphone.closed(&mut |frame| times.push(frame.timestamp));
        }
        assert!(times.len() > 30);
        // Across the end of the numbers too.
        assert!(times.windows(2).all(|pair| (960..100_000).contains(&pair[1].wrapping_sub(pair[0]))), "{times:?}");
    }
}
