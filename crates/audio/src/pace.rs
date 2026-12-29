//! What invented devices have in common: one clock, that calls them all every 10 ms as sound cards
//! would.
//!
//! On a computer that is late, a real sound card goes on, and holes are heard. Here time slows down
//! for everybody instead: a test then says something of the engine, not of the computer.

use crate::{Error, OpenDevice, Result};
use parking_lot::Mutex;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const PERIOD: Duration = Duration::from_millis(10);
/// How long the engine is waited for. After that it is its own fault.
const PATIENCE: Duration = Duration::from_millis(200);

/// What the clock asks a device.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Is there enough to play already?
    Ready,
    /// 10 ms went by. The answer says whether the device goes on.
    Tick,
}

type Step = Box<dyn FnMut(Ask) -> bool + Send>;
/// Emptied when the device stops.
type Slot = Arc<Mutex<Option<Step>>>;

#[derive(Default)]
struct Clock {
    slots: Vec<Slot>,
    running: bool,
}

static CLOCK: Mutex<Clock> = Mutex::new(Clock { slots: Vec::new(), running: false });

pub struct Paced {
    name: String,
    slot: Slot,
}

/// Stops when `step` says so, or when what is returned is dropped.
pub fn start(name: String, step: impl FnMut(Ask) -> bool + Send + 'static) -> Result<Box<dyn OpenDevice>> {
    Ok(Box::new(paced(name, step)?))
}

pub fn paced(name: String, step: impl FnMut(Ask) -> bool + Send + 'static) -> Result<Paced> {
    let slot: Slot = Arc::new(Mutex::new(Some(Box::new(step))));
    let mut clock = CLOCK.lock();
    if !clock.running {
        thread::Builder::new()
            .name("invented-sound".into())
            .spawn(run)
            .map_err(|error| Error::Other(error.to_string()))?;
        clock.running = true;
    }
    clock.slots.push(slot.clone());
    Ok(Paced { name, slot })
}

/// Ends with the last device.
fn run() {
    // As the threads of real devices.
    crate::priority::raise();
    let mut next = Instant::now();
    loop {
        let slots = {
            let mut clock = CLOCK.lock();
            clock.slots.retain(|slot| slot.lock().is_some());
            if clock.slots.is_empty() {
                clock.running = false;
                return;
            }
            clock.slots.clone()
        };
        let ready = |slot: &Slot| slot.lock().as_mut().is_none_or(|step| step(Ask::Ready));
        let since = Instant::now();
        while !slots.iter().all(ready) && since.elapsed() < PATIENCE {
            thread::sleep(PERIOD / 20);
        }
        for slot in &slots {
            let mut step = slot.lock();
            if step.as_mut().is_some_and(|step| !step(Ask::Tick)) {
                *step = None;
            }
        }
        // A little late, it catches up, at twice the speed at most. Very late, the time is lost.
        let now = Instant::now();
        next += PERIOD;
        if now > next + 5 * PERIOD {
            next = now;
        }
        thread::sleep(next.saturating_duration_since(now).max(PERIOD / 2));
    }
}

impl OpenDevice for Paced {
    fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for Paced {
    fn drop(&mut self) {
        // Waits for the end of a call in progress: none comes after this.
        let step = self.slot.lock().take();
        drop(step);
    }
}
