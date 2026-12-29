//! What only tests need: pictures that come when they are asked for, real codecs without those of
//! the system, and a look at what a decoder can still reach.

use crate::{Error, Result, Source, SourceId, numbered, record::slot, watch};
use moq_video::{Color, I420, Size};
use parking_lot::Mutex;
use std::{path::Path, sync::Arc, time::Instant};

pub use crate::numbered::read as number;

/// Given instead of a picture, ends the process that decodes, as a codec that crashes.
pub const DIE: &[u8] = b"die";
/// The same, for one that never answers.
pub const HANG: &[u8] = b"hang";

/// Draws what the captures of [`Painter::source`] see, in a [`crate::System`] that has it.
#[derive(Clone)]
pub struct Painter {
    /// Whether each one is a camera.
    captures: Arc<Mutex<Vec<(bool, slot::Writer)>>>,
    start: Instant,
}

impl Default for Painter {
    fn default() -> Self {
        Self { captures: Arc::default(), start: Instant::now() }
    }
}

impl Painter {
    const NAME: &str = "painter";

    /// `camera`, or a screen.
    pub fn source(camera: bool) -> Source {
        let id = SourceId(Self::NAME.into());
        if camera { Source::Camera(Some(id)) } else { Source::Screen(id) }
    }

    pub(crate) fn start(&self, source: &Source) -> Option<slot::Reader> {
        let (Source::Camera(Some(SourceId(id))) | Source::Screen(SourceId(id))) = source else { return None };
        (id == Self::NAME).then(|| {
            let (writer, reader) = slot::slot(());
            self.captures.lock().push((source.is_camera(), writer));
            reader
        })
    }

    /// Every capture sees this picture, read again with [`number`]. Returns how many there are: a
    /// capture only starts a moment after it is asked for.
    pub fn paint(&self, number: u32, size: (u32, u32)) -> usize {
        self.show(&numbered::draw(number, size, 0), |_| true)
    }

    /// Only the cameras, or only the screens, see that picture. Of an even size.
    pub fn paint_image(&self, camera: bool, image: &crate::Image) -> usize {
        self.show(image, |of| of == camera)
    }

    /// Nothing that a codec could make smaller.
    pub fn paint_noise(&self, seed: u32, size: (u32, u32)) -> usize {
        let mut dice = seed | 1;
        let mut roll = || {
            dice ^= dice << 13;
            dice ^= dice >> 17;
            dice ^= dice << 5;
            dice
        };
        let pixels = (0..size.0 * size.1).flat_map(|_| roll().to_le_bytes()).collect();
        self.show(&crate::Image { width: size.0, height: size.1, timestamp: 0, pixels }, |_| true)
    }

    fn show(&self, image: &crate::Image, wanted: impl Fn(bool) -> bool) -> usize {
        let size = Size::new(image.width, image.height);
        let captures = &mut *self.captures.lock();
        captures.retain(|(_, writer)| writer.is_read());
        let seeing = captures.iter().filter(|(camera, _)| wanted(*camera)).map(|(_, writer)| writer);
        for writer in seeing.clone() {
            let planar =
                I420::from_bgra(&image.pixels, size.width * 4, size, Color::infer(size)).expect("an even size");
            let micros = self.start.elapsed().as_micros() as u64;
            writer.put(crate::picture::frame(planar, micros).expect("a time"));
        }
        seeing.count()
    }

    /// Their source goes away.
    pub fn end(&self, error: Error) {
        self.captures.lock().drain(..).for_each(|(_, writer)| writer.end(error.clone()));
    }
}

/// What a process that decodes can still do, once it is ready to read: 1 to read a file, 2 to write
/// one, 4 to reach the network, 8 to start a program. With the name of the way it gave up its rights.
pub fn reach(program: &Path) -> Result<(&'static str, u32)> {
    watch::reach(program)
}

/// The same for the codec of the system: `None` when there is none that works without its rights.
pub fn system_decoder(program: &Path) -> Option<String> {
    watch::Decoders::new(program.into(), crate::OpenH264::new("/nonexistent")).system().map(Into::into)
}
