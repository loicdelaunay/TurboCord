//! Sounds that come as files: voice messages and those of the soundboard. Strangers send them.

use crate::decoder::readable;
use crate::mixer::{TICK, slide};
use crate::resample::Resampler;
use crate::{Error, SAMPLE_RATE};
use ogg::reading::PacketReader;
use opus::{Channels, packet};
use parking_lot::Mutex;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;
use symphonia::core::{
    codecs::audio::AudioDecoderOptions, errors::Error as Broken, formats::TrackType, io::MediaSourceStream,
};

/// The largest Opus packet: 120 ms.
const LARGEST: usize = 5760;
/// What a decoder needs to hear before it is right again, in instants: 80 ms, as the format asks.
const WARM_UP: usize = 3840;
/// No moment to go to.
const NOWHERE: usize = usize::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ClipError {
    #[error("not a sound that can be read")]
    Unreadable,
}

/// A sound, ready to be played as many times as needed. Opus stays compressed: an hour of it is
/// small, and would take a gigabyte once decoded.
pub struct Clip {
    content: Content,
    /// In instants at [`SAMPLE_RATE`].
    length: usize,
}

enum Content {
    Opus {
        packets: Vec<Vec<u8>>,
        /// When each one starts, what is to be skipped included.
        starts: Vec<u32>,
        /// Instants at the start that are not to be heard.
        skip: usize,
        gain: f32,
    },
    /// Both ears.
    Samples(Vec<[i16; 2]>),
}

impl Clip {
    /// Reads an OGG (Opus or Vorbis) or MP3 file. What comes after `longest` is left out.
    pub fn read(file: &[u8], longest: Duration) -> Result<Arc<Self>, ClipError> {
        let longest = (longest.as_secs_f64() * f64::from(SAMPLE_RATE)) as usize;
        let clip = opus(file, longest).or_else(|| decoded(file, longest)).filter(|clip| clip.length > 0);
        clip.map(Arc::new).ok_or(ClipError::Unreadable)
    }

    pub fn duration(&self) -> Duration {
        time(self.length)
    }

    /// All of it in one channel at [`crate::WORDS_RATE`], for what is said to be written.
    pub fn words(&self) -> Vec<f32> {
        const RATIO: usize = (SAMPLE_RATE / crate::WORDS_RATE) as usize;
        let (packets, skip, gain) = match &self.content {
            Content::Opus { packets, skip, gain, .. } => (packets, skip / RATIO, *gain),
            Content::Samples(samples) => {
                let sum = |part: &[[i16; 2]; RATIO]| part.iter().flatten().map(|s| f32::from(*s)).sum::<f32>();
                let (parts, _) = samples.as_chunks::<RATIO>();
                return parts.iter().map(|part| sum(part) / (RATIO * 2) as f32 / 32768.0).collect();
            }
        };
        let length = self.length / RATIO;
        let mut sound = Vec::with_capacity(skip + length);
        let Ok(mut decoder) = opus::Decoder::new(crate::WORDS_RATE, Channels::Mono) else { return sound };
        let mut samples = vec![0.0; LARGEST / RATIO];
        for data in packets {
            if sound.len() >= skip + length {
                break;
            }
            let wanted = packet::get_nb_samples(data, crate::WORDS_RATE).unwrap_or(0);
            let read = decoder.decode_float(data, &mut samples, false).unwrap_or(0);
            // One that is damaged is a silence.
            sound.extend(samples[..read].iter().map(|s| s * gain));
            sound.resize(sound.len() + wanted.saturating_sub(read), 0.0);
        }
        sound.drain(..skip.min(sound.len()));
        sound.truncate(length);
        sound
    }

    /// How loud each part is, from 0 to 255, for its shape to be drawn.
    pub fn shape(self: &Arc<Self>, parts: usize) -> Vec<u8> {
        let mut player = Player::new(self.clone(), 0);
        let part = self.length.div_ceil(parts.max(1)).max(TICK / 2);
        let (mut shape, mut loudest, mut heard, mut more) = (Vec::new(), 0f32, 0, true);
        while more {
            let mut tick = [0.0; TICK];
            more = player.add(&mut tick, 1.0, 1.0);
            loudest = loudest.max(crate::loudness(tick.iter().copied()));
            heard += TICK / 2;
            if heard >= part || !more {
                shape.push(loudest);
                (loudest, heard) = (0.0, 0);
            }
        }
        drawn(&shape, parts)
    }
}

/// From loudness to what a voice message shows: at most `parts` bytes, the loudest being 255.
pub fn drawn(loudness: &[f32], parts: usize) -> Vec<u8> {
    let (count, parts) = (loudness.len(), parts.clamp(1, loudness.len().max(1)));
    // Silence is not to be drawn as if it was loud.
    let most = loudness.iter().fold(0.02f32, |most, value| most.max(*value));
    (0..parts.min(count))
        .map(|part| {
            let range = part * count / parts..((part + 1) * count / parts).max(part * count / parts + 1);
            let value = loudness[range].iter().fold(0f32, |most, value| most.max(*value)) / most;
            // Quiet words show too.
            (value.powf(0.7) * 255.0).round() as u8
        })
        .collect()
}

fn time(instants: usize) -> Duration {
    Duration::from_secs_f64(instants as f64 / f64::from(SAMPLE_RATE))
}

/// RFC 7845. `None` for anything else, or what cannot be read.
fn opus(file: &[u8], longest: usize) -> Option<Clip> {
    let mut reader = PacketReader::new(Cursor::new(file));
    let head = reader.read_packet().ok()??;
    let (serial, head) = (head.stream_serial(), head.data);
    if !head.starts_with(b"OpusHead") || head.len() < 19 || head[8] >> 4 != 0 {
        return None;
    }
    // More channels come with a table, and nobody sends them.
    if !(1..=2).contains(&head[9]) || head[18] != 0 {
        return None;
    }
    let skip = usize::from(u16::from_le_bytes([head[10], head[11]]));
    let gain = f32::from(i16::from_le_bytes([head[16], head[17]])) / 256.0;
    let (mut packets, mut starts, mut at, mut end, mut tags) = (Vec::new(), Vec::new(), 0usize, None, true);
    // A file cut short plays as far as it goes.
    while let Ok(Some(packet)) = reader.read_packet() {
        if packet.stream_serial() != serial {
            continue;
        }
        // Who made it, and what they say of it.
        if std::mem::take(&mut tags) {
            continue;
        }
        let (last, granule) = (packet.last_in_stream(), packet.absgp_page());
        if readable(&packet.data) {
            let samples = packet::get_nb_samples(&packet.data, SAMPLE_RATE).unwrap_or(0);
            packets.push(packet.data);
            starts.push(u32::try_from(at).ok()?);
            at += samples;
        }
        if last {
            // The last packet is longer than what is left to hear.
            end = usize::try_from(granule).ok();
            break;
        }
        if at > longest.saturating_add(skip) {
            break;
        }
    }
    let end = end.filter(|end| *end <= at && *end + LARGEST > at).unwrap_or(at);
    let length = end.saturating_sub(skip).min(longest);
    let gain = 10f32.powf(gain / 20.0).min(crate::MAX_VOLUME);
    Some(Clip { content: Content::Opus { packets, starts, skip, gain }, length })
}

/// MP3 and Vorbis, whole: they are only there for the short sounds of the soundboard.
fn decoded(file: &[u8], longest: usize) -> Option<Clip> {
    let source = MediaSourceStream::new(Box::new(Cursor::new(file.to_vec())), Default::default());
    let probe = symphonia::default::get_probe();
    let mut format = probe.probe(&Default::default(), source, Default::default(), Default::default()).ok()?;
    let track = format.default_track(TrackType::Audio)?;
    let (track, parameters) = (track.id, track.codec_params.as_ref()?.audio()?.clone());
    let codecs = symphonia::default::get_codecs();
    let mut decoder = codecs.make_audio_decoder(&parameters, &AudioDecoderOptions::default()).ok()?;
    let (mut samples, mut given) = (Vec::<[i16; 2]>::new(), Vec::<f32>::new());
    let mut resampler: Option<(u32, Resampler)> = None;
    // A file can hold packets that give nothing, without end.
    let mut empty = 0;
    while samples.len() < longest && empty < 1000 {
        let Ok(Some(packet)) = format.next_packet() else { break };
        if packet.track_id != track {
            empty += 1;
            continue;
        }
        let heard = match decoder.decode(&packet) {
            Ok(heard) => heard,
            Err(Broken::DecodeError(_)) => {
                empty += 1;
                continue;
            }
            Err(_) => break,
        };
        let (rate, channels) = (heard.spec().rate(), heard.spec().channels().count());
        // What can be changed into ours, and is anything like a sound.
        if channels == 0 || !(8_000..=192_000).contains(&rate) {
            return None;
        }
        empty = if heard.frames() == 0 { empty + 1 } else { 0 };
        given.resize(heard.samples_interleaved(), 0.0);
        heard.copy_to_slice_interleaved(&mut given);
        let both = given.chunks_exact(channels).flat_map(|frame| [frame[0], frame[channels.min(2) - 1]]);
        let clean = |sample: f32| if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 };
        let both: Vec<f32> = both.map(clean).collect();
        if resampler.as_ref().is_none_or(|(known, _)| *known != rate) {
            resampler = Some((rate, Resampler::new(rate, SAMPLE_RATE, 2)));
        }
        let mut converted = Vec::new();
        let both = match &mut resampler {
            Some((rate, resampler)) if *rate != SAMPLE_RATE => {
                resampler.push(&both, &mut converted);
                &converted
            }
            _ => &both,
        };
        samples.extend(both.as_chunks::<2>().0.iter().map(|frame| frame.map(|sample| (sample * 32767.0) as i16)));
    }
    samples.truncate(longest);
    samples.shrink_to_fit();
    let length = samples.len();
    Some(Clip { content: Content::Samples(samples), length })
}

/// Goes through a clip, 10 ms at a time.
pub struct Player {
    clip: Arc<Clip>,
    /// The next instant to play.
    at: usize,
    decoder: Option<opus::Decoder>,
    /// The next packet.
    next: usize,
    /// What the last one gave, and the instant of its start.
    decoded: (usize, Vec<[i16; 2]>),
}

impl Player {
    pub fn new(clip: Arc<Clip>, at: usize) -> Self {
        let decoder = match &clip.content {
            Content::Opus { .. } => opus::Decoder::new(SAMPLE_RATE, Channels::Stereo).ok(),
            Content::Samples(_) => None,
        };
        let mut player = Self { clip, at: 0, decoder, next: 0, decoded: (0, Vec::new()) };
        player.go_to(at);
        player
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn go_to(&mut self, at: usize) {
        self.at = at.min(self.clip.length);
        if let (Content::Opus { starts, skip, .. }, Some(decoder)) = (&self.clip.content, &mut self.decoder) {
            let _ = decoder.reset_state();
            let from = (self.at + skip).saturating_sub(WARM_UP) as u32;
            self.next = starts.partition_point(|start| *start <= from).saturating_sub(1);
            self.decoded = (0, Vec::new());
        }
    }

    /// Adds the next 10 ms, for both ears. `false` once it is over.
    pub fn add(&mut self, output: &mut [f32; TICK], from: f32, to: f32) -> bool {
        for (index, frame) in output.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            if self.at >= self.clip.length {
                return false;
            }
            let Some(sample) = self.sample() else {
                self.at = self.clip.length;
                return false;
            };
            let gain = slide(from, to, index) / 32768.0;
            frame[0] += f32::from(sample[0]) * gain;
            frame[1] += f32::from(sample[1]) * gain;
            self.at += 1;
        }
        self.at < self.clip.length
    }

    /// `None` once nothing more can be read.
    fn sample(&mut self) -> Option<[i16; 2]> {
        let (packets, starts, skip, gain) = match &self.clip.content {
            Content::Samples(samples) => return samples.get(self.at).copied(),
            Content::Opus { packets, starts, skip, gain } => (packets, starts, skip, *gain),
        };
        let at = self.at + skip;
        while at >= self.decoded.0 + self.decoded.1.len() {
            let (packet, start) = (packets.get(self.next)?, *starts.get(self.next)? as usize);
            self.next += 1;
            let length = packet::get_nb_samples(packet, SAMPLE_RATE).unwrap_or(0);
            let mut samples = vec![0i16; LARGEST * 2];
            // One that is damaged is a silence.
            let _ = self.decoder.as_mut()?.decode(packet, &mut samples, false);
            samples.truncate(length * 2);
            self.decoded = (start, samples.as_chunks::<2>().0.to_vec());
        }
        let sample = self.decoded.1[at - self.decoded.0];
        Some(if gain == 1.0 { sample } else { sample.map(|s| (f32::from(s) * gain) as i16) })
    }
}

/// A clip that someone listens to: the interface leads it and watches it, from any thread. The
/// engine hears about a change once it is given the track again, see [`crate::Engine::listen`].
pub struct Track {
    clip: Arc<Clip>,
    at: AtomicUsize,
    wanted: AtomicUsize,
    paused: AtomicBool,
    over: AtomicBool,
    problem: Mutex<Option<Error>>,
}

impl Track {
    pub fn new(clip: Arc<Clip>) -> Arc<Self> {
        Arc::new(Self {
            clip,
            at: AtomicUsize::new(0),
            wanted: AtomicUsize::new(NOWHERE),
            paused: AtomicBool::new(false),
            over: AtomicBool::new(false),
            problem: Mutex::new(None),
        })
    }

    pub fn clip(&self) -> &Arc<Clip> {
        &self.clip
    }

    pub fn position(&self) -> Duration {
        let wanted = self.wanted.load(Relaxed);
        time(if wanted == NOWHERE { self.at.load(Relaxed) } else { wanted })
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Relaxed)
    }

    /// To its end, or stopped: it will not play any more.
    pub fn is_over(&self) -> bool {
        self.over.load(Relaxed)
    }

    pub fn pause(&self, paused: bool) {
        self.paused.store(paused, Relaxed);
    }

    pub fn go_to(&self, position: Duration) {
        let at = (position.as_secs_f64() * f64::from(SAMPLE_RATE)) as usize;
        self.wanted.store(at.min(self.clip.length), Relaxed);
    }

    pub fn stop(&self) {
        self.over.store(true, Relaxed);
    }

    /// Why it is over without having been heard: the speakers do not work.
    pub fn problem(&self) -> Option<Error> {
        self.problem.lock().clone()
    }

    pub(crate) fn fail(&self, error: Error) {
        *self.problem.lock() = Some(error);
        self.stop();
    }

    pub fn is_playing(&self) -> bool {
        !self.is_over() && !self.is_paused()
    }
}

/// Plays a [`Track`], without a click when it stops.
pub struct Listening {
    pub track: Arc<Track>,
    player: Player,
    gain: f32,
}

impl Listening {
    pub fn new(track: Arc<Track>) -> Self {
        let player = Player::new(track.clip.clone(), track.at.load(Relaxed));
        Self { track, player, gain: 0.0 }
    }

    /// Whether anything is left to hear now.
    pub fn sounds(&self) -> bool {
        self.track.is_playing() || self.gain > 0.0
    }

    /// `false` once it is over.
    pub fn add(&mut self, output: &mut [f32; TICK]) -> bool {
        let to = f32::from(u8::from(self.track.is_playing()));
        if to == 0.0 && self.gain == 0.0 {
            return !self.track.is_over();
        }
        let wanted = self.track.wanted.swap(NOWHERE, Relaxed);
        if wanted != NOWHERE {
            self.player.go_to(wanted);
        }
        let more = self.player.add(output, self.gain, to);
        self.gain = to;
        // One that was told to go elsewhere meanwhile goes on.
        self.track.at.store(self.player.at(), Relaxed);
        if !more && self.track.wanted.load(Relaxed) == NOWHERE {
            self.track.stop();
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::tests::tone;
    use crate::synthetic::measure;

    const LONG: Duration = Duration::from_secs(60);

    fn play(clip: &Arc<Clip>, from: usize) -> Vec<f32> {
        let mut player = Player::new(clip.clone(), from);
        let mut all = Vec::new();
        loop {
            let mut tick = [0.0; TICK];
            let more = player.add(&mut tick, 1.0, 1.0);
            all.extend(tick.as_chunks::<2>().0.iter().map(|frame| frame[0]));
            if !more {
                return all;
            }
        }
    }

    #[test]
    fn a_recording_comes_back_as_it_was() {
        let recorded = tone(440.0, 2.5);
        let clip = Clip::read(&recorded.file, LONG).unwrap();
        assert_eq!(clip.duration(), recorded.duration);
        let played = play(&clip, 0);
        assert!(played.len().abs_diff(120_000) <= 480, "{}", played.len());
        let (level, rest) = measure(&played[4800..110_000], SAMPLE_RATE, &[440.0]);
        assert!((level[0] - 0.25).abs() < 0.03 && rest < 0.02, "{level:?} {rest}");
        // From the middle, as if the start had been heard.
        let later = play(&clip, 60_000);
        assert!(later.len().abs_diff(60_000) <= 480);
        let apart = later[..4800].iter().zip(&played[60_000..]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(apart < 0.05, "{apart}");
        // Cut short, on purpose or not.
        assert_eq!(Clip::read(&recorded.file, Duration::from_secs(1)).unwrap().duration(), Duration::from_secs(1));
        let half = Clip::read(&recorded.file[..recorded.file.len() / 2], LONG).unwrap();
        assert!(half.duration() > Duration::from_millis(500) && half.duration() < Duration::from_secs(2));
    }

    /// Made with `ffmpeg -f lavfi -i "sine=440:duration=1" -ac 1`, at 44.1 kHz.
    #[test]
    fn sounds_of_the_soundboard_are_read() {
        for file in [&include_bytes!("../tests/data/tone.mp3")[..], include_bytes!("../tests/data/tone.ogg")] {
            let clip = Clip::read(file, LONG).unwrap();
            assert!(
                clip.duration().abs_diff(Duration::from_secs(1)) < Duration::from_millis(60),
                "{:?}",
                clip.duration()
            );
            let played = play(&clip, 0);
            let (level, rest) = measure(&played[9600..38_400], SAMPLE_RATE, &[440.0]);
            assert!(level[0] > 0.1 && rest < 0.01, "{level:?} {rest}");
            assert_eq!(clip.shape(10).len(), 10);
        }
    }

    #[test]
    fn what_strangers_send_does_no_harm() {
        for bad in [&b""[..], b"OggS", b"ID3", b"RIFF\0\0\0\0WAVEfmt ", &[0xff; 4000], &[0; 4000]] {
            assert!(Clip::read(bad, LONG).is_err());
        }
        let good = [
            tone(440.0, 0.5).file,
            include_bytes!("../tests/data/tone.mp3").to_vec(),
            include_bytes!("../tests/data/tone.ogg").to_vec(),
        ];
        // Always the same ones.
        let mut dice = 0x9E37_79B9_7F4A_7C15u64;
        let mut roll = |sides: usize| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            (dice >> 16) as usize % sides
        };
        let rounds = std::env::var("ROUNDS").map_or(600, |rounds| rounds.parse().unwrap());
        for round in 0..rounds {
            let mut file = good[round % 3].clone();
            for _ in 0..=roll(12) {
                let at = roll(file.len().max(1));
                file.resize(file.len().max(9), 0);
                match roll(4) {
                    0 => file[at] = roll(256) as u8,
                    1 => file[at] ^= 1 << roll(8),
                    2 => _ = file.drain(at..(at + roll(300)).min(file.len())),
                    _ => file.truncate(at.max(8)),
                }
            }
            if let Ok(clip) = Clip::read(&file, Duration::from_secs(6)) {
                assert!(clip.duration() <= Duration::from_secs(6));
                assert!(play(&clip, 0).iter().all(|sample| sample.abs() <= 1.0), "round {round}");
                play(&clip, clip.length / 2);
            }
        }
    }

    #[test]
    fn shapes_have_a_byte_for_each_part() {
        assert_eq!(drawn(&[0.0, 0.5, 1.0], 256), [0, 157, 255]);
        assert_eq!(drawn(&[0.1, 1.0, 0.0, 0.0], 2), [255, 0], "the loudest of each part");
        assert_eq!(drawn(&[0.0; 1000], 256), [0; 256], "silence stays flat");
        assert!(drawn(&[], 256).is_empty());
    }

    #[test]
    fn words_are_read_in_one_channel() {
        let recorded = tone(440.0, 2.0);
        for clip in [
            Clip::read(&recorded.file, LONG).unwrap(),
            Clip::read(include_bytes!("../tests/data/tone.mp3"), LONG).unwrap(),
        ] {
            let words = clip.words();
            let seconds = words.len() as f32 / crate::WORDS_RATE as f32;
            assert!((seconds - clip.duration().as_secs_f32()).abs() < 0.01, "{seconds}");
            let loud = words[words.len() / 2..].iter().fold(0f32, |most, s| most.max(s.abs()));
            assert!((0.05..1.0).contains(&loud), "{loud}");
        }
    }

    #[test]
    fn listening_stops_without_a_click() {
        let clip = Clip::read(&tone(440.0, 2.0).file, LONG).unwrap();
        let track = Track::new(clip);
        let mut listening = Listening::new(track.clone());
        let mut played = Vec::new();
        let mut tick = |listening: &mut Listening| {
            let mut tick = [0.0; TICK];
            let more = listening.add(&mut tick);
            played.extend(tick.as_chunks::<2>().0.iter().map(|frame| frame[0]));
            more
        };
        (0..20).for_each(|_| assert!(tick(&mut listening)));
        track.pause(true);
        (0..5).for_each(|_| assert!(tick(&mut listening)));
        assert!(!listening.sounds());
        assert_eq!(track.position(), Duration::from_millis(210), "the end of what was heard");
        track.go_to(Duration::from_secs(1));
        track.pause(false);
        (0..5).for_each(|_| assert!(tick(&mut listening)));
        assert_eq!(track.position(), Duration::from_millis(1050));
        track.stop();
        assert!(tick(&mut listening) && !tick(&mut listening));
        // The steepest slope of the tone itself is 0.015.
        assert!(played.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.03));
    }
}
