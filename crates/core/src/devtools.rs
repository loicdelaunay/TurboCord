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
use turbocord_model::{Overwrite, OverwriteKind, Permissions, Snowflake};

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
pub fn message_json(state: &State, channel: Key, id: Snowflake) -> Option<String> {
    serde_json::to_string_pretty(&state.message(channel, id)?.message).ok()
}

/// A channel or a thread, in JSON.
pub fn channel_json(state: &State, channel: Key) -> Option<String> {
    serde_json::to_string_pretty(state.channel(channel)?).ok()
}

/// A guild without its channels, members and emojis, in JSON: they have their own.
pub fn guild_json(state: &State, guild: Key) -> Option<String> {
    serde_json::to_string_pretty(&state.guild(guild)?.info).ok()
}

/// What decides about a permission in a channel.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Reason {
    Owner,
    /// By the name of the role giving it.
    Administrator(String),
    /// Given by roles of the guild, by name.
    Roles(Vec<String>),
    /// Decided for everyone in this channel.
    Everyone,
    /// Decided for these roles in this channel, by name.
    ChannelRoles(Vec<String>),
    /// Decided for this member in this channel.
    Member,
    /// The channel is a private conversation.
    Private,
    /// Taken away until the end of a timeout.
    Timeout,
    /// The rules were not accepted yet.
    Pending,
    /// Nothing gives it.
    Nowhere,
}

/// A permission, whether it is held, and why.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Explained {
    pub name: &'static str,
    pub held: bool,
    pub reason: Reason,
}

/// Every permission of someone in a channel, with what gives it or takes it
/// away. Follows the order in which servers decide.
pub fn explain_permissions(state: &State, channel: Key, user: Snowflake) -> Vec<Explained> {
    let Some(instance) = state.instance(channel.instance) else { return Vec::new() };
    let held = instance.permissions_of(channel.id, user);
    let all = Permissions::all();
    let every = |reason: Reason| -> Vec<Explained> {
        all.iter_names()
            .map(|(name, p)| {
                let held = held.contains(p);
                Explained { name, held, reason: if held { reason.clone() } else { Reason::Nowhere } }
            })
            .collect()
    };
    let Some(guild) = instance.guild_of(channel.id) else { return every(Reason::Private) };
    if guild.info.owner_id == Some(user) {
        return every(Reason::Owner);
    }
    let mine = guild.members.get(&user).map_or(&[][..], |m| &m.roles);
    let everyone = guild.info.id;
    let roles: Vec<_> = guild.info.roles.iter().filter(|r| r.id == everyone || mine.contains(&r.id)).collect();
    if let Some(admin) = roles.iter().find(|r| r.permissions.contains(Permissions::ADMINISTRATOR)) {
        return every(Reason::Administrator(admin.name.clone()));
    }
    let place = guild.threads.get(&channel.id).and_then(|t| t.parent_id).unwrap_or(channel.id);
    let overwrites = guild.channels.get(&place).map_or(&[][..], |c| &c.permission_overwrites);
    let role_name = |id: Snowflake| roles.iter().find(|r| r.id == id).map(|r| r.name.clone());
    let decided = |p: Permissions| {
        let touches = |o: &&Overwrite| o.allow.contains(p) || o.deny.contains(p);
        let of = |o: &&Overwrite| match o.kind {
            OverwriteKind::Member if o.id == user => Some(0),
            OverwriteKind::Role if o.id != everyone && mine.contains(&o.id) => Some(1),
            OverwriteKind::Role if o.id == everyone => Some(2),
            _ => None,
        };
        // The most precise one wins; among roles, one that allows does.
        match overwrites.iter().filter(touches).filter_map(|o| of(&o)).min() {
            Some(0) => Reason::Member,
            Some(1) => {
                let roles = || overwrites.iter().filter(touches).filter(|o| of(o) == Some(1));
                let allowed = roles().any(|o| o.allow.contains(p));
                let named = roles().filter(|o| o.allow.contains(p) == allowed).filter_map(|o| role_name(o.id));
                Reason::ChannelRoles(named.collect())
            }
            Some(_) => Reason::Everyone,
            None => {
                let giving: Vec<_> =
                    roles.iter().filter(|r| r.permissions.contains(p)).map(|r| r.name.clone()).collect();
                if giving.is_empty() { Reason::Nowhere } else { Reason::Roles(giving) }
            }
        }
    };
    let quiet = guild.members.get(&user).and_then(|m| m.communication_disabled_until.as_deref());
    let quiet = quiet.and_then(crate::clock::parse_iso).is_some_and(|until| until > crate::clock::now_ms());
    let pending = guild.is_pending(user);
    all.iter_names()
        .map(|(name, p)| {
            let held = held.contains(p);
            let spared = Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY;
            let taken = !held && !spared.contains(p);
            let reason = if taken && quiet {
                Reason::Timeout
            } else if taken && pending {
                Reason::Pending
            } else {
                decided(p)
            };
            Explained { name, held, reason }
        })
        .collect()
}
