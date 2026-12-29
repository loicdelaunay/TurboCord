//! The WebSocket side of one person in a call: what they still have to receive, and what they can
//! ask again after a cut.

use super::dave::Outgoing;
use crate::{
    error::Result,
    id::{hex, random},
};
use axum::extract::ws::Message;
use parking_lot::Mutex;
use std::{collections::VecDeque, net::IpAddr, sync::atomic::AtomicBool};
use tokio::sync::Notify;
use turbocord_model::{
    Secret, Snowflake,
    voice::{ServerMessage, close},
};
use turbocord_rtp::Ssrcs;

/// Past these, the oldest messages are dropped, and whoever had not received them starts over.
const MAX_KEPT: usize = 512;
const MAX_BYTES: usize = 1 << 20;

pub struct Session {
    pub user: Snowflake,
    /// The channel, which is also the encryption group.
    pub room: Snowflake,
    pub ssrcs: Ssrcs,
    /// Opens the WebSocket that replaces UDP, for this connection only.
    pub tunnel: Secret,
    pub wake: Notify,
    /// The way to seal packets was chosen: they are in the call.
    pub selected: AtomicBool,
    state: Mutex<State>,
}

struct State {
    /// Messages numbered so far. The number of a message is the end of this one, on 16 bits.
    count: u64,
    /// Of which received by the current connection.
    sent: u64,
    /// The last ones, not acknowledged yet.
    kept: VecDeque<Message>,
    bytes: usize,
    connected: bool,
    /// Counts connections, so that a replaced one can tell.
    epoch: u64,
    ending: Option<u16>,
    /// Of the client, without the end of an IPv6 address.
    address: IpAddr,
}

pub enum Next {
    Messages(Vec<Message>),
    Close(u16),
    /// Another connection took over.
    Replaced,
}

fn weight(message: &Message) -> usize {
    match message {
        Message::Text(t) => t.as_str().len(),
        Message::Binary(b) => b.len(),
        _ => 0,
    }
}

impl Session {
    pub fn new(user: Snowflake, room: Snowflake, ssrcs: Ssrcs, address: IpAddr) -> Self {
        let state = State {
            count: 0,
            sent: 0,
            kept: VecDeque::new(),
            bytes: 0,
            connected: true,
            epoch: 0,
            ending: None,
            address,
        };
        Self {
            user,
            room,
            ssrcs,
            tunnel: Secret::new(hex(&random::<32>())),
            wake: Notify::new(),
            selected: AtomicBool::new(false),
            state: Mutex::new(state),
        }
    }

    /// Adds a message to send, which takes the next number.
    pub fn push(&self, message: &Outgoing) -> Result<()> {
        let mut s = self.state.lock();
        s.count += 1;
        let number = s.count as u16;
        let message = match (message.binary(), message) {
            (Some(event), _) => Message::Binary(event.to_bytes(number).into()),
            (None, Outgoing::Json(message)) => Message::Text(message.to_json(Some(number))?.into()),
            (None, _) => return Ok(()),
        };
        s.bytes += weight(&message);
        s.kept.push_back(message);
        while s.kept.len() > MAX_KEPT || s.bytes > MAX_BYTES {
            let Some(dropped) = s.kept.pop_front() else { break };
            s.bytes -= weight(&dropped);
            if s.connected && s.sent < s.count - s.kept.len() as u64 {
                s.ending = Some(close::SESSION_INVALID);
            }
        }
        drop(s);
        self.wake.notify_one();
        Ok(())
    }

    pub fn say(&self, message: ServerMessage) -> Result<()> {
        self.push(&Outgoing::Json(message))
    }

    /// Up to `max` messages not yet sent on the connection `epoch`.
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
        let first = s.count - s.kept.len() as u64;
        let messages: Vec<_> = s.kept.iter().skip(s.sent.saturating_sub(first) as usize).take(max).cloned().collect();
        s.sent = s.sent.max(first) + messages.len() as u64;
        Next::Messages(messages)
    }

    /// How many messages before the end `number` is. -1 is what a client says before the first.
    fn behind(count: u64, number: i64) -> usize {
        usize::from((count as u16).wrapping_sub(number.max(0) as u16))
    }

    /// The client has everything up to `number`: no need to keep it.
    pub fn acknowledge(&self, number: i64) {
        let mut s = self.state.lock();
        let left = Self::behind(s.count, number);
        // Not what was never sent, whatever they say.
        if left > s.kept.len() || s.count - (left as u64) > s.sent {
            return;
        }
        while s.kept.len() > left {
            let Some(message) = s.kept.pop_front() else { break };
            s.bytes -= weight(&message);
        }
        if s.kept.is_empty() {
            s.kept.shrink_to(8);
        }
    }

    /// Hands the session to a new connection that saw everything up to `number`. Returns its
    /// epoch, or `None` if something is missing.
    pub fn attach(&self, number: i64, address: IpAddr) -> Option<u64> {
        let mut s = self.state.lock();
        let left = Self::behind(s.count, number);
        if s.ending.is_some() || left > s.kept.len() {
            return None;
        }
        s.sent = s.count - left as u64;
        s.epoch += 1;
        s.connected = true;
        s.address = address;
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

    /// Ends the connection with `code`. The first reason stays.
    pub fn end(&self, code: u16) {
        self.state.lock().ending.get_or_insert(code);
        self.wake.notify_one();
    }

    pub fn address(&self) -> IpAddr {
        self.state.lock().address
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_model::voice::Nothing;

    fn session() -> Session {
        Session::new(Snowflake(1), Snowflake(2), Ssrcs::new(8), [127, 0, 0, 1].into())
    }

    fn push(s: &Session, n: usize) {
        for _ in 0..n {
            s.say(ServerMessage::Resumed(Nothing)).unwrap();
        }
    }

    fn numbers(s: &Session, epoch: u64) -> Vec<u32> {
        let Next::Messages(all) = s.take(epoch, usize::MAX) else { panic!("not connected") };
        let number = |m: Message| ServerMessage::parse(m.to_text().unwrap()).unwrap().1.unwrap();
        all.into_iter().map(number).collect()
    }

    #[test]
    fn a_resume_gives_back_what_was_not_seen() {
        let (s, here) = (session(), [127, 0, 0, 1].into());
        push(&s, 3);
        assert_eq!(numbers(&s, 0), [1, 2, 3]);
        assert!(numbers(&s, 0).is_empty());
        assert!(s.detach(0) && s.abandoned(0));
        push(&s, 1);
        let epoch = s.attach(2, here).unwrap();
        assert_eq!(numbers(&s, epoch), [3, 4]);
        assert!(matches!(s.take(0, 1), Next::Replaced));
        // Nothing received yet, as clients say it.
        let epoch = s.attach(-1, here).unwrap();
        assert_eq!(numbers(&s, epoch), [1, 2, 3, 4]);
        assert_eq!(s.attach(5, here), None, "from the future");
        s.acknowledge(3);
        assert_eq!(s.attach(2, here), None, "said to be received");
        let epoch = s.attach(3, here).unwrap();
        assert_eq!(numbers(&s, epoch), [4]);
        s.acknowledge(9);
        s.end(close::DISCONNECTED);
        s.end(close::SERVER_CRASHED);
        assert!(matches!(s.take(epoch, 1), Next::Close(close::DISCONNECTED)));
        assert_eq!(s.attach(4, here), None);
    }

    #[test]
    fn numbers_start_again_after_65535() {
        let (s, here) = (session(), [127, 0, 0, 1].into());
        for i in 0..200 {
            push(&s, 400);
            let last = *numbers(&s, 0).last().unwrap();
            assert_eq!(last, (i + 1) * 400 % 65536);
            s.acknowledge(i64::from(last));
        }
        let last = 200 * 400 % 65536;
        push(&s, 2);
        let epoch = s.attach(last, here).unwrap();
        assert_eq!(numbers(&s, epoch), [last as u32 + 1, last as u32 + 2]);
    }

    #[test]
    fn whoever_does_not_listen_starts_over() {
        let s = session();
        push(&s, MAX_KEPT + 1);
        assert!(matches!(s.take(0, 1), Next::Close(close::SESSION_INVALID)));
        let s = session();
        push(&s, 1);
        numbers(&s, 0);
        s.detach(0);
        push(&s, MAX_KEPT);
        assert!(s.attach(1, [127, 0, 0, 1].into()).is_some());
        push(&s, 1);
        assert_eq!(s.attach(1, [127, 0, 0, 1].into()), None);
    }
}
