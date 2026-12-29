use std::f64::consts::PI;

/// Positions between two samples for which the filter is computed; others are interpolated.
const PHASES: usize = 128;
/// Zero crossings of the filter on each side: more is sharper, and later.
const CROSSINGS: f64 = 12.0;

/// Changes the rate of a sound as it comes: devices rarely all run at 48 kHz.
pub struct Resampler {
    channels: usize,
    /// Samples read for each one written.
    step: f64,
    /// Where the next one is, in samples from the start of `kept`.
    at: f64,
    taps: usize,
    filter: Vec<f32>,
    kept: Vec<f32>,
}

impl Resampler {
    pub fn new(from: u32, to: u32, channels: usize) -> Self {
        let step = f64::from(from) / f64::from(to);
        // Below the highest frequency that both rates can hold.
        let cutoff = 0.92 * (1.0 / step).min(1.0);
        let half = (CROSSINGS / cutoff).ceil() as usize;
        let taps = 2 * half;
        let mut filter = Vec::with_capacity((PHASES + 1) * taps);
        for phase in 0..=PHASES {
            let row: Vec<f64> = (0..taps)
                .map(|tap| {
                    let x = tap as f64 - (half as f64 - 1.0) - phase as f64 / PHASES as f64;
                    let window = 0.5 + 0.5 * (PI * x / half as f64).clamp(-PI, PI).cos();
                    let x = PI * cutoff * x;
                    window * if x == 0.0 { 1.0 } else { x.sin() / x }
                })
                .collect();
            let sum: f64 = row.iter().sum();
            filter.extend(row.iter().map(|value| (value / sum) as f32));
        }
        Self { channels, step, at: 0.0, taps, filter, kept: vec![0.0; (half - 1) * channels] }
    }

    /// Appends to `output` what can already be known.
    pub fn push(&mut self, input: &[f32], output: &mut Vec<f32>) {
        self.kept.extend_from_slice(input);
        let held = self.kept.len() / self.channels;
        while self.at as usize + self.taps <= held {
            let start = self.at as usize;
            let phase = self.at.fract() * PHASES as f64;
            let (row, between) = (phase as usize, phase.fract() as f32);
            let low = &self.filter[row * self.taps..][..self.taps];
            let high = &self.filter[(row + 1) * self.taps..][..self.taps];
            let window = &self.kept[start * self.channels..][..self.taps * self.channels];
            for channel in 0..self.channels {
                let samples = window[channel..].iter().step_by(self.channels);
                let sum: f32 = samples
                    .zip(low.iter().zip(high))
                    .map(|(sample, (low, high))| sample * (low + (high - low) * between))
                    .sum();
                output.push(sum);
            }
            self.at += self.step;
        }
        let done = (self.at as usize).min(held);
        self.kept.drain(..done * self.channels);
        self.at -= done as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::measure;

    #[test]
    fn tones_survive_every_usual_rate() {
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (16_000, 48_000), (8_000, 48_000), (96_000, 48_000)] {
            let tone: Vec<f32> = (0..from)
                .map(|i| 0.5 * (2.0 * std::f32::consts::PI * (i as f64 * 1000.0 / from as f64).fract() as f32).sin())
                .collect();
            let mut resampler = Resampler::new(from, to, 1);
            let mut output = Vec::new();
            // In uneven pieces, as devices give them.
            for (index, piece) in tone.chunks(441).enumerate() {
                let (a, b) = piece.split_at(piece.len() * (index % 3) / 3);
                resampler.push(a, &mut output);
                resampler.push(b, &mut output);
            }
            assert!(output.len().abs_diff(to as usize) < 200, "{from} to {to}: {} samples", output.len());
            let middle = &output[to as usize / 10..to as usize * 9 / 10];
            let (level, rest) = measure(middle, to, &[1000.0]);
            assert!((level[0] - 0.5).abs() < 0.005, "{from} to {to}: {level:?}");
            assert!(rest < 1e-4, "{from} to {to}: {rest} of noise");
        }
    }

    #[test]
    fn what_a_lower_rate_cannot_hold_is_removed_instead_of_folded() {
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 0.25).sin()).collect();
        let mut output = Vec::new();
        Resampler::new(48_000, 16_000, 1).push(&tone, &mut output);
        assert!(output[100..].iter().all(|sample| sample.abs() < 0.01));
    }
}
