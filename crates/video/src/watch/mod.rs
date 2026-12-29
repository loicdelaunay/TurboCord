//! Videos of the others: each is decoded by a process of its own, see [`child`]. Here is what the
//! application keeps of it: a thread per video, which asks and waits for the answers.

mod child;
mod codec;
mod guard;
#[cfg(windows)]
mod media_foundation;
mod process;
mod rights;
mod wire;

use crate::{
    Error, Image, MAX_ENCODED, Missing, Received, Viewer, ViewerEvent, Watching,
    openh264::OpenH264,
    picture::{self, Colours},
};
pub use child::run;
use parking_lot::{Condvar, Mutex};
use process::Process;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, OnceLock},
    thread,
    time::{Duration, Instant},
};
use wire::{Answer, Question};

/// First argument of a process that decodes. The version follows: a program that was replaced on
/// the disk meanwhile must not be spoken to.
pub const FLAG: &str = "--turbocord-decode-video";

/// What waits to be decoded. Beyond, the decoder does not keep up: everything is dropped until a
/// whole picture.
const WAITING: usize = 60;
const WAITING_BYTES: usize = 8 * MAX_ENCODED;
/// When it is late, only the last picture is shown, but one this often at least.
const LATE: Duration = Duration::from_millis(100);
/// Deaths of the decoder, and the time in which so many are too many.
const DEATHS: usize = 3;
const LATELY: Duration = Duration::from_secs(60);

/// Which codec a process is to open.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Which {
    System,
    Cisco(PathBuf),
    /// Made from its source, for tests.
    #[cfg(feature = "testing")]
    Built,
    /// The same, to be asked what it can still reach.
    #[cfg(feature = "testing")]
    Probe,
}

/// Starts processes that decode.
pub struct Decoders {
    program: PathBuf,
    codec: OpenH264,
    /// The name of the codec of the system, `None` when it has none. Asked once.
    system: OnceLock<Option<String>>,
    #[cfg(feature = "testing")]
    built: bool,
}

impl Decoders {
    pub fn new(program: PathBuf, codec: OpenH264) -> Self {
        Self {
            program,
            codec,
            system: OnceLock::new(),
            #[cfg(feature = "testing")]
            built: false,
        }
    }

    #[cfg(feature = "testing")]
    pub fn built(program: PathBuf, codec: OpenH264) -> Self {
        Self { built: true, ..Self::new(program, codec) }
    }

    /// Whether the system decodes, within the rights that a decoder has. Takes a moment the first
    /// time: a process is started to try.
    pub fn system(&self) -> Option<&str> {
        let try_it = || {
            let process = Process::start(&self.program, &Which::System).ok()?;
            Some(codec::name(process.codec).to_owned())
        };
        self.system.get_or_init(try_it).as_deref()
    }

    fn choose(&self) -> Result<Which, Error> {
        #[cfg(feature = "testing")]
        if self.built {
            return Ok(Which::Built);
        }
        if self.system().is_some() {
            return Ok(Which::System);
        }
        self.codec.library().map(Which::Cisco).ok_or(Error::NoCodec(missing()))
    }

    pub fn watch(self: &Arc<Self>, viewer: Box<dyn Viewer>) -> Result<Box<dyn Watching>, Error> {
        let desk = Arc::new(Desk::default());
        let worker = Worker {
            decoders: self.clone(),
            desk: desk.clone(),
            viewer,
            process: None,
            deaths: VecDeque::new(),
            planar: Vec::new(),
            shown: None,
        };
        let spawned = thread::Builder::new().name("video".into()).spawn(move || worker.run());
        spawned.map_err(|e| Error::Other(e.to_string()))?;
        Ok(Box::new(Watched(desk)))
    }
}

#[cfg(feature = "testing")]
pub fn reach(program: &std::path::Path) -> Result<(&'static str, u32), Error> {
    let mut process = Process::start(program, &Which::Probe)?;
    match process.ask(Question::default(), child::REACH, &mut Vec::new()) {
        Ok(Answer::Ready(reach)) => Ok((process.way.name(), reach)),
        other => Err(Error::Other(format!("{other:?}"))),
    }
}

pub fn missing() -> Missing {
    if crate::openh264::BUILD.is_some() { Missing::NotDownloaded } else { Missing::Impossible }
}

/// Between whoever has the pictures and the thread that has them decoded.
#[derive(Default)]
struct Desk {
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    closed: bool,
    size: Option<(u32, u32)>,
    /// The size changed: the last picture is to be shown again.
    resized: bool,
    queue: VecDeque<Packet>,
    bytes: usize,
    /// Only a whole picture will do.
    waiting: bool,
    /// It is still to be asked for.
    ask: bool,
}

impl Default for State {
    fn default() -> Self {
        Self { closed: false, size: None, resized: false, queue: VecDeque::new(), bytes: 0, waiting: true, ask: false }
    }
}

struct Packet {
    timestamp: u32,
    keyframe: bool,
    data: Vec<u8>,
}

enum Job {
    Close,
    Hide,
    Ask,
    /// `last` when nothing is behind it.
    Decode {
        packet: Packet,
        size: (u32, u32),
        last: bool,
    },
    ShowAgain((u32, u32)),
}

impl State {
    fn clear(&mut self) {
        self.queue.clear();
        self.bytes = 0;
    }

    /// Something is missing or damaged: goes on with the next whole picture, which may be there.
    fn lose(&mut self) {
        while let Some(packet) = self.queue.front() {
            if packet.keyframe {
                return;
            }
            self.bytes -= packet.data.len();
            self.queue.pop_front();
        }
        self.ask |= !std::mem::replace(&mut self.waiting, true);
    }

    fn job(&mut self) -> Option<Job> {
        if self.closed {
            return Some(Job::Close);
        }
        let Some(size) = self.size else { return Some(Job::Hide) };
        if std::mem::take(&mut self.ask) {
            return Some(Job::Ask);
        }
        if let Some(packet) = self.queue.pop_front() {
            self.bytes -= packet.data.len();
            self.resized = false;
            return Some(Job::Decode { packet, size, last: self.queue.is_empty() });
        }
        std::mem::take(&mut self.resized).then_some(Job::ShowAgain(size))
    }
}

struct Watched(Arc<Desk>);

impl Watching for Watched {
    fn push(&self, picture: Received<'_>) {
        let state = &mut *self.0.state.lock();
        if state.size.is_none() || state.closed {
            return;
        }
        if picture.data.len() > MAX_ENCODED || picture.data.is_empty() {
            state.lose();
        } else if picture.keyframe || !state.waiting {
            if picture.keyframe {
                // Nothing before it matters any more.
                state.clear();
                state.waiting = false;
                state.ask = false;
            }
            state.bytes += picture.data.len();
            state.queue.push_back(Packet {
                timestamp: picture.timestamp,
                keyframe: picture.keyframe,
                data: picture.data.to_vec(),
            });
            if state.queue.len() > WAITING || state.bytes > WAITING_BYTES {
                state.clear();
                state.lose();
            }
        }
        self.0.changed.notify_one();
    }

    fn show(&self, size: Option<(u32, u32)>) {
        let state = &mut *self.0.state.lock();
        let size = size.map(|(width, height)| (width.max(2), height.max(2)));
        if state.size == size {
            return;
        }
        match (state.size, size) {
            (None, Some(_)) => (state.waiting, state.ask) = (true, true),
            (Some(_), Some(_)) => state.resized = true,
            (_, None) => {
                state.clear();
                (state.waiting, state.ask, state.resized) = (true, false, false);
            }
        }
        state.size = size;
        self.0.changed.notify_one();
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.0.state.lock().closed = true;
        self.0.changed.notify_one();
    }
}

struct Worker {
    decoders: Arc<Decoders>,
    desk: Arc<Desk>,
    viewer: Box<dyn Viewer>,
    process: Option<Process>,
    /// When the decoder died, lately.
    deaths: VecDeque<Instant>,
    planar: Vec<u8>,
    /// When a picture was last asked to be shown, and its timestamp.
    shown: Option<(Instant, u32)>,
}

impl Worker {
    fn run(mut self) {
        loop {
            let hidden = self.process.is_none();
            let job = {
                let mut state = self.desk.state.lock();
                loop {
                    match state.job() {
                        // Nothing left to stop.
                        Some(Job::Hide) if hidden => {}
                        Some(job) => break job,
                        None => {}
                    }
                    self.desk.changed.wait(&mut state);
                }
            };
            let done = match job {
                Job::Close => return,
                Job::Hide => {
                    self.process = None;
                    Ok(())
                }
                Job::Ask => {
                    self.viewer.event(ViewerEvent::KeyframeWanted);
                    // Ready when it comes.
                    self.start()
                }
                Job::Decode { packet, size, last } => {
                    let late = self.shown.is_some_and(|(at, _)| at.elapsed() < LATE);
                    let question = Question { keyframe: packet.keyframe, show: (last || !late).then_some(size) };
                    self.ask(question, &packet.data, packet.timestamp)
                }
                Job::ShowAgain(size) => match self.shown {
                    Some((_, timestamp)) if self.process.is_some() => {
                        self.ask(Question { keyframe: false, show: Some(size) }, &[], timestamp)
                    }
                    _ => Ok(()),
                },
            };
            if let Err(error) = done {
                self.process = None;
                self.desk.state.lock().closed = true;
                return self.viewer.event(ViewerEvent::Failed(error));
            }
        }
    }

    fn start(&mut self) -> Result<(), Error> {
        if self.process.is_none() {
            self.shown = None;
            self.process = Some(Process::start(&self.decoders.program, &self.decoders.choose()?)?);
        }
        Ok(())
    }

    fn ask(&mut self, question: Question, data: &[u8], timestamp: u32) -> Result<(), Error> {
        self.start()?;
        let Some(process) = &mut self.process else { return Ok(()) };
        match process.ask(question, data, &mut self.planar) {
            Ok(Answer::Picture { size, colours }) => {
                if let Some(image) = self.image(size, colours, timestamp) {
                    self.viewer.image(image);
                }
            }
            Ok(Answer::Nothing) => {}
            Ok(Answer::Damaged) => self.desk.state.lock().lose(),
            Ok(Answer::Ready(_) | Answer::Unable) | Err(_) => return self.died(),
        }
        if question.show.is_some() {
            self.shown = Some((Instant::now(), timestamp));
        }
        Ok(())
    }

    fn image(&self, size: (u32, u32), colours: u8, timestamp: u32) -> Option<Image> {
        picture::image(&self.planar, size, Colours::from_byte(colours), timestamp)
    }

    /// What it was decoding stopped it, or it took too long. Another one is given the next whole
    /// picture, unless this happens again and again.
    fn died(&mut self) -> Result<(), Error> {
        self.process = None;
        let now = Instant::now();
        self.deaths.retain(|death| now.duration_since(*death) < LATELY);
        self.deaths.push_back(now);
        if self.deaths.len() > DEATHS {
            return Err(Error::Undecodable);
        }
        self.desk.state.lock().lose();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(timestamp: u32, keyframe: bool) -> Received<'static> {
        Received { timestamp, keyframe, data: &[0; 1000] }
    }

    fn jobs(desk: &Desk) -> Vec<u32> {
        let state = &mut *desk.state.lock();
        let mut jobs = Vec::new();
        while let Some(job) = state.job() {
            match job {
                Job::Decode { packet, last, .. } => {
                    assert_eq!(last, state.queue.is_empty());
                    jobs.push(packet.timestamp);
                }
                Job::Ask => jobs.push(0),
                Job::ShowAgain(_) => jobs.push(1000),
                Job::Close | Job::Hide => break,
            }
        }
        jobs
    }

    #[test]
    fn what_waits_is_bounded_and_begins_with_a_whole_picture() {
        let desk = Arc::new(Desk::default());
        let watched = Watched(desk.clone());
        watched.push(packet(1, true));
        assert!(jobs(&desk).is_empty(), "hidden");
        watched.show(Some((640, 360)));
        watched.push(packet(2, false));
        assert_eq!(jobs(&desk), [0], "a whole one is asked for, once");
        watched.push(packet(3, false));
        watched.push(packet(4, true));
        watched.push(packet(5, false));
        assert_eq!(jobs(&desk), [4, 5]);

        // A newer whole picture replaces everything that waits.
        [(6, false), (7, true), (8, false)].iter().for_each(|(time, whole)| watched.push(packet(*time, *whole)));
        assert_eq!(jobs(&desk), [7, 8]);

        // Too many: the decoder is stuck or too slow.
        (100..100 + WAITING as u32 + 5).for_each(|time| watched.push(packet(time, false)));
        assert_eq!(jobs(&desk), [0]);
        assert_eq!(desk.state.lock().bytes, 0);
        let large = vec![0; MAX_ENCODED + 1];
        watched.push(packet(200, true));
        watched.push(Received { timestamp: 201, keyframe: true, data: &large });
        assert_eq!(jobs(&desk), [200], "the whole picture that waits is still good");

        watched.show(Some((1280, 720)));
        assert_eq!(jobs(&desk), [1000]);
        // Damaged while a whole one is already there.
        [(9, false), (10, true), (11, false)].iter().for_each(|(time, whole)| watched.push(packet(*time, *whole)));
        desk.state.lock().lose();
        assert_eq!(jobs(&desk), [10, 11]);
        desk.state.lock().lose();
        desk.state.lock().lose();
        assert_eq!(jobs(&desk), [0]);
        drop(watched);
        assert!(desk.state.lock().closed);
    }
}
