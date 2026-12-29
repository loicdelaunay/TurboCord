//! Logs go to the error output, and to a file in developer mode only.

use parking_lot::Mutex;
use std::{
    fs::File,
    io::{self, Write},
    path::Path,
};
use tracing::{Level, Metadata};
use tracing_subscriber::{EnvFilter, Layer, filter::filter_fn, fmt, layer::SubscriberExt, util::SubscriberInitExt};

static FILE: Mutex<Option<Limited>> = Mutex::new(None);

/// A log that grows without anyone looking at it must not fill a disk.
const MAX_FILE: u64 = 8 << 20;

struct Limited {
    file: File,
    left: u64,
}

struct Output;

impl Write for Output {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        // Nobody may be reading it, on Windows in particular.
        let _ = io::stderr().write_all(line);
        if let Some(log) = &mut *FILE.lock()
            && let Some(left) = log.left.checked_sub(line.len() as u64)
        {
            log.left = left;
            let _ = log.file.write_all(line);
        }
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Libraries that write headers or frames, and so tokens, when asked for details.
fn is_safe(meta: &Metadata) -> bool {
    const NETWORK: [&str; 8] =
        ["h2", "hyper", "hyper_util", "reqwest", "rustls", "tungstenite", "tokio_tungstenite", "tower"];
    let library = meta.target().split("::").next().unwrap_or_default();
    *meta.level() <= Level::INFO || !NETWORK.contains(&library)
}

pub fn init() {
    // `neteq` calls errors the few packets it does without at the start of a call.
    let filter = EnvFilter::try_from_env("TURBOCORD_LOG").unwrap_or_else(|_| EnvFilter::new("warn,neteq=off"));
    let lines = fmt::layer().with_ansi(false).with_writer(|| Output).with_filter(filter_fn(is_safe));
    tracing_subscriber::registry().with(filter).with(lines).init();
}

/// Starts or stops writing `logs/turbocord.log`, a new one at each start.
pub fn write_file(data_dir: &Path, wanted: bool) {
    let mut current = FILE.lock();
    if wanted == current.is_some() {
        return;
    }
    *current = wanted.then(|| data_dir.join("logs")).and_then(|dir| {
        std::fs::create_dir_all(&dir).ok()?;
        let file = File::create(dir.join("turbocord.log")).ok()?;
        Some(Limited { file, left: MAX_FILE })
    });
}
