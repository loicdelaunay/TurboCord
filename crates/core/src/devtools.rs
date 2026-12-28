//! What the developer mode looks at. Costs nothing while it is off.

use crate::{InstanceId, Key, state::State};
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use turbocord_client::{Counters, Inspector, Record};
use turbocord_model::Permissions;

const MAX_RECORDS: usize = 1000;
const MAX_BYTES: usize = 8 * 1024 * 1024;

/// A request or a gateway frame, without its secrets.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Goes up by one, to ask for what follows.
    pub number: u64,
    pub instance: InstanceId,
    pub record: Record,
}

impl Entry {
    fn size(&self) -> usize {
        let len = |text: &Option<String>| text.as_ref().map_or(0, String::len);
        size_of::<Self>()
            + match &self.record {
                Record::Rest { path, request, response, .. } => path.len() + len(request) + len(response),
                Record::Gateway { payload, .. } => len(payload),
            }
    }
}

#[derive(Default)]
struct Log {
    entries: VecDeque<Arc<Entry>>,
    bytes: usize,
    next: u64,
}

/// The network inspector.
#[derive(Default)]
pub struct DevTools {
    enabled: AtomicBool,
    log: Mutex<Log>,
}

impl DevTools {
    pub(crate) fn enable(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            // Gives the memory back too.
            let mut log = self.log.lock();
            *log = Log { next: log.next, ..Log::default() };
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Everything recorded from `number` on, oldest first. The last ones only:
    /// both the number of entries and their size are limited.
    pub fn since(&self, number: u64) -> Vec<Arc<Entry>> {
        let log = self.log.lock();
        log.entries.iter().filter(|e| e.number >= number).cloned().collect()
    }

    pub fn clear(&self) {
        let mut log = self.log.lock();
        log.entries.clear();
        log.bytes = 0;
    }

    fn push(&self, instance: InstanceId, record: Record) {
        let mut log = self.log.lock();
        let entry = Arc::new(Entry { number: log.next, instance, record });
        log.next += 1;
        log.bytes += entry.size();
        log.entries.push_back(entry);
        while log.entries.len() > MAX_RECORDS || log.bytes > MAX_BYTES {
            let Some(old) = log.entries.pop_front() else { break };
            log.bytes -= old.size();
        }
    }
}

/// The inspector of one instance.
pub(crate) struct Probe {
    pub tools: Arc<DevTools>,
    pub instance: InstanceId,
}

impl Inspector for Probe {
    fn record(&self, entry: Record) {
        self.tools.push(self.instance, entry);
    }
    fn enabled(&self) -> bool {
        self.tools.enabled()
    }
}

/// How much is held in memory, for the performance overlay.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Stats {
    pub instances: Vec<InstanceStats>,
    pub deleted_kept: usize,
    pub recent_messages: usize,
    pub inspector_entries: usize,
    pub inspector_bytes: usize,
}

#[derive(Clone, PartialEq, Debug)]
pub struct InstanceStats {
    pub id: InstanceId,
    pub guilds: usize,
    pub channels: usize,
    pub users: usize,
    pub members: usize,
    pub presences: usize,
    pub windows: usize,
    pub messages: usize,
    /// Latency and traffic of the gateway, `None` when not connected.
    pub network: Option<Counters>,
}

impl DevTools {
    pub(crate) fn stats(&self, state: &State, network: impl Fn(InstanceId) -> Option<Counters>) -> Stats {
        let log = self.log.lock();
        let instances = state.instances.iter().map(|i| InstanceStats {
            id: i.id(),
            guilds: i.guilds.len(),
            channels: i.homes.len() + i.private_channels.len(),
            users: i.users.len(),
            members: i.guilds.values().map(|g| g.members.len()).sum(),
            presences: i.presences.len(),
            windows: i.windows.len(),
            messages: i.windows.values().map(|w| w.len()).sum(),
            network: network(i.id()),
        });
        Stats {
            instances: instances.collect(),
            deleted_kept: state.ghosts(),
            recent_messages: state.recent_messages(),
            inspector_entries: log.entries.len(),
            inspector_bytes: log.bytes,
        }
    }
}

/// A message as this application holds it, in JSON.
pub fn message_json(state: &State, channel: Key, id: turbocord_model::Snowflake) -> Option<String> {
    serde_json::to_string_pretty(&state.message(channel, id)?.message).ok()
}

/// A channel or a thread, in JSON.
pub fn channel_json(state: &State, channel: Key) -> Option<String> {
    serde_json::to_string_pretty(state.channel(channel)?).ok()
}

/// The permissions someone ends up with in a channel, by name.
pub fn permission_names(state: &State, channel: Key, user: turbocord_model::Snowflake) -> Vec<&'static str> {
    let Some(instance) = state.instance(channel.instance) else { return Vec::new() };
    let held: Permissions = instance.permissions_of(channel.id, user);
    held.iter_names().map(|(name, _)| name).collect()
}
