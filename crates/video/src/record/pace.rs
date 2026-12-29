//! How many pictures, and how large, for what the network carries.

use crate::{Content, Format, MAX_LAYERS, Settings, picture};
use std::time::{Duration, Instant};

/// Bits for each point of a picture below which it is no longer clear: 1080p at 30 a second and
/// 2.8 Mb/s, 720p at 1.25 Mb/s.
const CLEAR: f64 = 0.045;
/// Never fewer pictures of a screen than this, however bad they are.
const FEWEST: u32 = 5;
/// Sizes of a camera when the network cannot carry the whole one.
const SCALES: [f64; 4] = [1.0, 0.75, 0.5, 0.375];
/// The network must have been too slow, or fast enough, for this long: another size takes a whole
/// picture.
const SLOWER: Duration = Duration::from_secs(1);
const FASTER: Duration = Duration::from_secs(5);

/// What is made of the source.
#[derive(Default)]
pub struct Plan {
    scale: usize,
    /// Since when another one would be better.
    since: Option<(usize, Instant)>,
}

/// The share of the small layer.
pub fn share(bitrate: u32, layers: usize) -> [u32; MAX_LAYERS] {
    // A quarter of the surface, for a fifth of the rate.
    let small = if layers > 1 { bitrate / 5 } else { 0 };
    [bitrate - small, small]
}

fn rate(size: (u32, u32), framerate: f64) -> f64 {
    f64::from(size.0) * f64::from(size.1) * framerate * CLEAR
}

impl Plan {
    /// The best size for a source of that one. `now` tells how long the rate has been what it is.
    pub fn size(&mut self, source: (u32, u32), settings: &Settings, bitrate: u32, now: Instant) -> (u32, u32) {
        let best = picture::fit(source, (settings.width, settings.height));
        if settings.content == Content::Detail {
            return best;
        }
        let scaled = |scale: usize| {
            let side = |length: u32| ((f64::from(length) * SCALES[scale] / 2.0).round() as u32 * 2).max(2);
            (side(best.0), side(best.1))
        };
        let carried = |scale: &usize| f64::from(bitrate) >= rate(scaled(*scale), settings.framerate.into());
        let wanted = (0..SCALES.len()).find(carried).unwrap_or(SCALES.len() - 1);
        match self.since {
            _ if wanted == self.scale => self.since = None,
            Some((scale, since)) if (scale > self.scale) == (wanted > self.scale) => {
                let long = if wanted > self.scale { SLOWER } else { FASTER };
                if now.duration_since(since) >= long {
                    (self.scale, self.since) = (wanted, None);
                }
            }
            _ => self.since = Some((wanted, now)),
        }
        scaled(self.scale)
    }

    /// Pictures a second, at most.
    pub fn framerate(size: (u32, u32), settings: &Settings, bitrate: u32) -> u32 {
        let most = settings.framerate.max(1);
        if settings.content == Content::Motion {
            return most;
        }
        ((f64::from(bitrate) / rate(size, 1.0)) as u32).clamp(FEWEST.min(most), most)
    }

    pub fn formats(size: (u32, u32), settings: &Settings, bitrate: u32) -> Vec<Format> {
        let layers = usize::from(settings.layers).clamp(1, MAX_LAYERS);
        let sizes = [size, half(size)];
        let format = |((width, height), bitrate)| Format { width, height, framerate: settings.framerate, bitrate };
        sizes.into_iter().zip(share(bitrate, layers)).take(layers).map(format).collect()
    }
}

/// Of the small layer.
pub fn half((width, height): (u32, u32)) -> (u32, u32) {
    let side = |length: u32| (length / 4 * 2).max(2);
    (side(width), side(height))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: (u32, u32) = (1920, 1080);

    #[test]
    fn a_screen_gives_fewer_pictures_and_stays_sharp() {
        let settings = Settings { width: 1920, height: 1080, ..Settings::default() };
        let rates = [4_000_000, 1_500_000, 600_000, 100_000].map(|rate| Plan::framerate(HD, &settings, rate));
        assert_eq!(rates, [30, 16, 6, 5]);
        let mut plan = Plan::default();
        let now = Instant::now();
        assert_eq!(plan.size(HD, &settings, 100_000, now), HD);
        assert_eq!(plan.size(HD, &settings, 100_000, now + Duration::from_secs(60)), HD);
        let few = Settings { framerate: 3, ..settings };
        assert_eq!(Plan::framerate(HD, &few, 100_000), 3);
    }

    #[test]
    fn a_camera_gives_smaller_ones_but_not_at_each_hiccup() {
        let settings = Settings { content: Content::Motion, layers: 2, ..Settings::default() };
        let mut plan = Plan::default();
        let start = Instant::now();
        let mut at =
            |seconds: f64, rate| plan.size((1280, 720), &settings, rate, start + Duration::from_secs_f64(seconds));
        assert_eq!(at(0.0, 2_000_000), (1280, 720));
        assert_eq!(at(1.0, 500_000), (1280, 720));
        assert_eq!(at(1.5, 2_000_000), (1280, 720));
        assert_eq!(at(2.0, 500_000), (1280, 720));
        assert_eq!(at(3.1, 500_000), (640, 360));
        assert_eq!(at(3.2, 2_000_000), (640, 360));
        assert_eq!(at(7.0, 2_000_000), (640, 360));
        assert_eq!(at(8.3, 2_000_000), (1280, 720));
        assert_eq!(Plan::framerate((640, 360), &settings, 1), 30);

        let formats = Plan::formats((1280, 720), &settings, 2_500_000);
        assert_eq!(
            formats.iter().map(|f| (f.width, f.height, f.bitrate)).collect::<Vec<_>>(),
            [(1280, 720, 2_000_000), (640, 360, 500_000)]
        );
    }
}
