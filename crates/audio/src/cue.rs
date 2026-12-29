use crate::{Cue, SAMPLE_RATE};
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
                let time = age as f32 / SAMPLE_RATE as f32;
                let turn = TAU * frequency * time;
                // Starts and ends at zero, or it would click.
                let edge = (time / 0.004).min(1.0) * (1.0 - age as f32 / RING as f32);
                sum += (turn.sin() + 0.25 * (2.0 * turn).sin()) * (-18.0 * time).exp() * edge;
            }
            for sample in frame {
                *sample += sum * LOUDNESS;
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
}
