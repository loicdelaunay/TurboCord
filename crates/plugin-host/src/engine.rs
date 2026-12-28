//! Compilation, limits and interruption of plugin code.

use crate::{
    files,
    guest::{Guest, link},
    package,
};
use parking_lot::{Condvar, Mutex};
use std::{
    ffi::OsStr,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use wasmtime::{
    Config, Engine,
    component::{Component, Linker},
};

const COMPILE_FLAG: &str = "--turbocord-compile-plugin";
const COMPILE_LIMIT: Duration = Duration::from_secs(60);

/// Where WebAssembly is turned into machine code.
#[derive(Clone, Debug)]
pub enum Compiler {
    /// In a short-lived child process, so that the memory of the compiler is
    /// given back and a compiler crash stays there. The program must call
    /// [`run_compiler`] first thing in `main`; it is normally the current one.
    Child(PathBuf),
    InProcess,
}

/// Turns this process into the compiler and never returns when it was started
/// as one by [`Compiler::Child`]. Does nothing otherwise.
pub fn run_compiler() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(COMPILE_FLAG)) {
        return;
    }
    let code = match (args.next(), args.next()) {
        (Some(input), Some(output)) => match compile(input.as_ref(), output.as_ref()) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        _ => 2,
    };
    std::process::exit(code)
}

fn compile(input: &Path, output: &Path) -> Result<(), String> {
    let bytes = fs::read(input).map_err(|e| e.to_string())?;
    let engine = engine().map_err(|e| e.to_string())?;
    let code = engine.precompile_component(&bytes).map_err(|e| format!("{e:#}"))?;
    files::write(output, &code).map_err(|e| e.to_string())
}

fn compile_in_child(program: &Path, input: &Path, output: &Path) -> Result<(), String> {
    let mut child = Command::new(program)
        .args([COMPILE_FLAG.as_ref(), input.as_os_str(), output.as_os_str()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start the compiler: {e}"))?;
    let deadline = Instant::now() + COMPILE_LIMIT;
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if Instant::now() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("compilation took too long".into());
            }
            None => thread::sleep(Duration::from_millis(10)),
        }
    };
    if status.success() {
        return Ok(());
    }
    let mut message = String::new();
    if let Some(stderr) = child.stderr.take() {
        let _ = std::io::Read::read_to_string(&mut std::io::Read::take(stderr, 4096), &mut message);
    }
    Err(format!("the compiler failed ({status}): {}", message.trim()))
}

fn engine() -> wasmtime::Result<Engine> {
    let mut config = Config::new();
    // Nothing a Rust plugin needs is lost, and less of the compiler is exposed.
    config
        .epoch_interruption(true)
        .wasm_multi_memory(false)
        .wasm_memory64(false)
        .wasm_relaxed_simd(false)
        .wasm_tail_call(false)
        .generate_address_map(false);
    Engine::new(&config)
}

pub(crate) struct Runtime {
    pub engine: Engine,
    pub linker: Linker<Guest>,
    pub watchdog: Watchdog,
    compatibility: u64,
}

impl Runtime {
    pub fn new() -> wasmtime::Result<Self> {
        let engine = engine()?;
        let linker = link(&engine)?;
        let mut hasher = DefaultHasher::new();
        engine.precompile_compatibility_hash().hash(&mut hasher);
        Ok(Self { watchdog: Watchdog::new(engine.clone()), linker, compatibility: hasher.finish(), engine })
    }

    /// Loads `<dir>/<sha256>.wasm`, compiling it if this version of the engine
    /// has not done so yet.
    pub fn component(&self, dir: &Path, sha256: &str, compiler: &Compiler) -> Result<Component, String> {
        let source = dir.join(format!("{sha256}.wasm"));
        let compiled = dir.join(format!("{sha256}-{:016x}.cwasm", self.compatibility));
        if compiled.exists()
            && let Ok(component) = self.load(&compiled)
        {
            return Ok(component);
        }
        let bytes = fs::read(&source).map_err(|e| e.to_string())?;
        if package::sha256(&bytes) != sha256 {
            return Err("the installed file was altered".into());
        }
        drop(bytes);
        match compiler {
            Compiler::InProcess => compile(&source, &compiled)?,
            Compiler::Child(program) => compile_in_child(program, &source, &compiled)?,
        }
        self.load(&compiled).map_err(|e| format!("{e:#}"))
    }

    #[expect(unsafe_code)]
    fn load(&self, compiled: &Path) -> wasmtime::Result<Component> {
        // SAFETY: the file is only ever written by `compile`, atomically, in a
        // directory private to the user; downloads never provide one.
        unsafe { Component::deserialize_file(&self.engine, compiled) }
    }
}

/// Interrupts a call that lasts too long.
///
/// Its thread sleeps until a call starts and wakes up once per time limit while
/// calls keep coming, not once per call. It does not wake up when idle.
pub(crate) struct Watchdog(Arc<Watch>);

struct Watch {
    state: Mutex<WatchState>,
    changed: Condvar,
}

#[derive(Default)]
struct WatchState {
    deadline: Option<Instant>,
    /// When the thread will look at `deadline` by itself.
    wakes_at: Option<Instant>,
    stopped: bool,
}

pub(crate) struct Watched<'a>(&'a Watch);

impl Watchdog {
    fn new(engine: Engine) -> Self {
        let watch = Arc::new(Watch { state: Mutex::default(), changed: Condvar::new() });
        let shared = watch.clone();
        let spawned = thread::Builder::new().name("plugin-watchdog".into()).stack_size(128 << 10).spawn(move || {
            let mut state = shared.state.lock();
            while !state.stopped {
                state.wakes_at = state.deadline;
                match state.deadline {
                    None => shared.changed.wait(&mut state),
                    Some(at) if at <= Instant::now() => {
                        engine.increment_epoch();
                        state.deadline = None;
                    }
                    Some(at) => {
                        shared.changed.wait_until(&mut state, at);
                    }
                }
            }
        });
        if let Err(e) = spawned {
            tracing::error!("plugins cannot be interrupted: {e}");
        }
        Self(watch)
    }

    /// The guard must outlive the call; dropping it ends the surveillance.
    pub fn watch(&self, limit: Duration) -> Watched<'_> {
        let deadline = Instant::now() + limit;
        let mut state = self.0.state.lock();
        state.deadline = Some(deadline);
        if state.wakes_at.is_none_or(|at| at > deadline) {
            self.0.changed.notify_one();
        }
        Watched(&self.0)
    }
}

impl Drop for Watched<'_> {
    fn drop(&mut self) {
        self.0.state.lock().deadline = None;
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.0.state.lock().stopped = true;
        self.0.changed.notify_one();
    }
}
