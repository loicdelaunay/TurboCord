//! One gateway session: what it still has to receive, and what a client that
//! lost its connection can ask again.

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::value::{RawValue, to_raw_value};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
use tokio::sync::Notify;
use turbocord_model::{Snowflake, gateway::close};

/// Past these, the oldest events are dropped. A client that had not received
/// them yet has to start a new session.
const MAX_EVENTS: usize = 1024;
const MAX_BYTES: usize = 2 << 20;

/// An event, serialized once for everyone who receives it.
pub struct Packet {
    pub name: &'static str,
    pub data: Box<RawValue>,
}

impl Packet {
    pub fn new(name: &'static str, data: &impl Serialize) -> serde_json::Result<Arc<Self>> {
        Ok(Arc::new(Self { name, data: to_raw_value(data)? }))
    }

    pub fn frame(&self, seq: u64) -> String {
        frame(self.name, seq, self.data.get())
    }
}

pub fn frame(name: &str, seq: u64, data: &str) -> String {
    format!(r#"{{"op":0,"s":{seq},"t":"{name}","d":{data}}}"#)
}

/// A slice of the member list a client is looking at.
#[derive(Clone)]
pub struct ListView {
    pub channel: Snowflake,
    pub ranges: Vec<[u32; 2]>,
    /// Hash of what was last sent, not to repeat it.
    pub sent: u64,
}

pub struct Session {
    pub id: String,
    pub user: Snowflake,
    /// The login this session was opened with.
    pub login: Snowflake,
    pub wake: Notify,
    state: Mutex<State>,
}

struct State {
    seq: u64,
    sent: u64,
    replay: VecDeque<(u64, Arc<Packet>)>,
    bytes: usize,
    connected: bool,
    /// Counts connections, so that a replaced one can tell.
    epoch: u64,
    ending: Option<u16>,
    lists: HashMap<Snowflake, Vec<ListView>>,
}

pub enum Next {
    Events(Vec<(u64, Arc<Packet>)>),
    Close(u16),
    /// Another connection took over this session.
    Replaced,
}

impl Session {
    /// `READY` is sent by the connection itself and counts as event 1.
    pub fn new(id: String, user: Snowflake, login: Snowflake) -> Self {
        let state = State {
            seq: 1,
            sent: 1,
            replay: VecDeque::new(),
            bytes: 0,
            connected: true,
            epoch: 0,
            ending: None,
            lists: HashMap::new(),
        };
        Self { id, user, login, wake: Notify::new(), state: Mutex::new(state) }
    }

    pub fn push(&self, packet: &Arc<Packet>) {
        let mut s = self.state.lock();
        s.seq += 1;
        let seq = s.seq;
        s.bytes += packet.data.get().len();
        s.replay.push_back((seq, packet.clone()));
        while s.replay.len() > MAX_EVENTS || s.bytes > MAX_BYTES && s.replay.len() > 1 {
            let Some((seq, p)) = s.replay.pop_front() else { break };
            s.bytes -= p.data.get().len();
            if seq > s.sent && s.connected {
                s.ending = Some(close::UNKNOWN_ERROR);
            }
        }
        drop(s);
        self.wake.notify_one();
    }

    /// Up to `max` events not yet sent on the connection `epoch`.
    pub fn take(&self, epoch: u64, max: usize) -> Next {
        let mut s = self.state.lock();
        if s.epoch != epoch {
            // This wake-up was meant for the newer connection.
            self.wake.notify_one();
            return Next::Replaced;
        }
        if let Some(code) = s.ending {
            return Next::Close(code);
        }
        let from = s.replay.partition_point(|(seq, _)| *seq <= s.sent);
        let events: Vec<_> = s.replay.iter().skip(from).take(max).cloned().collect();
        if let Some((seq, _)) = events.last() {
            s.sent = *seq;
        }
        Next::Events(events)
    }

    /// Hands the session to a new connection that saw everything up to `after`.
    /// Returns its epoch, or `None` if events are missing.
    pub fn attach(&self, after: u64) -> Option<u64> {
        let mut s = self.state.lock();
        let oldest = s.replay.front().map_or(s.seq + 1, |(seq, _)| *seq);
        if s.ending.is_some() || after > s.seq || after + 1 < oldest {
            return None;
        }
        s.sent = after;
        s.epoch += 1;
        s.connected = true;
        self.wake.notify_one();
        Some(s.epoch)
    }

    /// Returns whether `epoch` was still the current connection.
    pub fn detach(&self, epoch: u64) -> bool {
        let mut s = self.state.lock();
        let current = s.epoch == epoch;
        if current {
            s.connected = false;
        }
        current
    }

    pub fn abandoned(&self, epoch: u64) -> bool {
        let s = self.state.lock();
        s.epoch == epoch && !s.connected
    }

    pub fn seq(&self) -> u64 {
        self.state.lock().seq
    }

    /// Ends the connection with `code`; the session cannot be resumed.
    pub fn end(&self, code: u16) {
        self.state.lock().ending = Some(code);
        self.wake.notify_one();
    }

    pub fn watch(&self, guild: Snowflake, views: Vec<ListView>) {
        let mut s = self.state.lock();
        if views.is_empty() {
            s.lists.remove(&guild);
        } else if s.lists.len() < 200 || s.lists.contains_key(&guild) {
            s.lists.insert(guild, views);
        }
    }

    pub fn views(&self, guild: Snowflake) -> Vec<ListView> {
        self.state.lock().lists.get(&guild).cloned().unwrap_or_default()
    }

    /// Records what is about to be sent; false if the client already has it.
    pub fn list_changed(&self, guild: Snowflake, channel: Snowflake, hash: u64) -> bool {
        let mut s = self.state.lock();
        let view = s.lists.get_mut(&guild).and_then(|l| l.iter_mut().find(|v| v.channel == channel));
        view.is_some_and(|v| std::mem::replace(&mut v.sent, hash) != hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session::new("s".into(), Snowflake(1), Snowflake(2))
    }

    fn push(s: &Session, n: usize) {
        for _ in 0..n {
            s.push(&Packet::new("X", &0).unwrap());
        }
    }

    fn seqs(s: &Session, epoch: u64) -> Vec<u64> {
        let Next::Events(e) = s.take(epoch, usize::MAX) else { panic!("not connected") };
        e.into_iter().map(|(seq, _)| seq).collect()
    }

    #[test]
    fn resume_replays_only_what_was_missed() {
        let s = session();
        push(&s, 3);
        assert_eq!(seqs(&s, 0), [2, 3, 4]);
        assert!(s.detach(0));
        push(&s, 1);
        let epoch = s.attach(3).unwrap();
        assert_eq!(seqs(&s, epoch), [4, 5]);
        assert!(matches!(s.take(0, 1), Next::Replaced));
        assert!(s.attach(6).is_none(), "from the future");
    }

    #[test]
    fn a_slow_client_is_cut_and_a_late_one_cannot_resume() {
        let s = session();
        push(&s, MAX_EVENTS);
        assert!(matches!(s.take(0, 1), Next::Events(_)));
        push(&s, 2);
        assert!(matches!(s.take(0, 1), Next::Close(_)));

        let s = session();
        s.detach(0);
        push(&s, MAX_EVENTS + 1);
        assert!(s.attach(1).is_none());
        assert!(s.attach(2).is_some());
    }
}
