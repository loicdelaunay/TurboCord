//! The thread that runs every plugin, one call at a time.

use crate::{
    engine::Runtime,
    event::{Action, DeleteDecision, Event, HttpReply, Message},
    files::{Fault, Storage},
    guest::{Guest, LogLevel, Plugin, PluginPre, wit},
    host::Shared,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    time::{Duration, Instant},
};
use turbocord_model::Key;
use wasmtime::Store;

const INIT_LIMIT: Duration = Duration::from_secs(1);
const CALL_LIMIT: Duration = Duration::from_millis(250);
/// Failures in a row.
const MAX_STRIKES: u32 = 3;
/// Failures in a minute, for those that succeed now and then.
const MAX_FAILURES: usize = 10;
/// Bytes copied from the plugin per call, whatever its data claims to hold.
const MAX_COPIED: usize = 2 << 20;

pub(crate) enum Job {
    Event(Event),
    Command {
        plugin: String,
        name: String,
        arguments: String,
        channel: Key,
        guild: Option<Key>,
    },
    Delete {
        message: Message,
        deleted_at: u64,
        verdict: Arc<Verdict>,
    },
    Http {
        plugin: String,
        request: u64,
        outcome: Result<HttpReply, String>,
    },
    /// Settings of one plugin, or the language for all of them.
    Settings(Option<String>),
    /// Make the plugin match its record: start it, stop it or change version.
    Apply(String),
    Barrier(SyncSender<()>),
    Stop,
}

/// Where the answer about a deleted message goes, unless it comes too late.
/// Whoever sets `claimed` first decides.
pub(crate) struct Verdict {
    pub claimed: AtomicBool,
    pub answer: SyncSender<DeleteDecision>,
}

struct Running {
    id: String,
    sha256: String,
    /// Events it receives, see `Permission::bit`.
    interest: u32,
    code: PluginPre<Guest>,
    store: Store<Guest>,
    plugin: Plugin,
    strikes: u32,
    /// When it failed lately.
    failures: VecDeque<Instant>,
    fault: Option<Fault>,
}

pub(crate) struct Worker {
    pub shared: Arc<Shared>,
    pub jobs: Sender<Job>,
    running: Vec<Running>,
}

impl Worker {
    pub fn new(shared: Arc<Shared>, jobs: Sender<Job>) -> Self {
        Self { shared, jobs, running: Vec::new() }
    }

    pub fn run(mut self, queue: Receiver<Job>) {
        loop {
            // Without anything due, the thread sleeps until the next job.
            let next = self.running.iter().flat_map(|r| [r.store.data().timer, r.store.data().storage.write_at()]);
            let job = match next.flatten().min() {
                None => queue.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => queue.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            match job {
                Ok(Job::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(job) => self.handle(job),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.run_due();
            self.remove_faulty();
        }
        for running in &mut self.running {
            running.store.data_mut().storage.flush();
        }
    }

    fn handle(&mut self, job: Job) {
        match job {
            Job::Event(event) => {
                self.shared.pending.fetch_sub(1, Ordering::Relaxed);
                let bit = event.permission().bit();
                let deleted = if let Event::MessageDelete { message, .. } = &event { Some(*message) } else { None };
                self.broadcast(bit, &event.into());
                if let Some(message) = deleted {
                    self.shared.outputs.write().discard(message);
                }
            }
            Job::Command { plugin, name, arguments, channel, guild } => {
                if let Some(i) = self.find(&plugin) {
                    let activation = self.running[i].store.data_mut().activate(channel);
                    let (channel, guild) = (channel.into(), guild.map(Into::into));
                    let command = wit::Command { name, arguments, channel, guild, activation };
                    self.send(i, &wit::Event::Command(command));
                }
            }
            Job::Delete { message, deleted_at, verdict } => self.decide(message, deleted_at, &verdict),
            Job::Http { plugin, request, outcome } => {
                let Some(i) = self.find(&plugin) else { return };
                let guest = self.running[i].store.data_mut();
                if !guest.abandoned.remove(&request) && guest.requests.remove(&request) {
                    let outcome = outcome.map(|r| wit::HttpReply { status: r.status, body: r.body });
                    self.send(i, &wit::Event::HttpResponse(wit::HttpResponse { request, outcome }));
                }
            }
            Job::Settings(Some(plugin)) => {
                self.shared.save(&plugin);
                if let Some(i) = self.find(&plugin) {
                    self.send(i, &wit::Event::SettingsChanged);
                }
            }
            Job::Settings(None) => self.broadcast(u32::MAX, &wit::Event::SettingsChanged),
            Job::Apply(plugin) => self.apply(&plugin),
            Job::Barrier(done) => {
                self.remove_faulty();
                let _ = done.send(());
            }
            Job::Stop => {}
        }
    }

    fn find(&self, plugin: &str) -> Option<usize> {
        self.running.iter().position(|r| r.id == plugin && r.fault.is_none())
    }

    fn broadcast(&mut self, interest: u32, event: &wit::Event) {
        for i in 0..self.running.len() {
            if self.running[i].interest & interest != 0 || interest == u32::MAX {
                self.send(i, event);
            }
        }
    }

    fn send(&mut self, i: usize, event: &wit::Event) {
        self.call(i, |plugin, store| plugin.call_on_event(store, event));
        self.deliver(i);
    }

    fn run_due(&mut self) {
        let now = Instant::now();
        for i in 0..self.running.len() {
            let guest = self.running[i].store.data_mut();
            if guest.storage.write_at().is_some_and(|at| at <= now) {
                guest.storage.flush();
            }
            if guest.timer.is_some_and(|at| at <= now) {
                guest.timer = None;
                self.send(i, &wit::Event::Timer);
            }
        }
    }

    fn decide(&mut self, message: Message, deleted_at: u64, verdict: &Verdict) {
        let (id, channel) = (message.id, message.channel);
        let deletion = wit::Deletion { message: message.into(), deleted_at };
        let mut kept = None;
        for i in 0..self.running.len() {
            if verdict.claimed.load(Ordering::SeqCst) {
                break;
            }
            if self.running[i].interest & crate::Permission::MessagesDeleted.bit() == 0 {
                continue;
            }
            let decision = self.call(i, |plugin, store| plugin.call_on_delete(store, &deletion));
            if let Some(wit::DeleteDecision::Keep(decoration)) = decision {
                kept = Some((i, decoration));
                break;
            }
        }
        let mut outputs = self.shared.outputs.write();
        if verdict.claimed.swap(true, Ordering::SeqCst) {
            // The application gave up waiting and removed the message.
            self.shared.late.store(false, Ordering::SeqCst);
            outputs.discard(id);
        } else {
            let stored = kept.is_some_and(|(i, decoration)| {
                outputs.keep(&self.running[i].id, id, channel, decoration.into()).is_ok()
            });
            if !stored {
                outputs.discard(id);
            }
            let _ = verdict.answer.send(if stored { DeleteDecision::Keep } else { DeleteDecision::Remove });
        }
        drop(outputs);
        for i in 0..self.running.len() {
            self.deliver(i);
        }
    }

    /// Runs plugin code within its limits. `None` when it failed.
    fn call<R>(&mut self, i: usize, code: impl FnOnce(&Plugin, &mut Store<Guest>) -> wasmtime::Result<R>) -> Option<R> {
        let runtime = self.shared.runtime().ok()?;
        let running = &mut self.running[i];
        if running.fault.is_some() {
            return None;
        }
        let started = Instant::now();
        let result = limited(&runtime, &mut running.store, CALL_LIMIT, |store| code(&running.plugin, store));
        let elapsed = started.elapsed();
        self.shared.record_call(&running.id, elapsed, running.store.data().memory, result.is_err());
        match result {
            Ok(value) => {
                running.strikes = 0;
                Some(value)
            }
            Err(error) => {
                self.recover(i, &runtime, error);
                None
            }
        }
    }

    /// A trap leaves the memory of the plugin in an unknown state: start over,
    /// or give up after several failures.
    fn recover(&mut self, i: usize, runtime: &Runtime, mut error: wasmtime::Error) {
        loop {
            let running = &mut self.running[i];
            let reason = error.root_cause().to_string();
            running.strikes += 1;
            running.failures.retain(|at| at.elapsed() < Duration::from_secs(60));
            running.failures.push_back(Instant::now());
            let often = running.failures.len() >= MAX_FAILURES;
            let (strikes, id) = (running.strikes, running.id.clone());
            running.store.data_mut().log_line(LogLevel::Error, format!("failure {strikes}/{MAX_STRIKES}: {reason}"));
            tracing::warn!(plugin = id, strikes, "plugin failure: {reason}");
            self.deliver(i);
            self.clear_outputs(&id);
            let running = &mut self.running[i];
            if strikes >= MAX_STRIKES || often {
                running.fault = Some(Fault::Crashed(reason));
                return;
            }
            let guest = running.store.data_mut().successor();
            match start(runtime, &running.code, guest) {
                (store, Ok(plugin)) => {
                    (running.store, running.plugin) = (store, plugin);
                    self.deliver(i);
                    return;
                }
                (store, Err(e)) => (running.store, error) = (store, e),
            }
        }
    }

    /// Tells the application what the plugin asked during the call.
    fn deliver(&mut self, i: usize) {
        let running = &mut self.running[i];
        let guest = running.store.data_mut();
        let changed: Vec<_> = guest.changed.drain().collect();
        let actions = std::mem::take(&mut guest.actions);
        let logged = std::mem::take(&mut guest.logged);
        let services = &self.shared.services;
        if !changed.is_empty() {
            services.act(&running.id, Action::Decorated(changed));
        }
        for action in actions {
            services.act(&running.id, action);
        }
        if logged {
            services.act(&running.id, Action::Logged);
        }
    }

    fn clear_outputs(&self, plugin: &str) {
        let (targets, kept) = self.shared.outputs.write().clear(plugin);
        if !targets.is_empty() {
            self.shared.services.act(plugin, Action::Decorated(targets));
        }
        for (message, channel) in kept {
            self.shared.services.act(plugin, Action::ForgetMessage { message, channel });
        }
    }

    fn apply(&mut self, plugin: &str) {
        self.shared.save(plugin);
        let wanted = self.shared.wanted(plugin);
        if let Some(i) = self.running.iter().position(|r| r.id == plugin) {
            if wanted.as_ref().is_some_and(|(_, sha256)| *sha256 == self.running[i].sha256) {
                return;
            }
            let mut former = self.running.remove(i);
            former.store.data_mut().storage.flush();
            self.clear_outputs(plugin);
        }
        if let Some((manifest, sha256)) = wanted {
            if let Err(reason) = self.start(plugin, manifest, sha256) {
                self.shared.stop(plugin, Fault::Load(reason));
            }
        } else if !self.shared.is_installed(plugin) {
            // Only now is nothing left to write there.
            let _ = std::fs::remove_dir_all(self.shared.dir.join(plugin));
        }
        self.update_interest();
        self.shared.services.act(plugin, Action::Status);
    }

    fn start(&mut self, id: &str, manifest: Arc<crate::Manifest>, sha256: String) -> Result<(), String> {
        let runtime = self.shared.runtime()?;
        let dir = self.shared.dir.join(id);
        let component = runtime.component(&dir, &sha256, &self.shared.compiler)?;
        let text = |e: wasmtime::Error| format!("{e:#}");
        let code = PluginPre::new(runtime.linker.instantiate_pre(&component).map_err(text)?).map_err(text)?;
        let interest = manifest.permissions.iter().fold(0, |mask, p| mask | p.bit());
        let guest = Guest::new(id.into(), manifest, Storage::new(&dir), self.shared.clone(), self.jobs.clone());
        let (store, plugin) = start(&runtime, &code, guest);
        let plugin = plugin.map_err(|e| e.root_cause().to_string())?;
        let failures = VecDeque::new();
        let id = id.into();
        self.running.push(Running { id, sha256, interest, code, store, plugin, strikes: 0, failures, fault: None });
        self.deliver(self.running.len() - 1);
        Ok(())
    }

    fn remove_faulty(&mut self) {
        while let Some(i) = self.running.iter().position(|r| r.fault.is_some()) {
            let mut former = self.running.remove(i);
            former.store.data_mut().storage.flush();
            if let Some(fault) = former.fault {
                self.shared.stop(&former.id, fault);
            }
            self.update_interest();
            self.shared.services.act(&former.id, Action::Status);
        }
    }

    fn update_interest(&self) {
        let interest = self.running.iter().fold(0, |mask, r| mask | r.interest);
        self.shared.interest.store(interest, Ordering::Relaxed);
    }
}

fn start(runtime: &Runtime, code: &PluginPre<Guest>, guest: Guest) -> (Store<Guest>, wasmtime::Result<Plugin>) {
    let mut store = Store::new(&runtime.engine, guest);
    store.limiter(|guest| guest);
    store.set_hostcall_fuel(MAX_COPIED);
    let plugin = limited(runtime, &mut store, INIT_LIMIT, |store| {
        let plugin = code.instantiate(&mut *store)?;
        plugin.call_init(store)?;
        Ok(plugin)
    });
    (store, plugin)
}

fn limited<R>(
    runtime: &Runtime,
    store: &mut Store<Guest>,
    limit: Duration,
    code: impl FnOnce(&mut Store<Guest>) -> wasmtime::Result<R>,
) -> wasmtime::Result<R> {
    store.set_epoch_deadline(1);
    let _watched = runtime.watchdog.watch(limit);
    code(store)
}
