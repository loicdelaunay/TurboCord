//! Between a callback of the system, which can neither wait nor allocate, and the engine.

use crate::{Error, Format, Input, Output};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread::Thread;

/// In samples: half a second of stereo at 192 kHz. When it is full, the engine is long dead.
const CAPACITY: usize = 192_000;

/// What both sides know of an open device.
#[derive(Default)]
pub struct Port {
    /// 0 until the device has called.
    pub rate: AtomicU32,
    /// Goes on as long as the device lives.
    pub calls: AtomicU32,
    /// The largest number of instants asked for at once.
    pub largest: AtomicU32,
    /// How many times there was not enough to play.
    pub missed: AtomicU32,
    failure: Mutex<Option<Error>>,
}

impl Port {
    pub fn failure(&self) -> Option<Error> {
        self.failure.lock().take()
    }
}

pub struct Capture {
    port: Arc<Port>,
    ring: rtrb::Producer<f32>,
    engine: Thread,
    /// Instants given since the start.
    given: u64,
}

pub fn capture(engine: Thread) -> (Capture, Arc<Port>, rtrb::Consumer<f32>) {
    let (producer, consumer) = rtrb::RingBuffer::new(CAPACITY);
    let port = Arc::new(Port::default());
    (Capture { port: port.clone(), ring: producer, engine, given: 0 }, port, consumer)
}

impl Input for Capture {
    fn heard(&mut self, format: Format, samples: &[f32]) {
        let channels = usize::from(format.channels.max(1));
        // The first two are the microphone; others, on some sound cards, are something else.
        let used = channels.min(2);
        for frame in samples.chunks_exact(channels) {
            let sum: f32 = frame[..used].iter().sum();
            let _ = self.ring.push(sum / used as f32);
        }
        self.port.rate.store(format.rate, Relaxed);
        self.port.calls.fetch_add(1, Relaxed);
        // Some devices give half a millisecond at a time: the engine can do nothing with less than ten.
        let block = u64::from(format.rate / 100).max(1);
        let before = self.given / block;
        self.given += (samples.len() / channels) as u64;
        if self.given / block != before {
            self.engine.unpark();
        }
    }

    fn failed(&mut self, error: Error) {
        *self.port.failure.lock() = Some(error);
        self.engine.unpark();
    }
}

pub struct Playing {
    port: Arc<Port>,
    ring: rtrb::Consumer<f32>,
    engine: Thread,
    /// Something was given once: from then on, missing sound is a fault.
    started: bool,
    /// Instants asked for the last time.
    asked: usize,
}

pub fn playing(engine: Thread) -> (Playing, Arc<Port>, rtrb::Producer<f32>) {
    let (producer, consumer) = rtrb::RingBuffer::new(CAPACITY);
    let port = Arc::new(Port::default());
    (Playing { port: port.clone(), ring: consumer, engine, started: false, asked: 0 }, port, producer)
}

impl Output for Playing {
    fn ready(&self) -> bool {
        !self.started || self.ring.slots() / 2 >= self.asked
    }

    fn fill(&mut self, format: Format, samples: &mut [f32]) {
        let channels = usize::from(format.channels.max(1));
        let wanted = samples.len() / channels;
        let ready = (self.ring.slots() / 2).min(wanted);
        samples.fill(0.0);
        for frame in samples.chunks_exact_mut(channels).take(ready) {
            let (Ok(left), Ok(right)) = (self.ring.pop(), self.ring.pop()) else { break };
            match frame {
                [only] => *only = (left + right) / 2.0,
                [first, second, ..] => (*first, *second) = (left, right),
                [] => {}
            }
        }
        if ready < wanted && self.started {
            self.port.missed.fetch_add(1, Relaxed);
        }
        // Hears about it once: a pause of the engine is one fault, not one per call.
        self.started = ready == wanted;
        self.asked = wanted;
        self.port.rate.store(format.rate, Relaxed);
        self.port.largest.fetch_max(wanted as u32, Relaxed);
        self.port.calls.fetch_add(1, Relaxed);
        self.engine.unpark();
    }

    fn failed(&mut self, error: Error) {
        *self.port.failure.lock() = Some(error);
        self.engine.unpark();
    }
}
