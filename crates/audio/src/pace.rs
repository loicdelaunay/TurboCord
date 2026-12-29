//! What invented devices have in common: a thread that calls every 10 ms, as a sound card would.

use crate::{Error, OpenDevice, Result};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const PERIOD: Duration = Duration::from_millis(10);

struct Paced {
    name: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// Catches up when late, `step` being told by how much. Stops when it says `false`, or when what is returned is dropped.
pub fn start(name: String, mut step: impl FnMut(Duration) -> bool + Send + 'static) -> Result<Box<dyn OpenDevice>> {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let thread = thread::Builder::new()
        .name("invented-sound".into())
        .spawn(move || {
            // As those of real devices.
            crate::priority::raise();
            let mut next = Instant::now();
            while !stopped.load(Relaxed) && step(next.elapsed()) {
                next += PERIOD;
                thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        })
        .map_err(|error| Error::Other(error.to_string()))?;
    Ok(Box::new(Paced { name, stop, thread: Some(thread) }))
}

impl OpenDevice for Paced {
    fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for Paced {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
