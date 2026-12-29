use crate::{Cue, Ring, SAMPLE_RATE};
use std::f32::consts::TAU;

/// When each note starts, in milliseconds, and its frequency. Computed, so that there is neither a
/// file to ship nor a licence to follow.
fn notes(cue: Cue) -> &'static [(u32, f32)] {
    match cue {
        Cue::Joined => &[(0, 523.25), (90, 783.99)],
        Cue::Left => &[(0, 587.33), (90, 392.0)],
        Cue::Muted => &[(0, 329.63)],
        Cue::Unmuted => &[(0, 493.88)],
        Cue::Disconnected => &[(0, 523.25), (110, 392.0), (220, 293.66)],
    }
}

/// How long a note rings, in samples.
const RING: u32 = SAMPLE_RATE / 5;
/// Well under voices.
const LOUDNESS: f32 = 0.11;

/// How a note sounds.
struct Voice {
    /// In samples.
    length: u32,
    /// How fast it dies away.
    decay: f32,
    loudness: f32,
}

const SHORT: Voice = Voice { length: RING, decay: 18.0, loudness: LOUDNESS };

impl Voice {
    fn sample(&self, age: u32, frequency: f32) -> f32 {
        let time = age as f32 / SAMPLE_RATE as f32;
        let turn = TAU * frequency * time;
        // Starts and ends at zero, or it would click.
        let edge = (time / 0.004).min(1.0) * (1.0 - age as f32 / self.length as f32);
        (turn.sin() + 0.25 * (2.0 * turn).sin()) * (-self.decay * time).exp() * edge * self.loudness
    }
}

/// How often a telephone rings, in samples.
const PERIOD: u32 = 3 * SAMPLE_RATE;
/// How long it takes to stop: at once, but without a click.
const HUSH: u32 = SAMPLE_RATE / 100;

/// A telephone: rings until told otherwise.
pub struct Ringer {
    ring: Ring,
    at: u32,
    /// How much of the end is left, once told to stop.
    left: Option<u32>,
}

impl Ringer {
    pub fn new(ring: Ring) -> Self {
        Self { ring, at: 0, left: None }
    }

    /// Whether it does so, and goes on.
    pub fn rings(&self, ring: Ring) -> bool {
        self.ring == ring && self.left.is_none()
    }

    pub fn stop(&mut self) {
        self.left.get_or_insert(HUSH);
    }

    pub fn is_over(&self) -> bool {
        self.left == Some(0)
    }

    pub fn add(&mut self, output: &mut [f32]) {
        const CALLED: Voice = Voice { length: SAMPLE_RATE * 6 / 10, decay: 6.0, loudness: 0.17 };
        const CALLING: Voice = Voice { length: SAMPLE_RATE / 2, decay: 5.0, loudness: 0.07 };
        let (voice, notes): (_, &[(u32, f32)]) = match self.ring {
            Ring::Called => {
                (CALLED, &[(0, 659.25), (160, 783.99), (320, 1046.5), (800, 659.25), (960, 783.99), (1120, 1046.5)])
            }
            Ring::Calling => (CALLING, &[(0, 392.0), (500, 392.0)]),
        };
        for frame in output.as_chunks_mut::<2>().0 {
            if self.is_over() {
                return;
            }
            let fade = self.left.as_mut().map_or(1.0, |left| {
                *left -= 1;
                *left as f32 / HUSH as f32
            });
            let ages = notes.iter().filter_map(|&(start, frequency)| {
                let age = self.at.checked_sub(start * (SAMPLE_RATE / 1000)).filter(|age| *age < voice.length)?;
                Some(voice.sample(age, frequency))
            });
            let sum = ages.sum::<f32>() * fade;
            for sample in frame {
                *sample += sum;
            }
            self.at = (self.at + 1) % PERIOD;
        }
    }
}

pub struct Player {
    notes: &'static [(u32, f32)],
    at: u32,
}

impl Player {
    pub fn new(cue: Cue) -> Self {
        Self { notes: notes(cue), at: 0 }
    }

    /// Adds the next samples, for both ears. `false` once it is over.
    pub fn add(&mut self, output: &mut [f32]) -> bool {
        for frame in output.as_chunks_mut::<2>().0 {
            let mut sum = 0.0;
            for &(start, frequency) in self.notes {
                let Some(age) = self.at.checked_sub(start * (SAMPLE_RATE / 1000)).filter(|age| *age < RING) else {
                    continue;
                };
                sum += SHORT.sample(age, frequency);
            }
            for sample in frame {
                *sample += sum;
            }
            self.at += 1;
        }
        let last = self.notes.last().map_or(0, |(start, _)| start * (SAMPLE_RATE / 1000));
        self.at < last + RING
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_are_short_quiet_and_do_not_click() {
        for cue in [Cue::Joined, Cue::Left, Cue::Muted, Cue::Unmuted, Cue::Disconnected] {
            let mut player = Player::new(cue);
            let mut sound = Vec::new();
            loop {
                let mut piece = [0.0; 960];
                let more = player.add(&mut piece);
                sound.extend(piece.as_chunks::<2>().0.iter().map(|frame| frame[0]));
                if !more {
                    break;
                }
            }
            assert!(sound.len() < 24_000, "{cue:?}");
            let peak = sound.iter().fold(0f32, |peak, sample| peak.max(sample.abs()));
            assert!((0.05..0.3).contains(&peak), "{cue:?}: {peak}");
            assert!(sound.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.03), "{cue:?}");
            assert!(sound[sound.len() - 1].abs() < 0.001);
        }
    }

    #[test]
    fn a_telephone_rings_again_and_stops_at_once() {
        for ring in [Ring::Called, Ring::Calling] {
            let mut ringer = Ringer::new(ring);
            let play = |ringer: &mut Ringer, samples: u32| {
                let mut piece = vec![0.0; samples as usize * 2];
                ringer.add(&mut piece);
                piece.as_chunks::<2>().0.iter().map(|frame| frame[0]).collect::<Vec<_>>()
            };
            let first = play(&mut ringer, PERIOD);
            assert_eq!(play(&mut ringer, PERIOD), first);
            let peak = first.iter().fold(0f32, |peak, sample| peak.max(sample.abs()));
            assert!((0.04..0.35).contains(&peak), "{ring:?}: {peak}");
            assert!(first.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.05), "{ring:?}");
            // In the middle of a note.
            play(&mut ringer, SAMPLE_RATE / 20);
            ringer.stop();
            let end = play(&mut ringer, 2 * HUSH);
            assert!(ringer.is_over() && end[HUSH as usize..].iter().all(|sample| *sample == 0.0));
            assert!(end.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.05), "{ring:?}");
        }
    }
}
