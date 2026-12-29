//! What the jitter buffer (a port of WebRTC's NetEq) needs to know about Opus.

use crate::SAMPLE_RATE;
use neteq::api::audio_decoder::{
    AudioDecoder, AudioDecoderFactory, DecodeResult, EncodedAudioFrame, ParseResult, SpeechType,
};
use neteq::api::clock::Clock;
use neteq::{Config, NetEq, RtpHeader, RtpPacketInfo, SdpAudioFormat};
use opus::{Channels, packet};
use std::sync::Arc;

/// The number Discord gives Opus. Here it only has to be always the same.
const PAYLOAD: u8 = 120;
const CHANNELS: usize = 2;
/// The largest an Opus frame can be.
const LARGEST: usize = 1275;

/// One person's: puts frames back in order, waits for late ones as little as it can, and fills
/// what never came.
pub struct Buffer {
    neteq: NetEq,
    ssrc: u32,
}

impl Buffer {
    pub fn new(ssrc: u32, clock: Arc<dyn Clock>) -> Self {
        let mut neteq = NetEq::builder(Config::default()).decoder_factory(Arc::new(Factory)).clock(clock).build();
        neteq.register_payload_type(PAYLOAD.into(), &SdpAudioFormat::new("opus", 48_000, CHANNELS));
        Self { neteq, ssrc }
    }

    pub fn ssrc(&self) -> u32 {
        self.ssrc
    }

    pub fn insert(&mut self, sequence: u16, timestamp: u32, data: &[u8], received: i64) {
        let header = RtpHeader {
            marker_bit: false,
            payload_type: PAYLOAD,
            sequence_number: sequence,
            timestamp,
            ssrc: self.ssrc,
        };
        if let Err(error) = self.neteq.insert_packet(&header, data, RtpPacketInfo::new(&header, Some(received))) {
            tracing::debug!(%error, "frame of sound refused");
        }
    }

    /// Forgets the frames, not what was learned about the network.
    pub fn empty(&mut self) {
        self.neteq.flush_buffers();
    }

    /// The next 10 ms, both channels, and how many of the samples were made up.
    pub fn read<'a>(&mut self, frame: &'a mut neteq::AudioFrame) -> (&'a [i16], u64) {
        let before = self.neteq.lifetime_statistics().concealed_samples;
        let read = self.neteq.get_audio(frame, None);
        // A correction can take some of them back.
        let invented = self.neteq.lifetime_statistics().concealed_samples.saturating_sub(before);
        match read {
            Ok(_) if frame.num_channels == CHANNELS && frame.sample_rate_hz == SAMPLE_RATE as i32 => {
                (frame.data(), invented)
            }
            _ => (&[], invented),
        }
    }

    pub fn delay(&self) -> u32 {
        self.neteq.filtered_current_delay_ms().max(0) as u32
    }
}

/// Whether the content can be given to the decoder at all. Strangers send it.
pub fn readable(data: &[u8]) -> bool {
    duration(data).is_some_and(|samples| samples > 0 && samples <= 5760)
        && packet::parse(data).is_ok_and(|parsed| parsed.frames.iter().all(|frame| frame.len() <= LARGEST))
}

fn duration(data: &[u8]) -> Option<usize> {
    packet::get_nb_samples(data, SAMPLE_RATE).ok()
}

/// Whether it repeats the previous frame at a lower quality, as RFC 6716 lays it out in 4.2.3 and 4.2.4.
fn repeats_previous(data: &[u8]) -> bool {
    let Some(&toc) = data.first() else { return false };
    // Above, there is no part that could hold it.
    if toc & 0x80 != 0 {
        return false;
    }
    let (Ok(length), Ok(parsed)) = (packet::get_samples_per_frame(data, SAMPLE_RATE), packet::parse(data)) else {
        return false;
    };
    let Some(&first) = parsed.frames.first().and_then(|frame| frame.first()) else { return false };
    let frames = (length / 960).max(1);
    let both = toc & 4 != 0;
    (first >> (7 - frames)) & 1 == 1 || (both && (first >> (6 - 2 * frames)) & 1 == 1)
}

struct Factory;

impl AudioDecoderFactory for Factory {
    fn make_decoder(&self, _: &SdpAudioFormat) -> Option<Box<dyn AudioDecoder>> {
        Some(Box::new(Decoder(opus::Decoder::new(SAMPLE_RATE, Channels::Stereo).ok()?)))
    }
}

struct Decoder(opus::Decoder);

struct Frame {
    data: Arc<[u8]>,
    duration: usize,
    /// The copy of the previous frame that this packet holds.
    repeated: bool,
}

impl EncodedAudioFrame for Frame {
    fn duration(&self) -> usize {
        self.duration
    }

    fn decode(&self, decoder: &mut dyn AudioDecoder, decoded: &mut [i16]) -> Option<DecodeResult> {
        let mut speech_type = SpeechType::Speech;
        let rate = SAMPLE_RATE as i32;
        let count = if self.repeated {
            decoder.decode_redundant(&self.data, rate, decoded, &mut speech_type)
        } else {
            decoder.decode(&self.data, rate, decoded, &mut speech_type)
        };
        Some(DecodeResult { num_decoded_samples: usize::try_from(count).ok()?, speech_type })
    }
}

impl AudioDecoder for Decoder {
    fn parse_payload(&mut self, payload: Vec<u8>, timestamp: u32) -> Vec<ParseResult> {
        let Some(duration) = duration(&payload) else { return Vec::new() };
        let repeats = repeats_previous(&payload);
        let data: Arc<[u8]> = payload.into();
        let mut frames = Vec::with_capacity(2);
        if repeats {
            let frame = Frame { data: data.clone(), duration, repeated: true };
            frames.push(ParseResult::new(timestamp.wrapping_sub(duration as u32), 1, Box::new(frame)));
        }
        frames.push(ParseResult::new(timestamp, 0, Box::new(Frame { data, duration, repeated: false })));
        frames
    }

    fn decode_internal(&mut self, encoded: &[u8], _: i32, decoded: &mut [i16], _: &mut SpeechType) -> i32 {
        self.0.decode(encoded, decoded, false).map_or(-1, |count| (count * CHANNELS) as i32)
    }

    fn decode_redundant_internal(&mut self, encoded: &[u8], _: i32, decoded: &mut [i16], _: &mut SpeechType) -> i32 {
        let Some(wanted) = duration(encoded).map(|samples| samples * CHANNELS) else { return -1 };
        let Some(decoded) = decoded.get_mut(..wanted) else { return -1 };
        self.0.decode(encoded, decoded, true).map_or(-1, |count| (count * CHANNELS) as i32)
    }

    fn reset(&mut self) {
        let _ = self.0.reset_state();
    }

    fn packet_duration(&self, encoded: &[u8]) -> i32 {
        duration(encoded).map_or(-1, |samples| samples as i32)
    }

    fn packet_duration_redundant(&self, encoded: &[u8]) -> i32 {
        self.packet_duration(encoded)
    }

    fn packet_has_fec(&self, encoded: &[u8]) -> bool {
        repeats_previous(encoded)
    }

    fn sample_rate_hz(&self) -> i32 {
        SAMPLE_RATE as i32
    }

    fn channels(&self) -> usize {
        CHANNELS
    }
}
