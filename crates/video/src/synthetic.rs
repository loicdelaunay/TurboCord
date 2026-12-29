//! Screens, cameras and a codec that only exist in memory, for tests of whole calls.
//!
//! There is no clock: a picture is drawn when the test asks for one ([`Hand::draw`]), and has gone
//! through everything here when that returns. Each picture is a plain colour that tells its number.
//!
//! What is "encoded" looks like H.264 to whoever carries it: start codes, parameter sets, types of
//! units, whole pictures and others that need the one before. A real decoder can do nothing with it.

use crate::{
    Backend, CLOCK, Codec, Codecs, Content, Controls, Encoded, Error, Event, Format, Host, Image, MAX_ENCODED,
    MAX_LAYERS, MAX_PIXELS, Offer, Offers, Received, Recording, Result, Settings, Source, SourceId, Viewer,
    ViewerEvent, Watching,
};
use parking_lot::Mutex;
use std::sync::{Arc, Weak};

/// The size of the screen. The window and the camera are half as large.
pub const SCREEN: (u32, u32) = (1920, 1080);

const START: [u8; 4] = [0, 0, 0, 1];
/// First bytes of the units: parameter sets, a whole picture, and one that needs the one before.
const SETS: [u8; 2] = [0x67, 0x68];
const WHOLE: u8 = 0x65;
const NEXT: u8 = 0x61;

/// One screen, one window, one camera, and a codec.
#[derive(Default)]
pub struct Synthetic {
    hand: Hand,
}

/// Draws what the captures of a [`Synthetic`] see, and disturbs them.
#[derive(Clone, Default)]
pub struct Hand {
    captures: Arc<Mutex<Vec<Weak<Capture>>>>,
}

impl Synthetic {
    pub fn new() -> (Self, Hand) {
        let hand = Hand::default();
        (Self { hand: hand.clone() }, hand)
    }

    fn size(source: &Source) -> (u32, u32) {
        match source {
            Source::Screen(_) | Source::Chooser => SCREEN,
            Source::Window(_) | Source::Camera(_) => (SCREEN.0 / 2, SCREEN.1 / 2),
        }
    }
}

impl Hand {
    /// Every capture going on gives its next picture. Returns how many there are.
    pub fn draw(&self) -> usize {
        self.each(|capture| capture.state.lock().draw())
    }

    /// Their source goes away, or fails in another way.
    pub fn stop(&self, error: Error) -> usize {
        self.each(|capture| capture.state.lock().stop(error.clone()))
    }

    /// The window changes size.
    pub fn resize(&self, size: (u32, u32)) -> usize {
        self.each(|capture| {
            let state = &mut *capture.state.lock();
            state.size = size;
            state.announced = false;
        })
    }

    fn each(&self, mut f: impl FnMut(&Capture)) -> usize {
        // Kept apart, for a host to be able to start or stop a capture.
        let captures: Vec<_> = {
            let known = &mut *self.captures.lock();
            known.retain(|capture| capture.strong_count() > 0);
            known.iter().filter_map(Weak::upgrade).collect()
        };
        captures.iter().for_each(|capture| f(capture));
        captures.len()
    }
}

/// The number of a picture drawn here, whatever its size.
pub fn number(image: &Image) -> Option<u32> {
    let [blue, green, red, 255] = *image.pixels.first_chunk()? else { return None };
    Some(u32::from_le_bytes([blue, green, red, 0]))
}

fn image(number: u32, timestamp: u32, (width, height): (u32, u32)) -> Image {
    let [blue, green, red, _] = number.to_le_bytes();
    let pixels = [blue, green, red, 255].repeat(width as usize * height as usize);
    Image { width, height, timestamp, pixels }
}

/// The largest size of the same shape that is in neither way beyond `most`.
fn fit((width, height): (u32, u32), most: (u32, u32)) -> (u32, u32) {
    let ratio = (f64::from(most.0) / f64::from(width)).min(f64::from(most.1) / f64::from(height)).min(1.0);
    // H.264 wants even sides.
    let side = |length: u32| ((f64::from(length) * ratio / 2.0).round() as u32 * 2).max(2);
    (side(width), side(height))
}

impl Backend for Synthetic {
    fn offers(&self) -> Result<Offers> {
        let offer = |source: Source, name: &str| {
            let size = Some(Self::size(&source));
            vec![Offer { source, name: name.into(), application: None, size, is_default: true }]
        };
        let id = |name: &str| SourceId(name.into());
        Ok(Offers {
            screens: offer(Source::Screen(id("screen")), "Synthetic screen"),
            windows: offer(Source::Window(id("window")), "Synthetic window"),
            cameras: offer(Source::Camera(Some(id("camera"))), "Synthetic camera"),
            chooser: false,
        })
    }

    fn preview(&self, source: &Source, size: (u32, u32)) -> Result<Image> {
        Ok(image(0, 0, fit(Self::size(source), size)))
    }

    fn codecs(&self) -> Codecs {
        let codec = || Codec::System("synthetic".into());
        Codecs { encode: codec(), decode: codec() }
    }

    fn record(
        &self,
        source: Source,
        settings: Settings,
        controls: Controls,
        host: Box<dyn Host>,
    ) -> Result<Box<dyn Recording>> {
        let state = Drawing {
            host: Some(host),
            settings,
            controls,
            size: Self::size(&source),
            announced: false,
            count: 0,
            before: [None; MAX_LAYERS],
        };
        let capture = Arc::new(Capture { state: Mutex::new(state) });
        self.hand.captures.lock().push(Arc::downgrade(&capture));
        Ok(Box::new(Hold(capture)))
    }

    fn watch(&self, viewer: Box<dyn Viewer>) -> Result<Box<dyn Watching>> {
        Ok(Box::new(Watched(Mutex::new(Decoding { viewer, last: None, size: None, asked: false }))))
    }
}

/// What the test keeps a weak hold of, for a capture to end with its [`Recording`].
struct Capture {
    state: Mutex<Drawing>,
}

struct Hold(Arc<Capture>);

struct Drawing {
    /// `None` once stopped.
    host: Option<Box<dyn Host>>,
    settings: Settings,
    controls: Controls,
    size: (u32, u32),
    /// Whether the host knows the size.
    announced: bool,
    count: u32,
    /// The last picture encoded in each layer. `None`: the next one is a whole one.
    before: [Option<u32>; MAX_LAYERS],
}

impl Recording for Hold {
    fn control(&self, controls: Controls) {
        let state = &mut *self.0.state.lock();
        for (before, wanted) in state.before.iter_mut().zip(controls.wanted) {
            *before = before.filter(|_| wanted);
        }
        state.controls = controls;
    }

    fn ask_keyframe(&self, layer: u8) {
        if let Some(before) = self.0.state.lock().before.get_mut(usize::from(layer)) {
            *before = None;
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.state.lock().host = None;
    }
}

impl Drawing {
    fn formats(&self) -> Vec<Format> {
        let Settings { width, height, framerate, content, layers, .. } = self.settings;
        let best = fit(self.size, (width, height));
        let layers = usize::from(layers).clamp(1, MAX_LAYERS);
        // A quarter of the surface, for a fifth of the rate.
        let small = if layers > 1 { self.controls.bitrate / 5 } else { 0 };
        let few = if content == Content::Detail { framerate.min(15) } else { framerate };
        let sides = [(best, framerate, self.controls.bitrate - small), ((best.0 / 2, best.1 / 2), few, small)];
        let format = |((width, height), framerate, bitrate)| Format { width, height, framerate, bitrate };
        sides.into_iter().take(layers).map(format).collect()
    }

    fn draw(&mut self) {
        let formats = self.formats();
        let Some(host) = &mut self.host else { return };
        if !self.announced {
            self.announced = true;
            self.before = [None; MAX_LAYERS];
            host.event(Event::Formats(formats.clone()));
        }
        self.count += 1;
        let (number, rate) = (self.count, self.settings.framerate.max(1));
        let timestamp = number.wrapping_mul(CLOCK / rate);
        if let Some(size) = self.controls.preview {
            host.preview(image(number, timestamp, fit(self.size, size)));
        }
        for (layer, format) in formats.iter().enumerate().filter(|(layer, _)| self.controls.wanted[*layer]) {
            let before = self.before[layer].replace(number);
            let data = encode(number, before, format);
            host.encoded(Encoded { layer: layer as u8, timestamp, keyframe: before.is_none(), data: &data });
        }
    }

    fn stop(&mut self, error: Error) {
        if let Some(mut host) = self.host.take() {
            host.event(Event::Stopped(error));
        }
    }
}

/// Five bytes with the highest bit set, so that nothing looks like a start code.
fn write(out: &mut Vec<u8>, number: u32) {
    out.extend((0..5).map(|group| (number >> (7 * group)) as u8 | 0x80));
}

fn read(bytes: &mut &[u8]) -> Option<u32> {
    let (number, rest) = bytes.split_first_chunk::<5>()?;
    *bytes = rest;
    Some(number.iter().rev().fold(0, |sum, byte| sum << 7 | u32::from(byte & 0x7f)))
}

fn sum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(17, |sum, byte| sum.wrapping_mul(31).wrapping_add(u32::from(*byte)))
}

/// As large as a real picture would be at that rate, whole ones four times more.
fn encode(number: u32, before: Option<u32>, format: &Format) -> Vec<u8> {
    let whole = before.is_none();
    let mut out = Vec::new();
    if whole {
        SETS.iter().for_each(|set| out.extend(START.iter().chain(&[*set, 0x42, 0xc0, 0x1f])));
    }
    out.extend(START);
    let from = out.len();
    out.push(if whole { WHOLE } else { NEXT });
    [number, before.unwrap_or(0), format.width, format.height].iter().for_each(|n| write(&mut out, *n));
    let size = (format.bitrate / format.framerate.max(1) / 8) as usize * if whole { 4 } else { 1 };
    out.resize(size.min(MAX_ENCODED - 5).max(out.len()), 0xff);
    let sum = sum(&out[from..]);
    write(&mut out, sum);
    out
}

struct Unit {
    number: u32,
    before: Option<u32>,
    size: (u32, u32),
}

/// `None` for anything damaged.
fn decode(data: &[u8]) -> Option<Unit> {
    let from = data.windows(START.len() + 1).position(|w| w[..4] == START && matches!(w[4], WHOLE | NEXT))?;
    let unit = &data[from + START.len()..];
    let (content, mut end) = unit.split_at_checked(unit.len().checked_sub(5)?)?;
    if read(&mut end)? != sum(content) {
        return None;
    }
    let (kind, mut fields) = content.split_first()?;
    let mut next = || read(&mut fields);
    let (number, before, size) = (next()?, next()?, (next()?, next()?));
    let fits = size.0 > 0 && size.1 > 0 && size.0.checked_mul(size.1).is_some_and(|pixels| pixels <= MAX_PIXELS);
    fits.then_some(Unit { number, before: (*kind == NEXT).then_some(before), size })
}

struct Watched(Mutex<Decoding>);

struct Decoding {
    viewer: Box<dyn Viewer>,
    /// The last picture shown. `None`: only a whole one will do.
    last: Option<u32>,
    size: Option<(u32, u32)>,
    /// A whole picture was asked for since the last one.
    asked: bool,
}

impl Watching for Watched {
    fn push(&self, picture: Received<'_>) {
        let state = &mut *self.0.lock();
        let Some(size) = state.size else { return };
        let unit = Some(picture.data).filter(|data| data.len() <= MAX_ENCODED).and_then(decode);
        match unit.filter(|unit| unit.before.is_none() || unit.before == state.last) {
            Some(unit) => {
                state.last = Some(unit.number);
                state.asked = false;
                state.viewer.image(image(unit.number, picture.timestamp, fit(unit.size, size)));
            }
            None => state.lost(),
        }
    }

    fn show(&self, size: Option<(u32, u32)>) {
        let state = &mut *self.0.lock();
        if state.size.is_none() && size.is_some() {
            state.lost();
        }
        state.size = size;
        if size.is_none() {
            (state.last, state.asked) = (None, false);
        }
    }
}

impl Decoding {
    fn lost(&mut self) {
        self.last = None;
        if !std::mem::replace(&mut self.asked, true) {
            self.viewer.event(ViewerEvent::KeyframeWanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Seen>>);

    #[derive(Default)]
    struct Seen {
        sent: Vec<(u8, bool, u32, Vec<u8>)>,
        events: Vec<Event>,
        images: Vec<(u32, (u32, u32))>,
        wanted: usize,
    }

    impl Host for Log {
        fn encoded(&mut self, p: Encoded<'_>) {
            self.0.lock().sent.push((p.layer, p.keyframe, p.timestamp, p.data.to_vec()));
        }
        fn event(&mut self, event: Event) {
            self.0.lock().events.push(event);
        }
    }

    impl Viewer for Log {
        fn image(&mut self, image: Image) {
            assert_eq!(image.pixels.len(), (image.width * image.height * 4) as usize);
            self.0.lock().images.push((number(&image).unwrap(), (image.width, image.height)));
        }
        fn event(&mut self, event: ViewerEvent) {
            assert_eq!(event, ViewerEvent::KeyframeWanted);
            self.0.lock().wanted += 1;
        }
    }

    #[test]
    fn a_lost_picture_stops_the_video_until_a_whole_one() {
        let (backend, hand) = Synthetic::new();
        let log = Log::default();
        let source = backend.offers().unwrap().screens[0].source.clone();
        let sharing = backend.record(source, Settings::default(), Controls::default(), Box::new(log.clone())).unwrap();
        let watching = backend.watch(Box::new(log.clone())).unwrap();
        watching.show(Some((640, 640)));
        let pass = |damage: bool| {
            hand.draw();
            let (_, keyframe, timestamp, mut data) = log.0.lock().sent.pop().unwrap();
            if damage {
                data[20] ^= 1;
            }
            watching.push(Received { timestamp, keyframe, data: &data });
        };
        [false, false, true, false].into_iter().for_each(pass);
        assert_eq!(log.0.lock().images, [(1, (640, 360)), (2, (640, 360))]);
        assert_eq!(log.0.lock().wanted, 2, "once to begin, once for the loss");
        sharing.ask_keyframe(0);
        [false, false].into_iter().for_each(pass);
        assert_eq!(log.0.lock().images.iter().map(|i| i.0).collect::<Vec<_>>(), [1, 2, 5, 6]);

        // Hidden, nothing is decoded.
        watching.show(None);
        pass(false);
        assert_eq!(log.0.lock().images.len(), 4);
        assert_eq!(log.0.lock().wanted, 2);

        hand.stop(Error::Lost);
        hand.draw();
        assert_eq!(log.0.lock().events.last(), Some(&Event::Stopped(Error::Lost)));
        assert!(log.0.lock().sent.is_empty());
        drop(sharing);
        assert_eq!(hand.draw(), 0);
    }

    #[test]
    fn each_layer_has_its_size_its_rate_and_its_viewers() {
        let (backend, hand) = Synthetic::new();
        let log = Log::default();
        let settings = Settings { layers: 2, content: Content::Motion, ..Settings::default() };
        let camera =
            backend.record(Source::Camera(None), settings, Controls::default(), Box::new(log.clone())).unwrap();
        let take = || {
            hand.draw();
            std::mem::take(&mut log.0.lock().sent).into_iter().map(|p| (p.0, p.1, p.3.len())).collect::<Vec<_>>()
        };
        let both = take();
        assert_eq!(both.iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(), [(0, true), (1, true)]);
        let Some(Event::Formats(formats)) = log.0.lock().events.pop() else { panic!() };
        assert_eq!(formats.iter().map(|f| (f.width, f.height)).collect::<Vec<_>>(), [(960, 540), (480, 270)]);

        let only_small = Controls { wanted: [false, true], bitrate: 1_000_000, ..Controls::default() };
        camera.control(only_small);
        let small = take();
        assert_eq!((small[0].0, small[0].1, small.len()), (1, false, 1), "goes on without a whole picture");
        assert!(small[0].2 < both[1].2);
        camera.control(Controls { wanted: [true, true], ..only_small });
        assert_eq!(take().iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(), [(0, true), (1, false)]);
    }

    #[test]
    fn nothing_looks_like_a_start_code_inside() {
        let format = Format { width: 256, height: 128, framerate: 30, bitrate: 300_000 };
        for (number, before) in [(0, None), (256, Some(255)), (u32::MAX, Some(1 << 21))] {
            let data = encode(number, before, &format);
            let starts = data.windows(3).filter(|w| *w == [0, 0, 1]).count();
            assert_eq!(starts, if before.is_none() { 3 } else { 1 });
            let unit = decode(&data).unwrap();
            assert_eq!((unit.number, unit.before, unit.size), (number, before, (256, 128)));
            for cut in 0..60 {
                assert!(decode(&data[..cut]).is_none());
            }
        }
    }

    #[test]
    fn pictures_are_never_printed() {
        let image = image(7, 1, (2, 2));
        assert_eq!(format!("{image:?}"), "Image { width: 2, height: 2, timestamp: 1, pixels: [16 bytes] }");
        let sent = Encoded { layer: 0, timestamp: 1, keyframe: true, data: &[1, 2, 3] };
        assert!(format!("{sent:?}").ends_with("data: [3 bytes] }"));
    }
}
