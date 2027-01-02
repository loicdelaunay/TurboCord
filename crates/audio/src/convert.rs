//! Files of sound made lighter: whatever they are, they become Opus, which Discord and browsers play.

use crate::record::{PAGE, SERIAL, begin};
use crate::resample::Resampler;
use crate::{FRAME, SAMPLE_RATE};
use ogg::writing::{PacketWriteEndInfo, PacketWriter};
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as Broken;
use symphonia::core::formats::{FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;

/// In bits per second: below, words cannot be made out.
pub const LOWEST: u32 = 12_000;
pub const HIGHEST: u32 = 256_000;

#[derive(Debug, thiserror::Error)]
pub enum ConvertError {
    #[error("nothing to hear that can be read")]
    Unreadable,
    #[error("stopped")]
    Stopped,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the encoder refused: {0}")]
    Encoder(String),
}

struct Reading {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    /// Of the file, in samples of its own rate.
    frames: Option<u64>,
}

/// What a packet held, for both ears, between -1 and 1.
enum Heard {
    Sound {
        rate: u32,
        mono: bool,
        both: Vec<f32>,
    },
    /// Of another track, or damaged.
    Nothing,
    Over,
}

impl Reading {
    fn open(path: &Path) -> Result<Self, ConvertError> {
        let source = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
        let probe = symphonia::default::get_probe();
        let format = probe.probe(&Default::default(), source, Default::default(), Default::default());
        let format = format.map_err(|_| ConvertError::Unreadable)?;
        let track = format.default_track(TrackType::Audio).ok_or(ConvertError::Unreadable)?;
        let (id, frames) = (track.id, track.num_frames);
        let parameters = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or(ConvertError::Unreadable)?.clone();
        let decoder = symphonia::default::get_codecs().make_audio_decoder(&parameters, &AudioDecoderOptions::default());
        Ok(Self { format, decoder: decoder.map_err(|_| ConvertError::Unreadable)?, track: id, frames })
    }

    fn next(&mut self, given: &mut Vec<f32>) -> Heard {
        // A file cut short goes as far as it can.
        let Ok(Some(packet)) = self.format.next_packet() else { return Heard::Over };
        if packet.track_id != self.track {
            return Heard::Nothing;
        }
        let heard = match self.decoder.decode(&packet) {
            Ok(heard) => heard,
            Err(Broken::DecodeError(_)) => return Heard::Nothing,
            Err(_) => return Heard::Over,
        };
        let (rate, channels) = (heard.spec().rate(), heard.spec().channels().count());
        if channels == 0 || !(8_000..=192_000).contains(&rate) {
            return Heard::Over;
        }
        given.resize(heard.samples_interleaved(), 0.0);
        heard.copy_to_slice_interleaved(&mut given[..]);
        let clean = |sample: f32| if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 };
        let both = given.chunks_exact(channels).flat_map(|frame| [frame[0], frame[channels.min(2) - 1]]);
        Heard::Sound { rate, mono: channels == 1, both: both.map(clean).collect() }
    }
}

/// How long a file of sound lasts. Those that do not say it are read whole.
pub fn length(path: &Path) -> Result<Duration, ConvertError> {
    let mut reading = Reading::open(path)?;
    let (mut given, mut frames, mut known) = (Vec::new(), 0u64, 0);
    loop {
        match reading.next(&mut given) {
            Heard::Sound { rate, both, .. } => {
                known = rate;
                if let Some(frames) = reading.frames.filter(|frames| *frames > 0) {
                    return Ok(Duration::from_secs_f64(frames as f64 / f64::from(rate)));
                }
                frames += both.len() as u64 / 2;
            }
            Heard::Nothing => {}
            Heard::Over if known > 0 => return Ok(Duration::from_secs_f64(frames as f64 / f64::from(known))),
            Heard::Over => return Err(ConvertError::Unreadable),
        }
    }
}

/// Writes the sound of a file as Opus, at so many bits per second. `progress` is told how much was heard, and says
/// whether to go on.
pub fn to_opus(
    path: &Path,
    output: impl Write,
    bitrate: u32,
    mut progress: impl FnMut(Duration) -> bool,
) -> Result<(), ConvertError> {
    let refused = |e: opus::Error| ConvertError::Encoder(e.to_string());
    let mut reading = Reading::open(path)?;
    let (mut given, mut waiting) = (Vec::new(), Vec::<f32>::new());
    let mut resampler: Option<(u32, Resampler)> = None;
    let mut file: Option<Writing<_>> = None;
    let mut output = Some(output);
    loop {
        let (rate, mono, both) = match reading.next(&mut given) {
            Heard::Sound { rate, mono, both } => (rate, mono, both),
            Heard::Nothing => continue,
            Heard::Over => break,
        };
        if let Some(output) = output.take() {
            file = Some(Writing::new(output, mono, bitrate)?);
        }
        let Some(file) = &mut file else { break };
        if rate == SAMPLE_RATE {
            waiting.extend(both);
        } else {
            if resampler.as_ref().is_none_or(|(known, _)| *known != rate) {
                resampler = Some((rate, Resampler::new(rate, SAMPLE_RATE, 2)));
            }
            if let Some((_, resampler)) = &mut resampler {
                resampler.push(&both, &mut waiting);
            }
        }
        let (frames, _) = waiting.as_chunks::<{ FRAME * 2 }>();
        let whole = frames.len() * FRAME * 2;
        for frame in frames {
            file.encode(frame, FRAME).map_err(refused)??;
        }
        waiting.drain(..whole);
        if !progress(Duration::from_secs_f64(file.heard as f64 / f64::from(SAMPLE_RATE))) {
            return Err(ConvertError::Stopped);
        }
    }
    let mut file = file.ok_or(ConvertError::Unreadable)?;
    // The encoder is late by what it put before: silence pushes the end out.
    let left = waiting.len() / 2;
    waiting.resize((left + file.ahead as usize).next_multiple_of(FRAME) * 2, 0.0);
    for (at, frame) in waiting.as_chunks::<{ FRAME * 2 }>().0.iter().enumerate() {
        file.encode(frame, left.saturating_sub(at * FRAME).min(FRAME)).map_err(refused)??;
    }
    Ok(file.finish()?)
}

struct Writing<W: Write> {
    writer: PacketWriter<'static, W>,
    encoder: opus::Encoder,
    mono: bool,
    ahead: u64,
    last: Option<Vec<u8>>,
    frames: usize,
    /// In instants, without the silence of the end.
    heard: u64,
}

impl<W: Write> Writing<W> {
    fn new(output: W, mono: bool, bitrate: u32) -> Result<Self, ConvertError> {
        let refused = |e: opus::Error| ConvertError::Encoder(e.to_string());
        let channels = if mono { opus::Channels::Mono } else { opus::Channels::Stereo };
        let mut encoder = opus::Encoder::new(SAMPLE_RATE, channels, opus::Application::Audio).map_err(refused)?;
        let bitrate = bitrate.clamp(LOWEST, HIGHEST) as i32;
        encoder.set_bitrate(opus::Bitrate::Bits(bitrate)).map_err(refused)?;
        encoder.set_complexity(10).map_err(refused)?;
        let ahead = encoder.get_lookahead().map_err(refused)?.clamp(0, 5000) as u64;
        let mut writer = PacketWriter::new(output);
        begin(&mut writer, if mono { 1 } else { 2 }, ahead)?;
        Ok(Self { writer, encoder, mono, ahead, last: None, frames: 0, heard: 0 })
    }

    /// A frame for both ears, of which so many instants are the sound itself.
    fn encode(&mut self, both: &[f32], heard: usize) -> Result<io::Result<()>, opus::Error> {
        let mut data = [0; 2 * 1275];
        let length = if self.mono {
            let one: Vec<f32> = both.iter().step_by(2).copied().collect();
            self.encoder.encode_float(&one, &mut data)?
        } else {
            self.encoder.encode_float(both, &mut data)?
        };
        self.heard += heard as u64;
        let Some(former) = self.last.replace(data[..length].to_vec()) else { return Ok(Ok(())) };
        self.frames += 1;
        let full = self.frames.is_multiple_of(PAGE);
        let info = if full { PacketWriteEndInfo::EndPage } else { PacketWriteEndInfo::NormalPacket };
        Ok(self.writer.write_packet(former, SERIAL, info, (self.frames * FRAME) as u64))
    }

    fn finish(mut self) -> io::Result<()> {
        let Some(last) = self.last.take() else { return Ok(()) };
        // The end says how much of the last frame is to be heard.
        let end = self.ahead + self.heard;
        self.writer.write_packet(last, SERIAL, PacketWriteEndInfo::EndStream, end)?;
        self.writer.inner_mut().flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::Clip;

    fn wav(path: &Path, rate: u32, channels: u16, seconds: f32) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for at in 0..(seconds * rate as f32) as u32 {
            let sample = (at as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 8000.0;
            (0..channels).for_each(|_| writer.write_sample(sample as i16).unwrap());
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn any_sound_becomes_a_light_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.wav");
        for (rate, channels) in [(48_000, 2), (44_100, 2), (22_050, 1)] {
            wav(&path, rate, channels, 5.3);
            assert!((length(&path).unwrap().as_secs_f32() - 5.3).abs() < 0.01);
            let (mut output, mut told) = (Vec::new(), Duration::ZERO);
            let follow = |heard: Duration| {
                assert!(heard >= told);
                told = heard;
                true
            };
            to_opus(&path, &mut output, 64_000, follow).unwrap();
            assert!(told > Duration::from_secs(5));
            assert!((20_000..60_000).contains(&output.len()), "{}", output.len());
            let clip = Clip::read(&output, Duration::from_secs(60)).unwrap();
            assert!((clip.duration().as_secs_f32() - 5.3).abs() < 0.01, "{:?}", clip.duration());
            let loud = clip.words().iter().skip(8000).fold(0f32, |most, s| most.max(s.abs()));
            assert!((0.18..0.32).contains(&loud), "{loud}");
        }
        assert!(matches!(to_opus(&path, Vec::new(), 64_000, |_| false), Err(ConvertError::Stopped)));
        std::fs::write(&path, "words").unwrap();
        assert!(matches!(length(&path), Err(ConvertError::Unreadable)));
        assert!(matches!(to_opus(&path, Vec::new(), 64_000, |_| true), Err(ConvertError::Unreadable)));
    }

    #[test]
    fn a_compressed_file_is_read_too() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tone.mp3");
        let long = length(&path).unwrap();
        let mut output = Vec::new();
        to_opus(&path, &mut output, 32_000, |_| true).unwrap();
        let clip = Clip::read(&output, Duration::from_secs(60)).unwrap();
        assert!(clip.duration().abs_diff(long) < Duration::from_millis(80), "{long:?} {:?}", clip.duration());
    }
}
