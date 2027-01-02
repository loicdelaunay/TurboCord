//! What the people of the demo show: a screen where something moves, and a camera in front of
//! somebody drawn with a few shapes. Encoded for real, by OpenH264 made from its source.

use std::{
    f32::consts::TAU,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};
use turbocord_core::{
    Core,
    video::{Image, Settings, System, testing::Painter, this_program},
};

const SCREEN: (u32, u32) = (1920, 1080);
const CAMERA: (u32, u32) = (1280, 720);

/// Draws for as long as it is kept.
pub struct Studio {
    pub painter: Painter,
    over: Arc<AtomicBool>,
}

impl Drop for Studio {
    fn drop(&mut self) {
        self.over.store(true, Relaxed);
    }
}

impl Studio {
    /// `look` tells people apart. Nothing is drawn for a video that nobody asked for.
    pub fn new(look: usize, (screen, camera): (bool, bool)) -> Self {
        let studio = Self { painter: Painter::default(), over: Arc::default() };
        for (camera, wanted, pace) in [(false, screen, 40), (true, camera, 50)] {
            let (painter, over) = (studio.painter.clone(), studio.over.clone());
            let draw = move || {
                let start = Instant::now();
                while !over.load(Relaxed) {
                    let from = Instant::now();
                    let time = start.elapsed().as_secs_f32();
                    let image = if camera { portrait(time, look) } else { dashboard(time) };
                    painter.paint_image(camera, &image);
                    thread::sleep(Duration::from_millis(pace).saturating_sub(from.elapsed()));
                }
            };
            if wanted {
                thread::spawn(draw);
            }
        }
        studio
    }

    pub fn backend(&self) -> System {
        System::built(this_program(), self.painter.clone())
    }

    /// To be called once in the call.
    pub fn show(&self, core: &Core, (screen, camera): (bool, bool)) -> turbocord_core::Result<()> {
        if screen {
            let channel = core.read(|s| s.call.as_ref().map(|call| call.channel));
            let channel = channel.ok_or(turbocord_core::state::VideoEnd::NoCall)?;
            let settings = Settings { width: SCREEN.0, height: SCREEN.1, ..Settings::default() };
            let share = turbocord_core::state::Share {
                channel,
                source: Painter::source(false),
                name: "Chart".into(),
                settings,
                sound: None,
            };
            core.start_sharing(share)?;
            // As the application does for its own.
            let core = core.clone();
            let still = dashboard(3.0);
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let pixels = still.pixels.chunks(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
                let whole = image::RgbImage::from_raw(still.width, still.height, pixels).unwrap();
                let small = image::imageops::thumbnail(&whole, 480, 270);
                let mut file = std::io::Cursor::new(Vec::new());
                small.write_to(&mut file, image::ImageFormat::Png).unwrap();
                if let Err(e) = core.set_stream_preview(file.into_inner()).await {
                    println!("no preview: {e}");
                }
            });
        }
        if camera {
            core.turn_camera(Some((Painter::source(true), core.read(|s| s.settings.video.camera()))))?;
        }
        Ok(())
    }
}

type Ink = [u8; 3];

/// Blue, green, red and opacity, row after row.
struct Canvas {
    size: (u32, u32),
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(size: (u32, u32), ink: Ink) -> Self {
        let [r, g, b] = ink;
        Self { size, pixels: [b, g, r, 255].repeat((size.0 * size.1) as usize) }
    }

    /// Every point of a box for which `cover` says how much of it is covered, from 0 to 1.
    fn fill(&mut self, at: (f32, f32), size: (f32, f32), ink: Ink, cover: impl Fn(f32, f32) -> f32) {
        let clamp = |v: f32, most: u32| v.clamp(0.0, most as f32) as u32;
        let (left, right) = (clamp(at.0, self.size.0), clamp((at.0 + size.0).ceil(), self.size.0));
        let (top, bottom) = (clamp(at.1, self.size.1), clamp((at.1 + size.1).ceil(), self.size.1));
        for y in top..bottom {
            for x in left..right {
                let part = cover(x as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0);
                if part > 0.0 {
                    let place = ((y * self.size.0 + x) * 4) as usize;
                    for (point, ink) in self.pixels[place..place + 3].iter_mut().zip([ink[2], ink[1], ink[0]]) {
                        *point = (f32::from(*point) + (f32::from(ink) - f32::from(*point)) * part) as u8;
                    }
                }
            }
        }
    }

    fn block(&mut self, x: f32, y: f32, width: f32, height: f32, radius: f32, ink: Ink) {
        let (middle, half) = ((x + width / 2.0, y + height / 2.0), (width / 2.0 - radius, height / 2.0 - radius));
        self.fill((x, y), (width, height), ink, |px, py| {
            let (dx, dy) = (((px - middle.0).abs() - half.0).max(0.0), ((py - middle.1).abs() - half.1).max(0.0));
            radius - dx.hypot(dy) + 0.5
        });
    }

    fn oval(&mut self, x: f32, y: f32, wide: f32, high: f32, ink: Ink) {
        self.fill((x - wide, y - high), (wide * 2.0, high * 2.0), ink, |px, py| {
            (1.0 - ((px - x) / wide).hypot((py - y) / high)) * wide.min(high)
        });
    }

    fn image(self) -> Image {
        Image { width: self.size.0, height: self.size.1, timestamp: 0, pixels: self.pixels }
    }
}

/// Charts that live, without a word: nothing to translate.
fn dashboard(time: f32) -> Image {
    const BACK: Ink = [0x16, 0x1B, 0x26];
    const CARD: Ink = [0x22, 0x2A, 0x3A];
    const FAINT: Ink = [0x35, 0x40, 0x56];
    const INKS: [Ink; 4] = [[0x7C, 0x9C, 0xFF], [0x4F, 0xD1, 0xB0], [0xFF, 0xB4, 0x6B], [0xF2, 0x7E, 0xA6]];
    let mut c = Canvas::new(SCREEN, BACK);
    // Its own sidebar.
    c.block(40.0, 40.0, 250.0, 1000.0, 24.0, CARD);
    for i in 0..7u8 {
        let y = 90.0 + 74.0 * f32::from(i);
        let ink = if usize::from(i) == (time / 4.0) as usize % 7 { INKS[0] } else { FAINT };
        c.block(76.0, y, 34.0, 34.0, 10.0, ink);
        c.block(128.0, y + 9.0, 70.0 + f32::from(i * 37 % 60), 16.0, 8.0, ink);
    }
    // Four figures.
    for (i, ink) in INKS.into_iter().enumerate() {
        let x = 330.0 + 392.0 * i as f32;
        c.block(x, 40.0, 362.0, 170.0, 24.0, CARD);
        c.block(x + 30.0, 72.0, 90.0, 14.0, 7.0, FAINT);
        c.block(x + 30.0, 108.0, 150.0, 30.0, 10.0, ink);
        c.block(x + 30.0, 164.0, 300.0, 12.0, 6.0, FAINT);
        let part = 0.5 + 0.4 * (time * 0.4 + i as f32).sin();
        c.block(x + 30.0, 164.0, 300.0 * part, 12.0, 6.0, ink);
    }
    // A curve that moves on.
    c.block(330.0, 250.0, 1000.0, 420.0, 24.0, CARD);
    for i in 0..5u8 {
        c.block(370.0, 320.0 + 70.0 * f32::from(i), 920.0, 2.0, 1.0, FAINT);
    }
    for (curve, ink) in INKS.into_iter().take(2).enumerate() {
        let height = |x: f32| {
            let at = x / 150.0 + time * 0.5 + curve as f32 * 1.7;
            470.0 + 60.0 * at.sin() + 36.0 * (at * 2.3).sin() - 50.0 * curve as f32
        };
        c.fill((370.0, 290.0), (920.0, 340.0), ink, |x, y| {
            let slope = (height(x + 1.0) - height(x - 1.0)) / 2.0;
            3.5 - (y - height(x)).abs() / slope.hypot(1.0)
        });
        c.oval(1290.0, height(1290.0), 9.0, 9.0, ink);
    }
    // Bars.
    c.block(330.0, 710.0, 1000.0, 330.0, 24.0, CARD);
    for i in 0..18u8 {
        let high = 120.0 + 90.0 * (time * 0.7 + f32::from(i) * 0.6).sin();
        c.block(372.0 + 51.0 * f32::from(i), 1000.0 - high, 32.0, high, 9.0, INKS[usize::from(i % 3 == 1)]);
    }
    // A ring that turns, and a list.
    c.block(1370.0, 250.0, 510.0, 420.0, 24.0, CARD);
    c.fill((1465.0, 300.0), (320.0, 320.0), INKS[2], |x, y| {
        let (dx, dy) = (x - 1625.0, y - 460.0);
        let turn = ((dy.atan2(dx) / TAU + 1.25 - time * 0.03) % 1.0 - 0.68) * -400.0;
        (24.0 - (dx.hypot(dy) - 130.0).abs()).min(turn)
    });
    c.fill((1465.0, 300.0), (320.0, 320.0), INKS[3], |x, y| {
        let (dx, dy) = (x - 1625.0, y - 460.0);
        let turn = ((dy.atan2(dx) / TAU + 1.25 - time * 0.03) % 1.0 - 0.7) * 400.0;
        (24.0 - (dx.hypot(dy) - 130.0).abs()).min(turn)
    });
    c.block(1370.0, 710.0, 510.0, 330.0, 24.0, CARD);
    for i in 0..5u8 {
        let y = 744.0 + 56.0 * f32::from(i);
        c.oval(1424.0, y + 18.0, 17.0, 17.0, INKS[usize::from(i) % 4]);
        c.block(1460.0, y + 10.0, 170.0 + f32::from(i * 53 % 90), 16.0, 8.0, FAINT);
        c.block(1780.0, y + 10.0, 60.0, 16.0, 8.0, INKS[1]);
    }
    c.image()
}

/// Somebody who moves a little, in front of a wall.
fn portrait(time: f32, look: usize) -> Image {
    const WALLS: [Ink; 3] = [[0xCF, 0xDD, 0xE8], [0xE9, 0xDC, 0xCB], [0xD5, 0xE4, 0xD3]];
    const CLOTHES: [Ink; 3] = [[0x3E, 0x5B, 0x8C], [0x8C, 0x4A, 0x5E], [0x3F, 0x7A, 0x62]];
    const HAIR: [Ink; 3] = [[0x3A, 0x2A, 0x22], [0x8A, 0x4B, 0x24], [0x20, 0x20, 0x28]];
    const SKIN: [Ink; 3] = [[0xE9, 0xBE, 0x9C], [0xF2, 0xCB, 0xAD], [0xB9, 0x86, 0x62]];
    let look = look % 3;
    let mut c = Canvas::new(CAMERA, WALLS[look]);
    // A window behind, and a plant.
    c.block(90.0, 70.0, 260.0, 330.0, 10.0, [0xFA, 0xFC, 0xFF]);
    c.block(212.0, 70.0, 12.0, 330.0, 2.0, WALLS[look]);
    for i in 0..5u8 {
        let lean = (f32::from(i) - 2.0) * 34.0;
        c.oval(1130.0 + lean, 380.0 - (68.0 - lean.abs()), 24.0, 92.0, [0x5E, 0x92, 0x66]);
    }
    c.block(1080.0, 430.0, 100.0, 110.0, 14.0, [0xB8, 0x6B, 0x4B]);
    let (x, y) = (640.0 + 14.0 * (time * 0.7).sin(), 330.0 + 7.0 * (time * 1.1).sin());
    c.oval(640.0, 830.0, 330.0, 300.0, CLOTHES[look]);
    c.block(x - 48.0, y + 110.0, 96.0, 140.0, 30.0, SKIN[look]);
    c.oval(x, y - 24.0, 150.0, 176.0, HAIR[look]);
    c.oval(x, y + 12.0, 124.0, 152.0, SKIN[look]);
    c.oval(x, y - 112.0, 126.0, 58.0, HAIR[look]);
    // They blink.
    let open = if time % 3.7 < 0.14 { 2.0 } else { 12.0 };
    for side in [-46.0, 46.0] {
        c.oval(x + side, y, 11.0, open, [0x2A, 0x24, 0x24]);
        c.block(x + side - 22.0, y - 36.0, 44.0, 8.0, 4.0, HAIR[look]);
    }
    let smile = 10.0 + 6.0 * (time * 5.0).sin().abs();
    c.oval(x, y + 78.0, 38.0, smile, [0x9C, 0x3F, 0x45]);
    c.image()
}
