//! What each person of a call says, one sentence after the other, for a recogniser to write it. It reads the
//! frames as they come, apart from what is played: neither the volumes nor a sound turned off change it.

use opus::{Channels, Decoder};
use std::collections::HashMap;

/// Samples a second, in one channel, as recognisers want them.
pub const WORDS_RATE: u32 = 16_000;
/// The same in the clock of the frames.
const TICKS: u32 = crate::SAMPLE_RATE / WORDS_RATE;
/// The largest Opus packet: 120 ms.
const LARGEST: usize = WORDS_RATE as usize * 120 / 1000;
/// Without a frame for that long, in milliseconds, a sentence is over.
const PAUSE: u64 = 800;
/// Below, nobody speaks: some microphones stay open all the time.
const CALM: f32 = 0.006;
/// What is kept from before someone speaks.
const LEAD: usize = WORDS_RATE as usize / 5;
/// Shorter, it is a cough.
const SHORTEST: usize = WORDS_RATE as usize * 3 / 10;
/// Someone who never stops is written little by little.
const LONGEST: usize = WORDS_RATE as usize * 25;
/// What Discord sends before a pause.
const SILENCE: [u8; 3] = [0xF8, 0xFF, 0xFE];

/// What someone said between two pauses.
#[derive(Clone, PartialEq, Debug)]
pub struct Said {
    pub person: u64,
    /// In milliseconds, by the clock given with the frames.
    pub from: u64,
    /// At [`WORDS_RATE`], from -1 to 1.
    pub sound: Vec<f32>,
}

struct Voice {
    decoder: Decoder,
    /// Where the next frame is expected, in the clock of the frames.
    next: u32,
    from: u64,
    /// When the last frame came.
    last: u64,
    sound: Vec<f32>,
    /// Whether something was said in it, and for how many samples nothing has been.
    spoken: bool,
    calm: usize,
}

/// Cuts what people say into sentences.
#[derive(Default)]
pub struct Sentences {
    voices: HashMap<u64, Voice>,
    over: Vec<Said>,
}

impl Sentences {
    /// A frame of someone, received at `now`. Opus, already decrypted.
    pub fn receive(&mut self, person: u64, timestamp: u32, data: &[u8], now: u64) {
        if data == SILENCE || data.is_empty() {
            return;
        }
        let voice = match self.voices.entry(person) {
            std::collections::hash_map::Entry::Occupied(voice) => voice.into_mut(),
            std::collections::hash_map::Entry::Vacant(place) => {
                let Ok(decoder) = Decoder::new(WORDS_RATE, Channels::Mono) else { return };
                place.insert(Voice {
                    decoder,
                    next: timestamp,
                    from: now,
                    last: now,
                    sound: Vec::new(),
                    spoken: false,
                    calm: 0,
                })
            }
        };
        if voice.sound.is_empty() {
            (voice.from, voice.next) = (now, timestamp);
        }
        // Around zero, as the clock wraps.
        let ahead = timestamp.wrapping_sub(voice.next) as i32;
        if ahead < 0 {
            // Too late: what follows is written already.
            return;
        }
        let missing = (ahead as u32 / TICKS) as usize;
        if missing < WORDS_RATE as usize * PAUSE as usize / 1000 {
            voice.sound.resize(voice.sound.len() + missing, 0.0);
        }
        let mut samples = [0.0; LARGEST];
        // One that is damaged is a silence.
        let read = voice.decoder.decode_float(data, &mut samples, false).unwrap_or(0);
        voice.sound.extend_from_slice(&samples[..read]);
        (voice.next, voice.last) = (timestamp.wrapping_add(read as u32 * TICKS), now);
        let power = samples[..read].iter().map(|s| s * s).sum::<f32>() / read.max(1) as f32;
        if power.sqrt() >= CALM {
            (voice.spoken, voice.calm) = (true, 0);
        } else if voice.spoken {
            voice.calm += read;
        } else if let Some(early) = voice.sound.len().checked_sub(LEAD) {
            voice.sound.drain(..early);
            voice.from += early as u64 * 1000 / u64::from(WORDS_RATE);
        }
        if voice.calm >= WORDS_RATE as usize * PAUSE as usize / 1000 {
            self.over.extend(voice.end(person));
        }
        if voice.sound.len() >= LONGEST {
            self.over.extend(voice.end(person));
        }
    }

    /// The sentences that are over by now. To be asked several times a second.
    pub fn take(&mut self, now: u64) -> Vec<Said> {
        for (person, voice) in &mut self.voices {
            if !voice.sound.is_empty() && now.saturating_sub(voice.last) >= PAUSE {
                self.over.extend(voice.end(*person));
            }
        }
        std::mem::take(&mut self.over)
    }

    /// Ends every sentence, and forgets everybody.
    pub fn finish(&mut self) -> Vec<Said> {
        for (person, mut voice) in self.voices.drain() {
            self.over.extend(voice.end(person));
        }
        std::mem::take(&mut self.over)
    }
}

impl Voice {
    fn end(&mut self, person: u64) -> Option<Said> {
        let (sound, spoken) = (std::mem::take(&mut self.sound), std::mem::take(&mut self.spoken));
        let calm = std::mem::take(&mut self.calm);
        (spoken && sound.len() - calm.min(sound.len()) >= SHORTEST).then_some(Said { person, from: self.from, sound })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opus::{Application, Encoder};

    /// Frames of 20 ms of a tone.
    fn frames(count: usize) -> Vec<Vec<u8>> {
        let mut encoder = Encoder::new(48_000, Channels::Mono, Application::Voip).unwrap();
        let tone = |at: usize| 0.3 * (at as f32 * 300.0 * std::f32::consts::TAU / 48_000.0).sin();
        (0..count)
            .map(|frame| {
                let samples: Vec<f32> = (0..960).map(|at| tone(frame * 960 + at)).collect();
                let mut data = vec![0; 1275];
                let length = encoder.encode_float(&samples, &mut data).unwrap();
                data.truncate(length);
                data
            })
            .collect()
    }

    #[test]
    fn a_pause_ends_a_sentence() {
        let mut sentences = Sentences::default();
        let frames = frames(50);
        let start = u32::MAX - 20_000;
        for (i, frame) in frames.iter().enumerate() {
            // The clock wraps, one frame is lost and another one comes too late.
            if i != 10 {
                let at = start.wrapping_add(i as u32 * 960);
                sentences.receive(7, at, frame, 1000 + i as u64 * 20);
            }
            if i == 20 {
                sentences.receive(7, start.wrapping_add(10 * 960), &frames[10], 1400);
            }
        }
        sentences.receive(8, 0, &frames[0], 1500);
        sentences.receive(7, start.wrapping_add(50 * 960), &SILENCE, 2000);
        assert!(sentences.take(2500).is_empty(), "not for long enough");
        let said = sentences.take(2780);
        assert_eq!(said.len(), 1, "the other one only coughed");
        assert_eq!((said[0].person, said[0].from, said[0].sound.len()), (7, 1000, 16_000));
        let loud = said[0].sound[8000..].iter().fold(0f32, |most, s| most.max(s.abs()));
        assert!((0.2..0.5).contains(&loud), "{loud}");

        // Later, with another clock: a new sentence, which ends with everything else.
        for (i, frame) in frames.iter().enumerate() {
            sentences.receive(7, 5000 + i as u32 * 960, frame, 9000 + i as u64 * 20);
        }
        let said = sentences.finish();
        assert_eq!((said.len(), said[0].from), (1, 9000));
        assert!(sentences.take(u64::MAX).is_empty());
    }

    #[test]
    fn a_microphone_that_stays_open_pauses_too() {
        let mut encoder = Encoder::new(48_000, Channels::Mono, Application::Voip).unwrap();
        let mut sentences = Sentences::default();
        let mut said = Vec::new();
        // Two seconds without a word, one with, and so on.
        for i in 0..400u32 {
            let speaks = i % 150 >= 100;
            let sample = |at: u32| ((i * 960 + at) as f32 * 300.0 * std::f32::consts::TAU / 48_000.0).sin();
            let samples: Vec<f32> = (0..960).map(|at| sample(at) * if speaks { 0.3 } else { 0.001 }).collect();
            let mut data = vec![0; 1275];
            let length = encoder.encode_float(&samples, &mut data).unwrap();
            sentences.receive(7, i * 960, &data[..length], u64::from(i) * 20);
            said.extend(sentences.take(u64::from(i) * 20));
        }
        let from: Vec<_> = said.iter().map(|s| s.from / 100).collect();
        assert!(from.len() == 2 && (17..=20).contains(&from[0]) && (47..=50).contains(&from[1]), "{from:?}");
        assert!(said.iter().all(|s| (16_000..36_000).contains(&s.sound.len())));
        assert!(sentences.finish().is_empty());
    }

    #[test]
    fn someone_who_never_stops_is_written_all_the_same() {
        let mut sentences = Sentences::default();
        let frame = &frames(1)[0];
        for i in 0..1300u32 {
            sentences.receive(7, i * 960, frame, u64::from(i) * 20);
        }
        let said = sentences.take(26_000);
        assert_eq!((said.len(), said[0].sound.len()), (1, LONGEST));
        sentences.receive(9, 0, &[1, 2, 3, 4], 0);
    }
}
