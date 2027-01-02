//! The thread of a call. The speakers set its pace: each time they take sound, it prepares the next.

use crate::microphone::{Gate, Microphone};
use crate::mixer::{Mixer, Packet, TICK};
use crate::opener::{self, Answer, End, Opener, Order};
use crate::port::{self, Port};
use crate::resample::Resampler;
use crate::{
    Backend, Clip, Controls, Cue, DeviceId, DeviceState, Error, Event, Host, Levels, Measures, Received, Result,
    SAMPLE_RATE, Settings, Source, Track,
};
use neteq::api::clock::Clock;
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

/// Frames waiting for the engine: a second of 20 people. More only come if it is stuck.
const MOST_WAITING: usize = 1000;
/// Without any call from a device for that long, it is gone, whatever the system says.
const DEAD: Duration = Duration::from_secs(1);
/// Some headsets take time before their first sound.
const SLOW: Duration = Duration::from_secs(6);
/// After a failure, longer each time.
const RETRIES: [u64; 6] = [100, 500, 1000, 2000, 5000, 10_000];
/// Sound heard while the engine was held up, in milliseconds: beyond, it is better lost than late.
const LATE: usize = 200;
/// In instants of the output, what is prepared in advance beyond what the device takes at once:
/// nothing at first, more each time that was not enough, up to a limit.
const MARGIN_MOST: u32 = 2400;
const MARGIN_STEP: u32 = 240;
/// How long without a fault before it shrinks.
const STEADY: Duration = Duration::from_secs(30);

/// Time since the start of the call.
#[derive(Clone, Copy)]
struct Since(Instant);

impl Clock for Since {
    fn current_time_us(&self) -> i64 {
        self.0.elapsed().as_micros() as i64
    }
}

/// What other threads ask for, all at once.
#[derive(Default)]
pub struct Orders {
    pub settings: Option<Settings>,
    pub controls: Option<Controls>,
    pub volumes: Vec<(Source, f32)>,
    pub cues: Vec<Cue>,
    pub effects: Vec<(Arc<Clip>, f32)>,
    pub listen: Option<Option<Arc<Track>>>,
    pub gone: Vec<Source>,
    pub over: bool,
}

pub struct Shared {
    clock: Since,
    orders: Mutex<Orders>,
    packets: Mutex<VecDeque<Packet>>,
    levels: Mutex<Levels>,
    /// Someone looks at them.
    watched: AtomicBool,
    pub measures: Mutex<Measures>,
    /// No device wakes the thread: whoever has something for it must.
    alone: AtomicBool,
    thread: OnceLock<Thread>,
}

impl Shared {
    fn wake(&self) {
        if let Some(thread) = self.thread.get() {
            thread.unpark();
        }
    }

    pub fn order(&self, change: impl FnOnce(&mut Orders)) {
        change(&mut self.orders.lock());
        self.wake();
    }

    pub fn levels(&self) -> Levels {
        self.watched.store(true, Relaxed);
        self.levels.lock().clone()
    }

    pub fn receive(&self, frame: Received<'_>) {
        // Checked again later, but nothing absurd is kept meanwhile.
        if frame.data.is_empty() || frame.data.len() > 8000 {
            return;
        }
        let packet = Packet {
            source: frame.source,
            ssrc: frame.ssrc,
            sequence: frame.sequence,
            timestamp: frame.timestamp,
            data: frame.data.to_vec(),
            received: self.clock.current_time_us(),
        };
        let mut packets = self.packets.lock();
        if packets.len() < MOST_WAITING {
            packets.push_back(packet);
        }
        drop(packets);
        if self.alone.load(Relaxed) {
            self.wake();
        }
    }
}

pub fn start(
    backend: Box<dyn Backend>,
    settings: Settings,
    controls: Controls,
    host: Box<dyn Host>,
) -> Result<Arc<Shared>> {
    let other = |error: &dyn std::fmt::Display| Error::Other(error.to_string());
    let clock = Since(Instant::now());
    let microphone = Microphone::new(settings.clone(), controls.bitrate).map_err(|error| other(&error))?;
    let shared = Arc::new(Shared {
        clock,
        orders: Mutex::default(),
        packets: Mutex::default(),
        levels: Mutex::default(),
        watched: AtomicBool::new(false),
        measures: Mutex::default(),
        alone: AtomicBool::new(true),
        thread: OnceLock::new(),
    });
    let given = shared.clone();
    let thread = thread::Builder::new()
        .name("voice".into())
        .spawn(move || {
            crate::priority::raise();
            let opener = match opener::start(backend, thread::current()) {
                Ok(opener) => opener,
                Err(error) => {
                    tracing::error!(%error, "no thread for the sound devices");
                    return;
                }
            };
            let mut mixer = Mixer::new(Arc::new(clock));
            mixer.output_volume = settings.output_volume;
            mixer.deafened = controls.deafened;
            mixer.ring(controls.ring);
            let run = Run {
                shared: given,
                settings,
                controls,
                host,
                opener,
                orders: 0,
                microphone,
                sending: false,
                mixer,
                input: Side::new(),
                output: Side::new(),
                output_rate: None,
                margin: 0,
                missed: 0,
                steady: Instant::now(),
                cues_since: None,
                shown: Instant::now(),
            };
            run.run();
        })
        .map_err(|error| other(&error))?;
    let _ = shared.thread.set(thread.thread().clone());
    // An order given before that would have woken nobody.
    thread.thread().unpark();
    Ok(shared)
}

/// One of the two devices.
struct Side<R> {
    /// What it should be, when it should be open at all.
    wanted: Option<Option<DeviceId>>,
    /// The chosen device is not there: the default one stands for it.
    replaced: bool,
    state: State<R>,
    /// The order whose answer counts.
    order: u64,
    failures: usize,
    /// The device failed, and has not been closed yet.
    abandoned: bool,
    told: DeviceState,
    /// To be told to the host.
    news: Vec<DeviceState>,
}

enum State<R> {
    Closed,
    Opening {
        since: Instant,
        port: Arc<Port>,
        ring: R,
    },
    Open {
        port: Arc<Port>,
        ring: R,
        calls: u32,
        last: Instant,
        called: bool,
    },
    /// Until the next try.
    Failed(Instant),
}

impl<R> Side<R> {
    fn new() -> Self {
        Self {
            wanted: None,
            replaced: false,
            state: State::Closed,
            order: 0,
            failures: 0,
            abandoned: false,
            told: DeviceState::Closed,
            news: Vec::new(),
        }
    }

    fn ring(&mut self) -> Option<(&Arc<Port>, &mut R)> {
        match &mut self.state {
            State::Open { port, ring, .. } => Some((port, ring)),
            _ => None,
        }
    }

    fn is_open(&self) -> bool {
        matches!(self.state, State::Open { .. })
    }

    fn say(&mut self, state: DeviceState) {
        if self.told != state {
            self.told = state.clone();
            self.news.push(state);
        }
    }

    /// Whether a device has to be opened or closed for things to be as wanted.
    fn unsettled(&mut self, wanted: Option<Option<DeviceId>>, now: Instant) -> bool {
        if self.wanted != wanted {
            // Another device deserves a try at once.
            self.wanted = wanted;
            self.replaced = false;
            self.failures = 0;
            return true;
        }
        matches!(self.state, State::Failed(until) if until <= now)
    }

    fn answered(&mut self, answer: Answer) {
        match answer {
            Answer::Open(name) => {
                if let State::Opening { port, ring, .. } = std::mem::replace(&mut self.state, State::Closed) {
                    self.state = State::Open { port, ring, calls: 0, last: Instant::now(), called: false };
                    self.say(DeviceState::Open(name));
                }
            }
            // The default one is better than nothing.
            Answer::Failed(Error::NoDevice) if !self.replaced && matches!(self.wanted, Some(Some(_))) => {
                self.replaced = true;
                self.state = State::Failed(Instant::now());
            }
            Answer::Failed(error) => self.fail(error),
            Answer::Outdated => {
                self.replaced = false;
                self.state = State::Failed(Instant::now());
            }
        }
    }

    fn fail(&mut self, error: Error) {
        tracing::debug!(%error, "sound device");
        let wait = RETRIES[self.failures.min(RETRIES.len() - 1)];
        self.failures += 1;
        // The chosen one may be there again, or gone.
        self.replaced = false;
        self.abandoned = true;
        self.state = State::Failed(Instant::now() + Duration::from_millis(wait));
        self.say(DeviceState::Failed(error));
    }

    /// Notices that a device stopped, even when the system says nothing: some just fall silent.
    fn watch(&mut self) {
        let now = Instant::now();
        let error = match &mut self.state {
            State::Open { port, calls, last, called, .. } => {
                let current = port.calls.load(Relaxed);
                if current != *calls {
                    (*calls, *last, *called) = (current, now, true);
                    if current > 200 {
                        self.failures = 0;
                    }
                }
                let patience = if *called { DEAD } else { SLOW };
                port.failure().or((now - *last > patience).then_some(Error::Lost))
            }
            State::Opening { since, .. } if now - *since > SLOW => {
                // Still waiting: nothing else can be opened meanwhile.
                self.say(DeviceState::Failed(Error::NoAnswer));
                None
            }
            _ => None,
        };
        if let Some(error) = error {
            self.fail(error);
        }
    }

    /// When to look again.
    fn patience(&self, now: Instant) -> Option<Duration> {
        match &self.state {
            State::Closed => None,
            State::Opening { .. } => Some(SLOW),
            State::Open { .. } => Some(DEAD / 2),
            State::Failed(until) => Some(until.saturating_duration_since(now)),
        }
    }
}

struct Run {
    shared: Arc<Shared>,
    settings: Settings,
    controls: Controls,
    host: Box<dyn Host>,
    opener: Opener,
    /// How many were given, to number them.
    orders: u64,
    microphone: Microphone,
    /// Whether we speak, as last told.
    sending: bool,
    mixer: Mixer,
    input: Side<rtrb::Consumer<f32>>,
    output: Side<rtrb::Producer<f32>>,
    /// Of the output, with what converts to it.
    output_rate: Option<(u32, Option<Resampler>)>,
    margin: u32,
    missed: u32,
    steady: Instant,
    cues_since: Option<Instant>,
    shown: Instant,
}

impl Run {
    fn run(mut self) {
        while self.take_orders() {
            self.answers();
            self.decide();
            self.capture();
            self.receive();
            self.render();
            self.tell();
            match self.pause() {
                Some(time) => thread::park_timeout(time),
                None => thread::park(),
            }
        }
        // The others hear the end of a sentence, not a hole.
        let (microphone, host) = (&mut self.microphone, &mut self.host);
        microphone.closed(&mut |frame| host.encoded(frame));
    }

    fn take_orders(&mut self) -> bool {
        let orders = std::mem::take(&mut *self.shared.orders.lock());
        if orders.over {
            return false;
        }
        if let Some(settings) = orders.settings {
            self.microphone.configure(&settings);
            self.mixer.output_volume = settings.output_volume;
            self.settings = settings;
        }
        if let Some(controls) = orders.controls {
            self.microphone.set_bitrate(controls.bitrate);
            self.mixer.deafened = controls.deafened;
            self.mixer.ring(controls.ring);
            if !controls.monitor {
                self.mixer.stop_hearing_oneself();
                if self.controls.monitor {
                    self.microphone.shut();
                }
            }
            self.controls = controls;
        }
        for (source, volume) in orders.volumes {
            self.mixer.set_volume(source, volume);
        }
        for source in orders.gone {
            self.shared.packets.lock().retain(|packet| packet.source != source);
            self.mixer.forget(source);
        }
        for cue in orders.cues {
            self.mixer.play(cue);
        }
        for (clip, volume) in orders.effects {
            self.mixer.effect(clip, volume);
        }
        if let Some(track) = orders.listen {
            self.mixer.listen(track);
        }
        true
    }

    /// Opens and closes devices, for them to be as they should.
    fn decide(&mut self) {
        let now = Instant::now();
        // A sound that could not be played for two seconds has lost its meaning.
        if !self.mixer.has_cues() || self.output.is_open() {
            self.cues_since = None;
        } else if now - *self.cues_since.get_or_insert(now) > Duration::from_secs(2) {
            let why = match &self.output.told {
                DeviceState::Failed(error) => error.clone(),
                _ => Error::NoAnswer,
            };
            self.mixer.drop_cues(why);
            self.cues_since = None;
        }
        let input = !self.controls.muted || self.controls.monitor;
        let output =
            !self.controls.deafened || self.controls.monitor || self.controls.ring.is_some() || self.mixer.has_cues();
        let input = input.then(|| self.settings.input.clone());
        let output = output.then(|| self.settings.output.clone());

        let reopen = self.input.unsettled(input, now);
        if reopen || std::mem::take(&mut self.input.abandoned) {
            let (microphone, host) = (&mut self.microphone, &mut self.host);
            microphone.closed(&mut |frame| host.encoded(frame));
            let end = if reopen && self.input.wanted.is_some() {
                let (capture, port, ring) = port::capture(thread::current());
                self.input.state = State::Opening { since: now, port, ring };
                Some(End::Input(Box::new(capture)))
            } else {
                None
            };
            self.orders += 1;
            order(&mut self.input, true, self.orders, end, &self.opener);
        }
        let reopen = self.output.unsettled(output, now);
        if reopen || std::mem::take(&mut self.output.abandoned) {
            self.output_rate = None;
            let end = if reopen && self.output.wanted.is_some() {
                let (playing, port, ring) = port::playing(thread::current());
                self.output.state = State::Opening { since: now, port, ring };
                Some(End::Output(Box::new(playing)))
            } else {
                None
            };
            self.orders += 1;
            order(&mut self.output, false, self.orders, end, &self.opener);
        }
        self.shared.alone.store(!self.output.is_open() && !self.input.is_open(), Relaxed);
        for state in self.input.news.drain(..) {
            self.host.event(Event::Input(state));
        }
        for state in self.output.news.drain(..) {
            self.host.event(Event::Output(state));
        }
    }

    fn answers(&mut self) {
        while let Ok((input, number, answer)) = self.opener.answers.try_recv() {
            if input && self.input.order == number {
                self.input.answered(answer);
                if self.input.is_open() {
                    self.microphone.opened((self.shared.clock.current_time_us() * 48 / 1000) as u32);
                }
            } else if !input && self.output.order == number {
                self.output.answered(answer);
            }
        }
        self.input.watch();
        self.output.watch();
    }

    fn capture(&mut self) {
        if let Some((port, ring)) = self.input.ring() {
            let rate = port.rate.load(Relaxed);
            if rate > 0 {
                let late = rate as usize * LATE / 1000;
                let waiting = ring.slots();
                if waiting > late
                    && let Ok(chunk) = ring.read_chunk(waiting - late / 4)
                {
                    self.microphone.skip(chunk.len());
                    chunk.commit_all();
                }
                if let Ok(chunk) = ring.read_chunk(ring.slots()) {
                    self.microphone.heard(chunk.into_iter(), rate);
                }
            }
            let gate = Gate { talking: self.controls.talking, monitor: self.controls.monitor };
            let (mixer, host) = (&mut self.mixer, &mut self.host);
            self.microphone.process(gate, &mut |frame| host.encoded(frame), &mut |block| mixer.hear_oneself(block));
        }
        // Compared with what was told last: closing the microphone ends a sentence too.
        let sending = self.microphone.is_sending();
        if self.sending != sending {
            self.sending = sending;
            self.host.event(Event::Speaking { source: None, on: sending });
        }
    }

    fn receive(&mut self) {
        let mut packets = std::mem::take(&mut *self.shared.packets.lock());
        for packet in packets.drain(..) {
            self.mixer.receive(packet);
        }
        // Its memory serves again, unless some came meanwhile.
        let mut current = self.shared.packets.lock();
        if current.is_empty() {
            *current = packets;
        }
        drop(current);
        self.mixer.check();
        for (source, on) in self.mixer.changes.drain(..) {
            self.host.event(Event::Speaking { source: Some(source), on });
        }
    }

    fn render(&mut self) {
        let Some((port, ring)) = self.output.ring() else { return };
        let rate = port.rate.load(Relaxed);
        if rate == 0 {
            return;
        }
        let missed = port.missed.swap(0, Relaxed);
        if missed > 0 {
            self.missed += missed;
            self.margin = (self.margin + MARGIN_STEP).min(MARGIN_MOST);
            self.steady = Instant::now();
        } else if self.margin > 0 && self.steady.elapsed() > STEADY {
            self.margin -= MARGIN_STEP;
            self.steady = Instant::now();
        }
        let wanted = (port.largest.load(Relaxed) + self.margin) as usize * 2;
        let capacity = ring.buffer().capacity();
        if self.output_rate.as_ref().is_none_or(|(known, _)| *known != rate) {
            let resampler = (rate != SAMPLE_RATE).then(|| Resampler::new(SAMPLE_RATE, rate, 2));
            self.output_rate = Some((rate, resampler));
        }
        let mut converted = Vec::new();
        while capacity - ring.slots() < wanted.min(capacity / 2) {
            let mut block = [0.0; TICK];
            self.mixer.render(&mut block);
            self.microphone.played(&block);
            let samples = match &mut self.output_rate {
                Some((_, Some(resampler))) => {
                    converted.clear();
                    resampler.push(&block, &mut converted);
                    &converted[..]
                }
                _ => &block[..],
            };
            for sample in samples {
                let _ = ring.push(*sample);
            }
        }
    }

    /// Says how loud it is, if anybody looks.
    fn tell(&mut self) {
        if std::mem::take(&mut self.mixer.listened) {
            self.host.event(Event::Listened);
        }
        if self.shown.elapsed() < Duration::from_millis(30) && !self.shared.alone.load(Relaxed) {
            return;
        }
        self.shown = Instant::now();
        *self.shared.measures.lock() = Measures {
            heard: self.mixer.heard,
            invented: self.mixer.invented,
            delay: self.mixer.delay(),
            missed: self.missed,
        };
        if self.shared.watched.load(Relaxed) {
            let open = self.input.ring().is_some();
            *self.shared.levels.lock() = Levels {
                microphone: open.then(|| self.microphone.level()),
                passing: open && self.microphone.is_passing(),
                sending: self.microphone.is_sending(),
                sources: self.mixer.levels(),
            };
        }
    }

    /// How long nothing can happen without someone waking the thread. `None` when that is for ever:
    /// muted and deafened, a call costs nothing.
    fn pause(&self) -> Option<Duration> {
        let now = Instant::now();
        let speaking = self.mixer.anyone_speaking().then_some(Duration::from_millis(200));
        let cues = self.mixer.has_cues().then_some(Duration::from_millis(500));
        [self.input.patience(now), self.output.patience(now), speaking, cues].into_iter().flatten().min()
    }
}

fn order<R>(side: &mut Side<R>, input: bool, number: u64, end: Option<End>, opener: &Opener) {
    side.order = number;
    if side.wanted.is_none() {
        side.state = State::Closed;
        side.say(DeviceState::Closed);
    }
    let chosen = side.wanted.clone().flatten();
    let (device, missing) = if side.replaced { (None, chosen) } else { (chosen, None) };
    // The thread of devices only ends after this one.
    let _ = opener.orders.send((input, Order { number, device, missing, end }));
}
