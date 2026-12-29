//! What keeps a sum of loud voices, each up to 400 %, bearable: it turns the whole down just
//! before a peak instead of cutting the peak off.

/// Of the loudest sample that leaves: -1 dB, since some converters go over between two samples.
pub const CEILING: f32 = 0.891;
/// How long in advance peaks are seen: 2 ms, which is also the delay added.
const AHEAD: usize = 96;
/// Back to normal in about 100 ms.
const RELEASE: f32 = 1.0 / 4800.0;

pub struct Limiter<const CHANNELS: usize> {
    delayed: [[f32; CHANNELS]; AHEAD],
    /// What each delayed sample needs.
    needed: [f32; AHEAD],
    /// The least of them.
    lowest: f32,
    /// The gain of the last moments, whose mean is applied: steps would be heard.
    recent: [f32; AHEAD],
    at: usize,
    gain: f32,
    /// Nothing has needed anything for a whole turn.
    calm: usize,
}

impl<const CHANNELS: usize> Limiter<CHANNELS> {
    pub fn new() -> Self {
        Self {
            delayed: [[0.0; CHANNELS]; AHEAD],
            needed: [1.0; AHEAD],
            lowest: 1.0,
            recent: [1.0; AHEAD],
            at: 0,
            gain: 1.0,
            calm: AHEAD,
        }
    }

    pub fn run(&mut self, samples: &mut [f32]) {
        // Kept as a sum along the way, and counted again each time so that errors do not add up.
        let mut sum: f32 = self.recent.iter().sum();
        for frame in samples.as_chunks_mut::<CHANNELS>().0 {
            for sample in frame.iter_mut() {
                // 25 loud people at 400 % are under this.
                *sample = if sample.is_finite() { sample.clamp(-256.0, 256.0) } else { 0.0 };
            }
            let peak = frame.iter().fold(0f32, |peak, sample| peak.max(sample.abs()));
            let needed = if peak > CEILING { CEILING / peak } else { 1.0 };
            self.calm = if needed < 1.0 { 0 } else { self.calm + 1 };
            // The sample that leaves now still counts.
            if self.calm > 2 * AHEAD && self.gain > 0.9999 {
                self.gain = 1.0;
            } else {
                let lowest = self.lowest.min(needed);
                self.gain = if lowest < self.gain { lowest } else { self.gain + (lowest - self.gain) * RELEASE };
            }
            sum += self.gain - self.recent[self.at];
            self.recent[self.at] = self.gain;
            let forgotten = std::mem::replace(&mut self.needed[self.at], needed);
            if needed <= self.lowest {
                self.lowest = needed;
            } else if forgotten <= self.lowest {
                // Rare: looking through them all each time would cost more than the rest.
                self.lowest = self.needed.iter().fold(1.0, |lowest, needed| lowest.min(*needed));
            }
            let applied = sum / AHEAD as f32;
            let leaving = std::mem::replace(&mut self.delayed[self.at], *frame);
            for (sample, leaving) in frame.iter_mut().zip(leaving) {
                *sample = (leaving * applied).clamp(-1.0, 1.0);
            }
            self.at = (self.at + 1) % AHEAD;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::measure;

    fn tone(frequency: f32, amplitude: f32) -> Vec<f32> {
        (0..48_000)
            .flat_map(|i| [amplitude * (i as f32 * frequency * std::f32::consts::TAU / 48_000.0).sin(); 2])
            .collect()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |peak, sample| peak.max(sample.abs()))
    }

    #[test]
    fn leaves_ordinary_sound_alone() {
        let sound = tone(440.0, 0.8);
        let mut output = sound.clone();
        Limiter::<2>::new().run(&mut output);
        for (before, after) in sound.iter().zip(&output[2 * AHEAD..]) {
            assert!((before - after).abs() < 1e-5);
        }
    }

    #[test]
    fn never_goes_over_whatever_comes() {
        let mut noise = 1u32;
        let mut limiter = Limiter::<2>::new();
        for round in 0..200 {
            let loud = if round % 3 == 0 { 25.0 } else { 0.5 };
            let mut samples: Vec<f32> = (0..960)
                .map(|_| {
                    noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    loud * (noise as f32 / u32::MAX as f32 * 2.0 - 1.0)
                })
                .collect();
            limiter.run(&mut samples);
            assert!(peak(&samples) <= CEILING + 0.001, "{}", peak(&samples));
        }
        let mut broken = [f32::NAN, 0.0, f32::INFINITY, 0.1, f32::MAX, f32::MIN];
        limiter.run(&mut broken);
        let mut after = [0.1; 960];
        limiter.run(&mut after);
        assert!(peak(&after) <= CEILING + 0.001);
    }

    #[test]
    fn a_voice_at_four_hundred_percent_stays_clean() {
        let mut output = tone(440.0, 0.8 * 4.0);
        Limiter::<2>::new().run(&mut output);
        let left: Vec<f32> = output.chunks(2).skip(4800).map(|frame| frame[0]).collect();
        let (level, rest) = measure(&left, 48_000, &[440.0]);
        assert!(level[0] > 0.85 && level[0] <= CEILING + 0.001, "{level:?}");
        // Cutting the peaks off would give 20 %.
        assert!(rest < 0.001, "{rest}");
    }
}
