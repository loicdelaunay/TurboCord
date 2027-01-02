//! Captures a screen, a window or a camera, and encodes it. One thread for each capture, which
//! sleeps until something changes.

mod backdrop;
pub mod encoder;
mod native;
mod pace;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(any(target_os = "linux", feature = "testing"))]
pub mod slot;
#[cfg(target_os = "linux")]
mod x11;

pub mod offers;

use crate::{
    CLOCK, Controls, Encoded, Error, Event, Host, MAX_ENCODED, MAX_LAYERS, Recording, Result, Settings, Source, picture,
};
use backdrop::Backdrop;
use encoder::{Encoder, Encoders, Shape};
use moq_video::Frame;
use pace::Plan;
use parking_lot::Mutex;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::Notify;

/// A screen where nothing moves is sent again this often for a while, which sharpens what was sent
/// in a hurry, then more rarely: whoever lost the last packet learns it from the next one.
const SHARPEN: (Duration, Duration) = (Duration::from_millis(250), Duration::from_millis(1500));
const STILL: Duration = Duration::from_secs(1);
/// Of what we show to ourselves: it only tells what is being shared.
const PREVIEW: Duration = Duration::from_millis(66);
/// To be over with the first picture, except where the user is still choosing.
const FIRST: Duration = Duration::from_secs(15);

/// What a capture is asked, kept until its thread looks.
struct Wishes {
    controls: Controls,
    keyframe: [bool; MAX_LAYERS],
    closed: bool,
}

struct Desk {
    wishes: Mutex<Wishes>,
    changed: Notify,
    need: Arc<Need>,
}

/// Whether anybody looks: a source that has to fetch its pictures does nothing otherwise.
struct Need {
    needed: AtomicBool,
    changed: Mutex<Option<Box<dyn Fn() + Send>>>,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code, reason = "the system brings the pictures"))]
impl Need {
    fn get(&self) -> bool {
        self.needed.load(Ordering::Acquire)
    }

    fn set(&self, needed: bool) {
        if self.needed.swap(needed, Ordering::AcqRel) != needed
            && let Some(changed) = &*self.changed.lock()
        {
            changed();
        }
    }

    fn on_change(&self, tell: impl Fn() + Send + 'static) {
        *self.changed.lock() = Some(Box::new(tell));
    }
}

struct Capture(Arc<Desk>);

impl Recording for Capture {
    fn control(&self, controls: Controls) {
        self.0.wishes.lock().controls = controls;
        self.0.need.set(needed(&controls));
        self.0.changed.notify_one();
    }

    fn ask_keyframe(&self, layer: u8) {
        if let Some(keyframe) = self.0.wishes.lock().keyframe.get_mut(usize::from(layer)) {
            *keyframe = true;
        }
        self.0.changed.notify_one();
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.0.wishes.lock().closed = true;
        self.0.changed.notify_one();
    }
}

fn needed(controls: &Controls) -> bool {
    controls.wanted.contains(&true) || controls.preview.is_some()
}

pub fn start(
    encoders: Arc<Encoders>,
    source: Source,
    settings: Settings,
    controls: Controls,
    host: Box<dyn Host>,
) -> Result<Box<dyn Recording>> {
    let desk = Arc::new(Desk {
        wishes: Mutex::new(Wishes { controls, keyframe: [false; MAX_LAYERS], closed: false }),
        changed: Notify::new(),
        need: Arc::new(Need { needed: AtomicBool::new(needed(&controls)), changed: Mutex::new(None) }),
    });
    let theirs = desk.clone();
    // Made there: what the system attaches to a thread stays on it.
    let backdrop = match settings.blur && source.is_camera() {
        // Rather no picture than one that shows what was to be hidden.
        true => Some(Backdrop::new().map_err(Error::Other)?),
        false => None,
    };
    let run = move || {
        let recorder = Recorder {
            backdrop,
            encoders,
            settings,
            host,
            desk: theirs,
            plan: Plan::default(),
            start: Instant::now(),
            size: (0, 0),
            failures: 0,
            layers: Default::default(),
            last: None,
            previewed: None,
        };
        // Time alone: nothing here uses the network.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build();
        match runtime {
            Ok(runtime) => runtime.block_on(recorder.run(&source)),
            Err(e) => tracing::warn!("no capture: {e}"),
        }
    };
    thread::Builder::new().name("capture".into()).spawn(run).map_err(|e| Error::Other(e.to_string()))?;
    Ok(Box::new(Capture(desk)))
}

/// Where pictures come from.
enum Feed {
    /// Windows, macOS, and the cameras of Linux.
    Native(Box<native::Native>),
    #[cfg(any(target_os = "linux", feature = "testing"))]
    Slot(slot::Reader),
}

impl Feed {
    async fn open(source: &Source, settings: &Settings, need: &Arc<Need>) -> Result<Self> {
        #[cfg(target_os = "linux")]
        match source {
            Source::Screen(_) | Source::Window(_) => {
                return x11::start(source, settings.cursor, settings.framerate, need.clone()).map(Self::Slot);
            }
            Source::Chooser => return portal::start(settings).await.map(Self::Slot),
            Source::Camera(_) => {}
        }
        #[cfg(not(target_os = "linux"))]
        let _ = need;
        native::Native::open(source, settings).await.map(|native| Self::Native(Box::new(native)))
    }

    /// The last picture, once there is a new one. May be dropped before it is done.
    async fn next(&mut self) -> Result<Frame> {
        match self {
            Self::Native(native) => native.next().await,
            #[cfg(any(target_os = "linux", feature = "testing"))]
            Self::Slot(slot) => slot.next().await,
        }
    }
}

struct Recorder {
    /// Hides what is behind the person.
    backdrop: Option<Backdrop>,
    encoders: Arc<Encoders>,
    settings: Settings,
    host: Box<dyn Host>,
    desk: Arc<Desk>,
    plan: Plan,
    start: Instant,
    /// Of the best layer.
    size: (u32, u32),
    /// Of encoders, one after the other.
    failures: u32,
    layers: [Layer; MAX_LAYERS],
    last: Option<Last>,
    previewed: Option<Instant>,
}

#[derive(Default)]
struct Layer {
    encoder: Option<(Shape, Encoder)>,
    /// The next one is a whole one.
    whole: bool,
}

/// The last picture of the source.
struct Last {
    frame: Frame,
    /// It is as the camera sees it, and may not be shown so.
    bare: bool,
    /// When it came.
    at: Instant,
    /// When it was last encoded, `None` when it is still to be.
    sent: Option<Instant>,
    /// The size at which it was last shown to ourselves.
    previewed: Option<(u32, u32)>,
}

impl Recorder {
    async fn run(mut self, source: &Source) {
        let error = self.record(source).await;
        if !self.desk.wishes.lock().closed
            && let Err(error) = error
        {
            self.host.event(Event::Stopped(error));
        }
    }

    async fn record(&mut self, source: &Source) -> Result<()> {
        let desk = self.desk.clone();
        let opening = async {
            #[cfg(feature = "testing")]
            if let Some(slot) = self.encoders.painter.as_ref().and_then(|painter| painter.start(source)) {
                return Ok(Feed::Slot(slot));
            }
            Feed::open(source, &self.settings, &desk.need).await
        };
        let closed = async {
            while !desk.wishes.lock().closed {
                desk.changed.notified().await;
            }
        };
        let mut feed = tokio::select! {
            feed = opening => feed?,
            () = closed => return Ok(()),
        };
        let mut due = Some(Instant::now() + FIRST);
        // No picture is encoded before: they are as far apart as their number a second says.
        let mut slot = Instant::now();
        loop {
            let sleep = async {
                match due {
                    Some(due) => tokio::time::sleep_until(due.into()).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                () = desk.changed.notified() => {}
                frame = feed.next() => {
                    self.last = Some(Last { frame: frame?, bare: self.backdrop.is_some(), at: Instant::now(), sent: None, previewed: None });
                }
                () = sleep => {}
            }
            let (controls, keyframe) = {
                let wishes = &mut *desk.wishes.lock();
                if wishes.closed {
                    return Ok(());
                }
                (wishes.controls, std::mem::take(&mut wishes.keyframe))
            };
            self.layers.iter_mut().zip(keyframe).for_each(|(layer, whole)| layer.whole |= whole);
            let now = Instant::now();
            if self.last.is_none() {
                if due.is_some_and(|due| due <= now) {
                    return Err(Error::NoAnswer);
                }
                continue;
            }
            if needed(&controls) {
                self.hide()?;
            }
            let framerate = self.arrange(&controls, now);
            if self.next(&controls, now).is_some_and(|due| due <= now && slot <= now) {
                self.encode(&controls, framerate, now)?;
                let step = Duration::from_secs(1) / framerate;
                // From when it was due rather than from now, for the delays not to add up.
                slot = if now.duration_since(slot) < step { slot + step } else { now + step };
            }
            let encode = self.next(&controls, now).map(|at| at.max(slot));
            due = [encode, self.preview(&controls, now)].into_iter().flatten().min();
        }
    }

    /// Before anybody sees the last picture, ourselves included.
    fn hide(&mut self) -> Result<()> {
        if let Some((backdrop, last)) = self.backdrop.as_mut().zip(self.last.as_mut()).filter(|(_, last)| last.bare) {
            let most = (self.settings.width, self.settings.height);
            last.frame = backdrop.hide(&last.frame, most).map_err(Error::Other)?;
            last.bare = false;
        }
        Ok(())
    }

    /// Follows the size of the source and the rate. Returns the pictures a second.
    fn arrange(&mut self, controls: &Controls, now: Instant) -> u32 {
        let Some(last) = &self.last else { return 1 };
        let source = size(&last.frame);
        let [best, _] = pace::share(controls.bitrate, self.count());
        let size = self.plan.size(source, &self.settings, best, now);
        if self.size != size {
            self.size = size;
            self.layers = Default::default();
            self.host.event(Event::Formats(Plan::formats(size, &self.settings, controls.bitrate)));
        }
        Plan::framerate(size, &self.settings, best)
    }

    /// Of layers.
    fn count(&self) -> usize {
        usize::from(self.settings.layers).clamp(1, MAX_LAYERS)
    }

    /// When the last picture is to be encoded, for the first time or again. `None` when nobody
    /// watches.
    fn next(&self, controls: &Controls, now: Instant) -> Option<Instant> {
        let last = self.last.as_ref()?;
        let watched = || self.layers.iter().zip(controls.wanted).take(self.count()).filter(|(_, wanted)| *wanted);
        watched().next()?;
        let begins = watched().any(|(layer, _)| layer.whole || layer.encoder.is_none());
        let Some(sent) = last.sent.filter(|_| !begins) else { return Some(now) };
        Some(sent + if sent.duration_since(last.at) < SHARPEN.1 { SHARPEN.0 } else { STILL })
    }

    /// Shows ourselves what we send. Returns when it will be time again.
    fn preview(&mut self, controls: &Controls, now: Instant) -> Option<Instant> {
        let most = controls.preview?;
        let last = self.last.as_mut().filter(|last| last.previewed != Some(most))?;
        if let Some(due) = self.previewed.map(|before| before + PREVIEW).filter(|due| *due > now) {
            return Some(due);
        }
        self.previewed = Some(now);
        last.previewed = Some(most);
        let time = clock(now.duration_since(self.start).as_micros() as u64);
        if let Some(image) = picture::shown(&last.frame, most, time) {
            self.host.preview(image);
        }
        None
    }

    fn encode(&mut self, controls: &Controls, framerate: u32, now: Instant) -> Result<()> {
        let count = self.count();
        let Some(last) = &mut self.last else { return Ok(()) };
        last.sent = Some(now);
        let micros = now.duration_since(self.start).as_micros() as u64;
        let shares = pace::share(controls.bitrate, count);
        // The small layer is made of the best one when that is there: less to read.
        let mut best: Option<Frame> = None;
        for (index, layer) in self.layers.iter_mut().enumerate().take(count) {
            if !controls.wanted[index] {
                layer.encoder = None;
                continue;
            }
            let wanted = if index == 0 { self.size } else { pace::half(self.size) };
            let from = best.as_ref().unwrap_or(&last.frame);
            let mut resized = match size(from) == wanted {
                true => None,
                false => Some(picture::resized(from, wanted).map_err(|e| Error::Other(e.to_string()))?),
            };
            let frame = resized.as_mut().unwrap_or(&mut last.frame);
            frame.timestamp = moq_net::Timestamp::from_micros(micros).unwrap_or(frame.timestamp);
            let done =
                layer.encode(index, frame, &self.settings, shares[index], framerate, &self.encoders, &mut *self.host);
            match done {
                Ok(()) => self.failures = 0,
                Err(error @ Error::NoCodec(_)) => return Err(error),
                Err(error) => {
                    // A graphics card that was reset, a driver that was replaced: another encoder.
                    tracing::warn!("the encoder failed: {error}");
                    layer.encoder = None;
                    last.sent = None;
                    self.failures += 1;
                    if self.failures > 3 {
                        return Err(error);
                    }
                }
            }
            best = resized.or(best);
        }
        Ok(())
    }
}

impl Layer {
    #[expect(clippy::too_many_arguments, reason = "everything that one picture depends on")]
    fn encode(
        &mut self,
        index: usize,
        frame: &Frame,
        settings: &Settings,
        bitrate: u32,
        framerate: u32,
        encoders: &Encoders,
        host: &mut dyn Host,
    ) -> Result<()> {
        let shape = Shape {
            size: size(frame),
            framerate: settings.framerate.max(1),
            content: settings.content,
            color: frame.surface.color(),
        };
        if self.encoder.as_ref().is_none_or(|(of, _)| *of != shape) {
            // The former one first: some graphics cards only have a few.
            self.encoder = None;
            let encoder = encoders.open(shape, bitrate).ok_or(Error::NoCodec(crate::watch::missing()))?;
            self.encoder = Some((shape, encoder));
            self.whole = true;
        }
        let Some((_, encoder)) = &mut self.encoder else { return Ok(()) };
        let mut out = |micros: u64, keyframe: bool, data: &[u8]| {
            if data.len() <= MAX_ENCODED {
                host.encoded(Encoded { layer: index as u8, timestamp: clock(micros), keyframe, data });
            } else {
                tracing::warn!("a picture of {} bytes was not sent", data.len());
            }
        };
        encoder.pace(bitrate, framerate).map_err(Error::Other)?;
        encoder.encode(frame, self.whole, &mut out).map_err(Error::Other)?;
        self.whole = false;
        Ok(())
    }
}

fn size(frame: &Frame) -> (u32, u32) {
    (frame.size().width, frame.size().height)
}

/// Microseconds, in the clock of the pictures. It wraps.
fn clock(micros: u64) -> u32 {
    (micros.wrapping_mul(u64::from(CLOCK)) / 1_000_000) as u32
}

/// What `moq-video` says of a source, in our words. `started` once it gave a picture.
fn error(error: moq_video::Error, started: bool) -> Error {
    use moq_video::Error as E;
    match error {
        E::PermissionDenied(_) => Error::Refused,
        E::SourceUnavailable(_) if started => Error::Lost,
        E::SourceUnavailable(_) => Error::NoSource,
        E::Unsupported(_) => Error::Unsupported,
        other => {
            let text = other.to_string();
            // Of V4L2, then of Media Foundation, whose texts follow the language of the system.
            let busy = ["os error 16", "0xC00D3704", "0xC00D3EA3", "0x80070020"];
            if busy.iter().any(|busy| text.contains(busy)) { Error::Busy } else { Error::Other(text) }
        }
    }
}
