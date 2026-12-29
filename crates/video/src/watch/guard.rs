//! Ends decoders that do not answer: reading a pipe cannot be given a limit of time everywhere.
//! One thread for all of them, which wakes once a second and is gone with the last video.

use parking_lot::Mutex;
use std::{
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_secs(1);

type Kill = Box<dyn Fn() + Send + Sync>;

static WATCHED: Mutex<Vec<Weak<Guard>>> = Mutex::new(Vec::new());

pub struct Guard {
    /// In milliseconds since the first guard, 0 for none.
    deadline: AtomicU64,
    kill: Kill,
}

fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

impl Guard {
    pub fn new(kill: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        let guard = Arc::new(Self { deadline: AtomicU64::new(0), kill: Box::new(kill) });
        let watched = &mut *WATCHED.lock();
        watched.push(Arc::downgrade(&guard));
        if watched.len() == 1 {
            let spawned = thread::Builder::new().name("video guard".into()).spawn(run);
            if spawned.is_err() {
                // The next video tries again.
                watched.clear();
            }
        }
        guard
    }

    /// Until the answer, after which [`Self::rest`] is called.
    pub fn arm(&self, limit: Duration) {
        self.deadline.store(now() + limit.as_millis() as u64, Ordering::Release);
    }

    pub fn rest(&self) {
        self.deadline.store(0, Ordering::Release);
    }
}

fn run() {
    loop {
        thread::sleep(TICK);
        let late: Vec<_> = {
            let watched = &mut *WATCHED.lock();
            watched.retain(|guard| guard.strong_count() > 0);
            if watched.is_empty() {
                return;
            }
            let now = now();
            let late = |guard: &Arc<Guard>| (1..now).contains(&guard.deadline.load(Ordering::Acquire));
            watched.iter().filter_map(Weak::upgrade).filter(late).collect()
        };
        late.iter().for_each(|guard| {
            guard.rest();
            (guard.kill)();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn only_those_who_are_late_are_ended() {
        let (kill, killed) = mpsc::channel();
        let guards = [1, 2, 3].map(|name| {
            let kill = kill.clone();
            Guard::new(move || kill.send(name).unwrap())
        });
        guards[0].arm(Duration::from_secs(3600));
        guards[1].arm(Duration::from_millis(1));
        guards[2].arm(Duration::from_millis(1));
        guards[2].rest();
        assert_eq!(killed.recv_timeout(Duration::from_secs(60)), Ok(2));
        assert!(killed.recv_timeout(Duration::from_millis(1500)).is_err(), "and only once");
    }
}
