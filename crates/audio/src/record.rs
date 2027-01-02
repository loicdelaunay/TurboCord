//! Records our voice into a file, for a voice message. It has a microphone of its own: a call goes on
//! as if nothing happened, and none is needed.

use crate::clip::drawn;
use crate::microphone::{BLOCK, Microphone};
use crate::opener::{self, Answer, End, Order};
use crate::port::{self, Port};
use crate::{Backend, Error, FRAME, Result, SAMPLE_RATE, Settings, decibels, loudness};
use ogg::writing::{PacketWriteEndInfo, PacketWriter};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

/// In bits per second, as the official application does.
const BITRATE: i32 = 32_000;
/// How many frames a page of the file holds: a second.
pub(crate) const PAGE: usize = 50;
/// How often the shape is measured, in blocks: ten times a second.
const MOMENT: usize = 10;
/// Of the shape, as Discord takes it.
const PARTS: usize = 256;
/// For the microphone to open: some headsets take their time.
const OPENS: Duration = Duration::from_secs(8);
/// Without any sound from it for that long, it is gone.
const DEAD: Duration = Duration::from_secs(1);

/// Recording. The microphone is open for as long as this exists.
pub struct Recorder {
    shared: Arc<Shared>,
    thread: Thread,
}

struct Shared {
    take: Mutex<Option<Take>>,
    state: Mutex<RecordState>,
    /// The bits of a `f32`, in decibels.
    level: AtomicU32,
    over: AtomicBool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RecordState {
    /// The microphone is not open yet: nothing that is said is kept.
    Opening,
    Recording,
    /// As long as it can be. What was recorded is there.
    Full,
    /// The same, if the microphone worked at first.
    Failed(Error),
}

/// How it goes, to be asked while it is displayed.
#[derive(Clone, PartialEq, Debug)]
pub struct Progress {
    pub state: RecordState,
    pub duration: Duration,
    /// Now, in decibels, 0 being the loudest sound.
    pub level: f32,
    /// The last moments, ten a second, from 0 to 255.
    pub recent: Vec<u8>,
}

/// A voice message, ready to leave.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Recorded {
    /// OGG, with one channel of Opus.
    pub file: Vec<u8>,
    pub duration: Duration,
    /// 256 bytes at most.
    pub waveform: Vec<u8>,
}

impl Recorder {
    /// Returns at once: the microphone opens afterwards. It stops by itself after `longest`.
    pub fn start(backend: Box<dyn Backend>, settings: &Settings, longest: Duration) -> Result<Self> {
        let other = |error: &dyn std::fmt::Display| Error::Other(error.to_string());
        // Nothing is there to be taken out of what it hears.
        let settings = Settings { echo_cancellation: false, ..settings.clone() };
        let microphone = Microphone::new(settings.clone(), BITRATE as u32).map_err(|error| other(&error))?;
        let take = Take::new((longest.as_secs_f64() * f64::from(SAMPLE_RATE)) as u64).map_err(|error| other(&error))?;
        let shared = Arc::new(Shared {
            take: Mutex::new(Some(take)),
            state: Mutex::new(RecordState::Opening),
            level: AtomicU32::new(f32::NEG_INFINITY.to_bits()),
            over: AtomicBool::new(false),
        });
        let given = shared.clone();
        let thread = thread::Builder::new()
            .name("recorder".into())
            .spawn(move || {
                if let Err(error) = record(&given, backend, &settings, microphone) {
                    tracing::debug!(%error, "recording");
                    *given.state.lock() = RecordState::Failed(error);
                }
            })
            .map_err(|error| other(&error))?;
        Ok(Self { shared, thread: thread.thread().clone() })
    }

    /// `recent` is how many of the last moments to give.
    pub fn progress(&self, recent: usize) -> Progress {
        let take = self.shared.take.lock();
        let (duration, recent) = take.as_ref().map_or((Duration::ZERO, Vec::new()), |take| {
            let from = take.shape.len().saturating_sub(recent);
            (take.duration(), take.shape[from..].iter().map(|value| live(*value)).collect())
        });
        Progress {
            state: self.shared.state.lock().clone(),
            duration,
            level: f32::from_bits(self.shared.level.load(Relaxed)),
            recent,
        }
    }

    /// Closes the microphone, and gives what it heard. `None` when that is nothing.
    pub fn finish(self) -> Option<Recorded> {
        let take = self.shared.take.lock().take()?;
        take.finish()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.shared.over.store(true, Relaxed);
        self.thread.unpark();
    }
}

/// What is shown while the loudest moment is not known yet: an ordinary voice takes most of the height.
fn live(loudness: f32) -> u8 {
    ((loudness / 0.35).min(1.0).powf(0.7) * 255.0) as u8
}

/// Until told to stop, or until it cannot go on.
fn record(shared: &Shared, backend: Box<dyn Backend>, settings: &Settings, mut microphone: Microphone) -> Result<()> {
    let opener = opener::start(backend, thread::current()).map_err(|error| Error::Other(error.to_string()))?;
    let mut device = settings.input.clone();
    let mut number = 0;
    let mut open = |device| {
        let (capture, port, ring) = port::capture(thread::current());
        number += 1;
        let end = Some(End::Input(Box::new(capture)));
        let _ = opener.orders.send((true, Order { number, device, missing: None, end }));
        (port, ring, number)
    };
    let (mut port, mut ring, mut order): (Arc<Port>, _, _) = open(device.clone());
    let (mut since, mut opened, mut calls) = (Instant::now(), false, 0);
    while !shared.over.load(Relaxed) {
        while let Ok((_, number, answer)) = opener.answers.try_recv() {
            match answer {
                _ if number != order => {}
                Answer::Open(_) => {
                    (opened, since) = (true, Instant::now());
                    *shared.state.lock() = RecordState::Recording;
                }
                // The chosen one is away: the default one is better than nothing.
                Answer::Failed(Error::NoDevice) if device.take().is_some() => {
                    (port, ring, order) = open(None);
                }
                Answer::Failed(error) => return Err(error),
                // Another one became the default one: not in the middle of a sentence.
                Answer::Outdated => {}
            }
        }
        if let Some(error) = port.failure() {
            return Err(error);
        }
        let now = port.calls.load(Relaxed);
        if now != calls {
            (calls, since) = (now, Instant::now());
        } else if since.elapsed() > if opened && calls > 0 { DEAD } else { OPENS } {
            return Err(if opened { Error::Lost } else { Error::NoAnswer });
        }
        let rate = port.rate.load(Relaxed);
        if rate > 0
            && let Ok(chunk) = ring.read_chunk(ring.slots())
        {
            microphone.heard(chunk.into_iter(), rate);
            let mut full = false;
            microphone.only_clean(&mut |block| {
                shared.level.store(decibels(loudness(block.iter().copied())).to_bits(), Relaxed);
                // Given to who asked for it: nothing more is wanted.
                full |= shared.take.lock().as_mut().is_none_or(|take| !take.add(block));
            });
            if full {
                *shared.state.lock() = RecordState::Full;
                return Ok(());
            }
        }
        thread::park_timeout(DEAD / 4);
    }
    Ok(())
}

/// The file being written.
struct Take {
    writer: PacketWriter<'static, Vec<u8>>,
    encoder: opus::Encoder,
    /// What the encoder puts before the first sound, in instants.
    ahead: u64,
    waiting: Vec<f32>,
    /// The last frame, which has to be known for what it is.
    last: Option<Vec<u8>>,
    frames: usize,
    /// In instants, heard and allowed.
    heard: u64,
    most: u64,
    shape: Vec<f32>,
    /// The loudness of the moment going on, and how many blocks it has.
    moment: (f32, usize),
}

/// The file has one stream, whose number means nothing.
pub(crate) const SERIAL: u32 = 1;

/// What a file of Opus starts with. `ahead` is what the encoder puts before the first sound.
pub(crate) fn begin<W: std::io::Write>(writer: &mut PacketWriter<W>, channels: u8, ahead: u64) -> std::io::Result<()> {
    // RFC 7845: the channels, what to skip, and the rate it was heard at, which is only said.
    let mut head = b"OpusHead\x01".to_vec();
    head.push(channels);
    head.extend((ahead as u16).to_le_bytes());
    head.extend(SAMPLE_RATE.to_le_bytes());
    head.extend([0, 0, 0]);
    writer.write_packet(head, SERIAL, PacketWriteEndInfo::EndPage, 0)?;
    // Nothing of the computer nor of its owner.
    let name = b"TurboCord";
    let mut tags = b"OpusTags".to_vec();
    tags.extend((name.len() as u32).to_le_bytes());
    tags.extend(name);
    tags.extend(0u32.to_le_bytes());
    writer.write_packet(tags, SERIAL, PacketWriteEndInfo::EndPage, 0)
}

impl Take {
    fn new(most: u64) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        let mut encoder = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip)?;
        encoder.set_bitrate(opus::Bitrate::Bits(BITRATE))?;
        encoder.set_complexity(9)?;
        let ahead = encoder.get_lookahead()?.clamp(0, 5000) as u64;
        let mut writer = PacketWriter::new(Vec::new());
        begin(&mut writer, 1, ahead)?;
        Ok(Self {
            writer,
            encoder,
            ahead,
            waiting: Vec::with_capacity(FRAME),
            last: None,
            frames: 0,
            heard: 0,
            most,
            shape: Vec::new(),
            moment: (0.0, 0),
        })
    }

    fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.heard as f64 / f64::from(SAMPLE_RATE))
    }

    /// `false` once it is full.
    fn add(&mut self, block: &[f32; BLOCK]) -> bool {
        if self.heard + BLOCK as u64 > self.most {
            return false;
        }
        self.heard += BLOCK as u64;
        let (loudest, blocks) = self.moment;
        self.moment = (loudest.max(loudness(block.iter().copied())), blocks + 1);
        if self.moment.1 == MOMENT {
            self.shape.push(std::mem::take(&mut self.moment).0);
        }
        self.encode(block);
        true
    }

    fn encode(&mut self, samples: &[f32]) {
        self.waiting.extend(samples);
        while self.waiting.len() >= FRAME {
            let mut data = [0; 1275];
            match self.encoder.encode_float(&self.waiting[..FRAME], &mut data) {
                Ok(length) => self.write(data[..length].to_vec()),
                Err(error) => tracing::warn!(%error, "frame of sound not encoded"),
            }
            self.waiting.drain(..FRAME);
        }
    }

    fn write(&mut self, frame: Vec<u8>) {
        if let Some(former) = self.last.replace(frame) {
            self.frames += 1;
            let full = self.frames.is_multiple_of(PAGE);
            let info = if full { PacketWriteEndInfo::EndPage } else { PacketWriteEndInfo::NormalPacket };
            // In memory, where nothing fails.
            let _ = self.writer.write_packet(former, SERIAL, info, (self.frames * FRAME) as u64);
        }
    }

    fn finish(mut self) -> Option<Recorded> {
        if self.heard == 0 {
            return None;
        }
        let duration = self.duration();
        // The encoder is late by what it put before: silence pushes the last words out.
        let rest = (self.ahead as usize + self.waiting.len()).next_multiple_of(FRAME) - self.waiting.len();
        self.encode(&vec![0.0; rest]);
        if self.moment.1 > 0 {
            self.shape.push(self.moment.0);
        }
        // The end says how much of the last frame is to be heard.
        let end = self.ahead + self.heard;
        self.writer.write_packet(self.last?, SERIAL, PacketWriteEndInfo::EndStream, end).ok()?;
        Some(Recorded { file: self.writer.into_inner(), duration, waveform: drawn(&self.shape, PARTS) })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::synthetic::Synthetic;

    /// A recording of a tone at -12 decibels, without a microphone.
    pub fn tone(frequency: f32, seconds: f32) -> Recorded {
        let mut take = Take::new(u64::MAX).unwrap();
        let turn = frequency * std::f32::consts::TAU / SAMPLE_RATE as f32;
        for block in 0..(seconds * 100.0) as usize {
            assert!(take.add(&std::array::from_fn(|at| 0.25 * ((block * BLOCK + at) as f32 * turn).sin())));
        }
        take.finish().unwrap()
    }

    #[test]
    fn a_file_says_what_it_holds() {
        let recorded = tone(440.0, 12.34);
        assert_eq!(recorded.duration, Duration::from_millis(12_340));
        assert_eq!(recorded.waveform.len(), 124);
        assert!(recorded.waveform.iter().all(|value| *value > 250), "{:?}", recorded.waveform);
        // 32 kb/s, more or less.
        assert!((30_000..65_000).contains(&recorded.file.len()), "{}", recorded.file.len());
        assert_eq!(&recorded.file[28..38], b"OpusHead\x01\x01");
        assert_eq!(tone(300.0, 90.0).waveform.len(), 256, "never more");
        assert!(Take::new(1000).unwrap().finish().is_none());
    }

    fn until(recorder: &Recorder, what: impl Fn(&Progress) -> bool) -> Progress {
        for _ in 0..1000 {
            let progress = recorder.progress(30);
            if what(&progress) {
                return progress;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("never happened: {:?}", recorder.progress(30));
    }

    #[test]
    fn the_microphone_is_only_open_while_recording() {
        let (backend, ear) = Synthetic::new(Some(440.0));
        let recorder = Recorder::start(Box::new(backend), &Synthetic::settings(), Duration::from_secs(60)).unwrap();
        let progress = until(&recorder, |progress| progress.duration > Duration::from_millis(600));
        assert_eq!(progress.state, RecordState::Recording);
        assert!((progress.level + 12.0).abs() < 1.0 && progress.recent.len() >= 5, "{progress:?}");
        assert_eq!(ear.open(), (true, false));
        let recorded = recorder.finish().unwrap();
        let clip = crate::Clip::read(&recorded.file, Duration::from_secs(60)).unwrap();
        assert_eq!(clip.duration(), recorded.duration);
        for _ in 0..200 {
            if !ear.open().0 {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("still open");
    }

    #[test]
    fn it_ends_by_itself_and_keeps_what_it_has() {
        let (backend, _ear) = Synthetic::new(Some(440.0));
        let recorder = Recorder::start(Box::new(backend), &Synthetic::settings(), Duration::from_millis(300)).unwrap();
        let progress = until(&recorder, |progress| progress.state == RecordState::Full);
        assert_eq!(progress.duration, Duration::from_millis(300));
        assert_eq!(recorder.finish().unwrap().duration, Duration::from_millis(300));

        let (backend, ear) = Synthetic::new(Some(440.0));
        // The chosen one is not there: the default one is taken.
        let settings = Settings { input: Some(crate::DeviceId("gone".into())), ..Synthetic::settings() };
        let recorder = Recorder::start(Box::new(backend), &settings, Duration::from_secs(60)).unwrap();
        until(&recorder, |progress| progress.duration > Duration::from_millis(100));
        ear.unplug(true);
        until(&recorder, |progress| progress.state == RecordState::Failed(Error::Lost));
        assert!(recorder.finish().is_some());

        let (backend, _ear) = Synthetic::new(None);
        let recorder = Recorder::start(Box::new(backend), &settings, Duration::from_secs(60)).unwrap();
        until(&recorder, |progress| progress.state == RecordState::Failed(Error::NoDevice));
        assert!(recorder.finish().is_none());
    }

    #[test]
    fn what_is_heard_is_kept_whole() {
        // Words as well as what is between them, which a call would leave out.
        let (backend, ear) = Synthetic::new(Some(440.0));
        let recorder = Recorder::start(Box::new(backend), &Synthetic::settings(), Duration::from_secs(60)).unwrap();
        until(&recorder, |progress| progress.duration > Duration::from_millis(400));
        ear.hush(true);
        until(&recorder, |progress| progress.duration > Duration::from_millis(1200));
        let recorded = recorder.finish().unwrap();
        let (loud, quiet) = (recorded.waveform[2], recorded.waveform[9]);
        assert!(loud > 240 && quiet < 10, "{:?}", recorded.waveform);
    }
}
