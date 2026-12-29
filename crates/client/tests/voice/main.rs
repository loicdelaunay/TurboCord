//! Calls between real connections, through a server that runs here. Nothing leaves this computer.

#[path = "../common/mod.rs"]
mod common;
mod mls;
mod server;

use common::Records;
use parking_lot::Mutex;
use serde_json::json;
use server::{CHANNEL, GUILD, Network, Server};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::mpsc,
    time::{Instant, MissedTickBehavior, sleep, timeout},
};
use tokio_tungstenite::tungstenite::Message;
use turbocord_client::{Endpoints, Record, voice::*};
use turbocord_model::{Secret, Snowflake};
use turbocord_rtp::{Header, OPUS, Packet, SILENCE};

/// What came out of a connection.
#[derive(Default)]
struct Ear(Mutex<Vec<Heard>>);

/// Who, the number of the packet, its timestamp and what it held.
type Heard = (u64, u16, u32, Vec<u8>);

impl Receive for Ear {
    fn sound(&self, frame: SoundFrame<'_>) {
        self.0.lock().push((frame.user.0, frame.sequence, frame.timestamp, frame.data.to_vec()));
    }
}

/// Someone in the call, and all they were told.
struct Client {
    user: u64,
    handle: VoiceHandle,
    events: mpsc::Receiver<VoiceEvent>,
    ear: Arc<Ear>,
    status: Option<Status>,
    history: Vec<Status>,
    people: BTreeMap<u64, PersonState>,
    speaking: HashSet<u64>,
    /// The last ones announced by anybody.
    flags: SpeakingFlags,
    code: Option<String>,
    closed: Option<Reason>,
    /// Numbers their frames, whatever the test.
    said: u32,
}

/// Of a frame, in 1/48000 of a second: tests talk four times faster than people.
const LENGTH: u32 = 240;
const CONNECTED: Status = Status::Connected { encrypted: true, route: Route::Udp };

fn access(server: &Server, user: u64) -> Access {
    Access {
        user: Snowflake(user),
        session: Secret::new(format!("hush-session-{user}")),
        token: Secret::new(format!("hush-token-{user}")),
        endpoint: server.endpoint(),
    }
}

fn target(server: &Server, user: u64) -> Target {
    Target::guild(Snowflake(GUILD), Snowflake(CHANNEL), access(server, user))
}

/// Which frame it is can be told from what it holds.
fn frame(user: u64, number: u32) -> Vec<u8> {
    let mut frame = format!("{user}:{number}:").into_bytes();
    frame.resize(60 + number as usize % 90, user as u8);
    frame
}

impl Client {
    fn new(endpoints: &Endpoints, target: Target, change: impl FnOnce(&mut Options)) -> Self {
        let ear = Arc::<Ear>::default();
        let mut options = Options::new(ear.clone());
        change(&mut options);
        let user = target.access.user.0;
        let (handle, events) = connect(&Handle::current(), endpoints, target, options);
        handle.sender().speaking(SpeakingFlags::MICROPHONE);
        Self {
            user,
            handle,
            events,
            ear,
            status: None,
            history: vec![],
            people: BTreeMap::new(),
            speaking: HashSet::new(),
            flags: SpeakingFlags::empty(),
            code: None,
            closed: None,
            said: 0,
        }
    }

    fn join(server: &Server, user: u64) -> Self {
        Self::new(&server.endpoints(), target(server, user), |_| {})
    }

    fn note(&mut self, event: VoiceEvent) {
        assert_eq!(self.closed, None, "an event after the last one");
        match event {
            VoiceEvent::Status(status) => {
                self.status = Some(status);
                self.history.push(status);
            }
            VoiceEvent::People(people) => self.people = people.iter().map(|p| (p.user.0, p.state)).collect(),
            VoiceEvent::Speaking { user, flags } => {
                self.speaking.insert(user.0);
                self.flags = flags;
            }
            VoiceEvent::Code(code) => self.code = code,
            VoiceEvent::Closed(reason) => self.closed = Some(reason),
            VoiceEvent::Wanted(_) | VoiceEvent::Bitrate(_) => {}
            event => panic!("{event:?}"),
        }
    }

    async fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            match tokio::time::timeout_at(end, self.events.recv()).await {
                Ok(Some(event)) => self.note(event),
                Ok(None) => panic!("{}: over before {what}, {:?}", self.user, self.closed),
                Err(_) => {
                    let (status, people) = (self.status, &self.people);
                    panic!("{}: never {what}, {status:?} {people:?} {:?}", self.user, self.speaking);
                }
            }
        }
    }

    fn catch_up(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.note(event);
        }
    }

    fn hears(&self, users: &[u64]) -> bool {
        let ready = |u: &u64| self.people.get(u) == Some(&PersonState::Ready) && self.speaking.contains(u);
        self.status == Some(CONNECTED) && self.people.len() == users.len() && users.iter().all(ready)
    }

    async fn over(mut self) -> Reason {
        self.until("over", |c| c.closed.is_some()).await;
        self.closed.unwrap()
    }

    fn say(&mut self) {
        self.said += 1;
        self.handle.sender().sound(self.said * LENGTH, &frame(self.user, self.said));
    }

    /// Takes what was heard of someone, checked, as numbers of frames.
    fn heard(&self, user: u64) -> Vec<u32> {
        let mut all = self.ear.0.lock();
        let theirs: Vec<_> = all.extract_if(.., |f| f.0 == user).collect();
        let number = |f: &Heard| {
            assert_eq!(f.3, frame(user, f.2 / LENGTH), "not what was said");
            f.2 / LENGTH
        };
        theirs.iter().map(number).collect()
    }
}

async fn wait_for(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "never {what}");
        sleep(Duration::from_millis(10)).await;
    }
}

/// Waits for everybody to hear everybody.
async fn settle(clients: &mut [&mut Client]) {
    let users: Vec<u64> = clients.iter().map(|c| c.user).collect();
    for client in &mut *clients {
        let others: Vec<u64> = users.iter().copied().filter(|u| *u != client.user).collect();
        client.until("together", |c| c.hears(&others) && c.code.is_some()).await;
    }
    // Each one learns of a change in its own time.
    let end = Instant::now() + Duration::from_secs(10);
    while clients.iter().any(|c| c.code != clients[0].code) && Instant::now() < end {
        sleep(Duration::from_millis(10)).await;
        clients.iter_mut().for_each(|c| c.catch_up());
    }
    let code = clients[0].code.clone().unwrap();
    assert!(code.len() == 30 && code.bytes().all(|b| b.is_ascii_digit()), "{code}");
    assert!(clients.iter().all(|c| c.code.as_ref() == Some(&code)), "not the same code");
}

/// Everybody talks, faster than for real.
async fn talk(clients: &mut [&mut Client], frames: u32) {
    let mut tick = tokio::time::interval(Duration::from_millis(5));
    // On a busy machine, not all that is late at once: it would not fit in the queue.
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    for _ in 0..frames {
        tick.tick().await;
        clients.iter_mut().for_each(|c| c.say());
    }
    sleep(Duration::from_millis(100)).await;
    clients.iter_mut().for_each(|c| c.catch_up());
}

/// Everybody talks, and is heard whole and in order.
async fn all_heard(clients: &mut [&mut Client], frames: u32) {
    for client in &*clients {
        client.ear.0.lock().clear();
    }
    let first: Vec<u32> = clients.iter().map(|c| c.said + 1).collect();
    talk(clients, frames).await;
    let expected = frames as usize * (clients.len() - 1);
    let end = Instant::now() + Duration::from_secs(5);
    while clients.iter().any(|c| c.ear.0.lock().len() < expected) && Instant::now() < end {
        sleep(Duration::from_millis(10)).await;
    }
    for listener in &*clients {
        for (speaker, first) in clients.iter().zip(&first).filter(|(s, _)| s.user != listener.user) {
            let heard = listener.heard(speaker.user);
            let expected: Vec<u32> = (*first..first + frames).collect();
            assert_eq!(heard, expected, "{} hears {}", listener.user, speaker.user);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn everybody_hears_every_frame() {
    let server = Server::new().await;
    let mut a = Client::join(&server, 101);
    a.until("connected", |c| c.status == Some(CONNECTED)).await;
    // Alone, nothing leaves.
    talk(&mut [&mut a], 20).await;
    assert_eq!((server.room.lock().sound.get(&101), a.handle.measures().packets_sent), (None, 0));
    assert_eq!((a.code.clone(), a.people.len()), (None, 0));

    // The other way of sealing.
    server.set(|k| k.ready = json!({ "modes": ["xsalsa20_poly1305", "aead_xchacha20_poly1305_rtpsize"] }));
    let mut b = Client::join(&server, 102);
    settle(&mut [&mut a, &mut b]).await;
    all_heard(&mut [&mut a, &mut b], 200).await;
    let two = a.code.clone();
    assert_eq!(a.flags, SpeakingFlags::MICROPHONE);

    server.set(|k| k.ready = json!({ "turbocord": null }));
    let mut c = Client::join(&server, 103);
    settle(&mut [&mut a, &mut b, &mut c]).await;
    assert_ne!(a.code, two, "the code changes with who is there");
    all_heard(&mut [&mut a, &mut b, &mut c], 200).await;
    a.handle.sender().speaking(SpeakingFlags::MICROPHONE | SpeakingFlags::PRIORITY);
    c.until("priority", |c| c.flags.contains(SpeakingFlags::PRIORITY)).await;
    // Silence goes through as it is.
    c.handle.sender().sound(7, &SILENCE);
    sleep(Duration::from_millis(50)).await;
    assert_eq!(a.ear.0.lock().pop().unwrap().3, SILENCE);

    let measures = a.handle.measures();
    assert_eq!((measures.packets_lost, measures.unreadable), (0, 0));
    assert_eq!((measures.packets_sent, measures.packets_received), (400, 601));
    assert!(measures.latency.is_some() && measures.jitter.is_some() && measures.bytes_received > 40_000);

    // Leaving: the server is told, and the others go on with other keys.
    drop(b.handle);
    b.events.close();
    let three = a.code.clone();
    for client in [&mut a, &mut c] {
        client.speaking.remove(&102);
        client.until("two again", |c| c.people.len() == 1 && c.code != three).await;
    }
    settle(&mut [&mut a, &mut c]).await;
    all_heard(&mut [&mut a, &mut c], 50).await;
    let room = server.room.lock();
    assert_eq!((room.early, room.refused), (0, 0));
    assert_eq!(room.closed, [(102, Some(1000))]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bad_network_costs_what_it_loses_and_no_more() {
    let server = Server::new().await;
    server.set(|k| k.network = Network::bad(5, (0, 40)));
    let (mut a, mut b) = (Client::join(&server, 101), Client::join(&server, 102));
    settle(&mut [&mut a, &mut b]).await;
    talk(&mut [&mut a, &mut b], 600).await;
    for (listener, speaker) in [(&a, &b), (&b, &a)] {
        let heard = listener.heard(speaker.user);
        let mut sorted = heard.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), heard.len(), "a frame came twice");
        assert_ne!(sorted, heard, "nothing was out of order");
        // Two crossings at 5 %.
        assert!((500..590).contains(&heard.len()), "{}", heard.len());
        let measures = listener.handle.measures();
        assert_eq!(measures.unreadable, 0, "late is not unreadable");
        // But for those lost at both ends, which nobody can count.
        let lost = 600 - heard.len() as u64;
        assert!((lost.saturating_sub(5)..=lost).contains(&measures.packets_lost), "{measures:?} for {lost}");
        let jitter = measures.jitter.unwrap();
        assert!((Duration::from_millis(3)..Duration::from_millis(60)).contains(&jitter), "{jitter:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_is_resumed_without_silence() {
    let server = Server::new().await;
    let mut clients = [101, 102, 103].map(|u| Client::join(&server, u));
    let [a, b, c] = &mut clients;
    settle(&mut [a, b, c]).await;
    let code = a.code.clone();

    // The connection stops, and someone leaves while it is down.
    server.set(|k| k.refusing = true);
    server.cut(101);
    a.until("reconnecting", |c| c.status == Some(Status::Reconnecting)).await;
    all_heard(&mut [a, b], 100).await;
    server.set(|k| k.refusing = false);
    a.until("back", |c| c.status == Some(CONNECTED)).await;
    settle(&mut [a, b, c]).await;
    all_heard(&mut [a, b, c], 100).await;
    assert_eq!(a.code, code, "nobody came or left");
    {
        let room = server.room.lock();
        assert_eq!((room.count(101, 0), room.count(101, 1), room.count(101, 7)), (1, 1, 1));
        // Said again, since it may have been lost.
        assert_eq!(room.count(101, 5), 2);
    }

    // What happened meanwhile is learnt on return.
    server.set(|k| k.refusing = true);
    server.cut(101);
    a.until("reconnecting", |c| c.status == Some(Status::Reconnecting)).await;
    let mut d = Client::join(&server, 104);
    sleep(Duration::from_millis(300)).await;
    server.set(|k| k.refusing = false);
    let [a, b, c] = &mut clients;
    settle(&mut [a, b, c, &mut d]).await;
    all_heard(&mut [a, b, c, &mut d], 100).await;

    // The codes that ask for it.
    for code in [4000, 4015, 1001] {
        server.close(102, code);
        b.until("reconnecting", |c| c.status == Some(Status::Reconnecting)).await;
        b.until("back", |c| c.status == Some(CONNECTED)).await;
    }
    all_heard(&mut [a, b, c, &mut d], 20).await;
    assert_eq!(server.room.lock().count(102, 7), 3);
    assert_eq!(a.handle.measures().unreadable, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_close_code_has_its_consequence() {
    let server = Server::new().await;
    for (user, (code, reason)) in [
        (4004, Reason::Refused(4004)),
        (4006, Reason::SessionLost),
        (4009, Reason::SessionLost),
        (4011, Reason::Refused(4011)),
        (4014, Reason::Disconnected),
        (4016, Reason::Refused(4016)),
        (4017, Reason::Refused(4017)),
        (4021, Reason::Refused(4021)),
        (4022, Reason::Ended),
    ]
    .into_iter()
    .enumerate()
    {
        let user = 200 + user as u64;
        let mut client = Client::join(&server, user);
        client.until("connected", |c| c.status == Some(CONNECTED)).await;
        server.close(user, code);
        assert_eq!(client.over().await, reason, "{code}");
    }
    // Nobody insisted.
    assert_eq!(server.room.lock().connections, 9);
}

/// `VOICE_SERVER_UPDATE` with a null endpoint, then a move: for the application, a connection is
/// dropped and another one made.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_survives_its_server() {
    let (first, second) = (Server::new().await, Server::new().await);
    let (mut a, mut b) = (Client::join(&first, 101), Client::join(&first, 102));
    settle(&mut [&mut a, &mut b]).await;
    all_heard(&mut [&mut a, &mut b], 50).await;
    let sender = a.handle.sender();
    drop((a, b));
    // What still talks into the old one is not heard anywhere, and keeps nothing alive.
    sender.sound(1, &frame(101, 1));

    let (mut a, mut b) = (Client::join(&second, 101), Client::join(&second, 102));
    settle(&mut [&mut a, &mut b]).await;
    sender.sound(1, &frame(101, 1));
    all_heard(&mut [&mut a, &mut b], 50).await;
    let closed: HashSet<_> = first.room.lock().closed.iter().copied().collect();
    assert_eq!(closed, HashSet::from([(101, Some(1000)), (102, Some(1000))]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_commit_is_repaired() {
    let server = Server::new().await;
    let mut clients = [101, 102, 103].map(|u| Client::join(&server, u));
    let [a, b, c] = &mut clients;
    settle(&mut [a, b, c]).await;
    let before = server.room.lock().received.len();

    // One of three cannot use it: taken out, and added again.
    server.set(|k| k.damaged = HashSet::from([102]));
    let mut d = Client::join(&server, 104);
    b.until("alone in its group", |c| c.people.get(&104) == Some(&PersonState::Arriving)).await;
    sleep(Duration::from_millis(500)).await;
    settle(&mut [a, b, c, &mut d]).await;
    all_heard(&mut [a, b, c, &mut d], 50).await;
    {
        let room = server.room.lock();
        let ops: Vec<u8> = room.received[before..].iter().filter(|r| r.0 == 102).map(|r| r.1).collect();
        let at = ops.iter().position(|op| *op == 31).expect("a report");
        assert_eq!(ops[at + 1], 26, "with another package at once: {ops:?}");
        assert_eq!(room.count(102, 24), 0);
    }

    // Nobody can: a new group for all.
    server.set(|k| k.damaged = HashSet::from([101, 102, 103, 104]));
    drop(d);
    sleep(Duration::from_millis(500)).await;
    for client in [&mut *a, &mut *b, &mut *c] {
        client.speaking.remove(&104);
    }
    settle(&mut [a, b, c]).await;
    all_heard(&mut [a, b, c], 50).await;
    let room = server.room.lock();
    assert!([101, 102, 103].iter().all(|u| room.count(*u, 31) >= 1), "{:?}", room.received);
    assert_eq!((room.early, room.refused), (0, 0));
}

/// A server that says someone left, and lets them listen.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whoever_holds_the_key_is_shown() {
    let server = Server::new().await;
    let (mut a, mut b) = (Client::join(&server, 101), Client::join(&server, 102));
    settle(&mut [&mut a, &mut b]).await;
    server.say(101, 13, json!({ "user_id": "102" }));
    sleep(Duration::from_millis(100)).await;
    // The group still takes others in, for everybody not to be cut off by a departure under way.
    let mut c = Client::join(&server, 103);
    settle(&mut [&mut b, &mut a, &mut c]).await;
    talk(&mut [&mut a, &mut b, &mut c], 20).await;
    assert_eq!(a.people, BTreeMap::from([(102, PersonState::Ready), (103, PersonState::Ready)]));
    // But nothing that comes from them is played.
    assert_eq!((a.heard(102).len(), a.heard(103).len()), (0, 20));
    assert_eq!(server.room.lock().count(101, 31), 0);
    // Someone never announced is not let in.
    server.set(|k| k.silent = HashSet::from([11]));
    let d = Client::join(&server, 104);
    wait_for("a package", || server.room.lock().count(104, 26) == 1).await;
    sleep(Duration::from_millis(300)).await;
    a.catch_up();
    assert!(!a.people.contains_key(&104));
    all_heard(&mut [&mut c, &mut b], 20).await;
    // The packets reach them, not what is inside.
    assert_eq!((d.handle.measures().unreadable, d.ear.0.lock().len()), (40, 0));
}

/// Someone leaves before anybody could add them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_arrival_can_be_withdrawn() {
    let server = Server::new().await;
    let (mut a, mut b) = (Client::join(&server, 101), Client::join(&server, 102));
    settle(&mut [&mut a, &mut b]).await;
    // Commits are lost, for the proposals to stay open.
    server.set(|k| k.silent = HashSet::from([28]));
    let c = Client::join(&server, 103);
    let commits = || {
        let room = server.room.lock();
        room.count(101, 28) + room.count(102, 28)
    };
    wait_for("four commits", || commits() >= 4).await;
    server.set(|k| k.silent.clear());
    drop(c);
    a.until("without them", |c| c.people.len() == 1).await;
    all_heard(&mut [&mut a, &mut b], 20).await;
    let mut d = Client::join(&server, 104);
    settle(&mut [&mut a, &mut b, &mut d]).await;
    all_heard(&mut [&mut a, &mut b, &mut d], 20).await;
    assert_eq!([101, 102, 104].map(|u| server.room.lock().count(u, 31)), [0; 3]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_that_does_not_come_is_an_error() {
    // The key of the transport.
    for describe in [
        json!({ "secret_key": null }),
        json!({ "secret_key": [1, 2, 3] }),
        json!({ "secret_key": "x" }),
        json!({ "mode": "aead_xchacha20_poly1305_rtpsize" }),
        json!({ "dave_protocol_version": 2 }),
    ] {
        let server = Server::new().await;
        server.set(|k| k.describe = describe.clone());
        assert_eq!(Client::join(&server, 101).over().await, Reason::Incompatible, "{describe}");
    }

    // Without end-to-end encryption, at once or later.
    let server = Server::new().await;
    server.set(|k| k.describe = json!({ "dave_protocol_version": 0 }));
    assert_eq!(Client::join(&server, 101).over().await, Reason::Unencrypted);
    server.set(|k| k.describe = json!({}));
    for (user, op) in [(102, 21), (103, 24)] {
        let mut client = Client::join(&server, user);
        client.until("connected", |c| c.status == Some(CONNECTED)).await;
        server.say(user, op, json!({ "protocol_version": 0, "epoch": 1, "transition_id": 5 }));
        assert_eq!(client.over().await, Reason::Unencrypted);
    }

    // The key of the others: whoever has none is shown, and nothing is sent to them.
    let server = Server::new().await;
    server.set(|k| k.silent = HashSet::from([22]));
    let (mut a, mut b) = (Client::join(&server, 101), Client::join(&server, 102));
    a.until("arriving", |c| c.people.get(&102) == Some(&PersonState::Arriving)).await;
    a.until("a problem", |c| c.people.get(&102) == Some(&PersonState::Unreadable)).await;
    talk(&mut [&mut a, &mut b], 20).await;
    assert!(server.room.lock().sound.is_empty());
    assert_eq!((a.code.clone(), a.handle.measures().packets_sent), (None, 0));
    // The key comes in the end.
    server.set(|k| k.silent.clear());
    server.renew();
    settle(&mut [&mut a, &mut b]).await;
    all_heard(&mut [&mut a, &mut b], 20).await;
}

/// What lets the others add someone was lost on the way.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_package_is_sent_again() {
    let server = Server::new().await;
    server.set(|k| k.silent = HashSet::from([26]));
    let (mut a, mut b) = (Client::join(&server, 101), Client::join(&server, 102));
    wait_for("two packages", || [101, 102].iter().all(|u| server.room.lock().count(*u, 26) == 1)).await;
    server.set(|k| k.silent.clear());
    a.until("a problem", |c| c.people.get(&102) == Some(&PersonState::Unreadable)).await;
    settle(&mut [&mut a, &mut b]).await;
    all_heard(&mut [&mut a, &mut b], 20).await;
}

/// Someone whose key we lost, or who sends noise.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn noise_is_shown_and_repaired() {
    let server = Server::new().await;
    let (mut a, mut b, mut c) = (Client::join(&server, 101), Client::join(&server, 102), Client::join(&server, 103));
    settle(&mut [&mut a, &mut b, &mut c]).await;
    // Under another number than their voice, whose packets must not pass for repeated ones.
    let ssrc = server.ssrc(102) + 7;
    server.say(101, 5, json!({ "speaking": 1, "ssrc": ssrc, "user_id": "102" }));
    let noise = |sequence| {
        let header = Header { payload_type: OPUS, sequence, ssrc, ..Default::default() };
        let packet = Packet { header, payload: &[9; 80], ..Default::default() };
        server.datagram(101, &server.sealed(101, &packet));
    };
    for sequence in 30_000..30_060 {
        noise(sequence);
        sleep(Duration::from_millis(20)).await;
    }
    a.until("a problem", |c| c.people.get(&102) == Some(&PersonState::Unreadable)).await;
    assert!(a.handle.measures().unreadable >= 50);
    a.until("repaired", |c| c.people.get(&102) == Some(&PersonState::Ready)).await;
    settle(&mut [&mut a, &mut b, &mut c]).await;
    all_heard(&mut [&mut a, &mut b, &mut c], 50).await;
    // Noise that goes on does not make us start again each time.
    for sequence in 31_000..31_100 {
        noise(sequence);
        sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(server.room.lock().count(101, 31), 1);
    all_heard(&mut [&mut b, &mut c], 20).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hostile_numbers_do_nothing() {
    // Those that open a session, one at a time.
    for (ready, reason) in [
        (json!({ "ssrc": 0 }), Reason::Incompatible),
        (json!({ "ssrc": 1e300 }), Reason::Incompatible),
        (json!({ "ssrc": -1 }), Reason::Incompatible),
        (json!({ "port": 0 }), Reason::Incompatible),
        (json!({ "port": 70000 }), Reason::Incompatible),
        (json!({ "ip": "chat.example.org" }), Reason::Incompatible),
        (json!({ "ip": "0.0.0.0" }), Reason::Incompatible),
        (json!({ "ip": "x".repeat(100_000) }), Reason::Incompatible),
        (json!({ "modes": [] }), Reason::Incompatible),
        (json!({ "modes": vec!["xsalsa20_poly1305"; 10_000] }), Reason::Incompatible),
    ] {
        let server = Server::new().await;
        server.set(|k| k.ready = ready.clone());
        assert_eq!(
            Client::join(&server, 101).over().await,
            reason,
            "{}",
            &ready.to_string()[..30.min(ready.to_string().len())]
        );
    }

    let server = Server::new().await;
    server.set(|k| k.heartbeat = json!(-1e300));
    let (mut a, mut b) = (Client::join(&server, 101), Client::join(&server, 102));
    settle(&mut [&mut a, &mut b]).await;
    // During a call.
    for beat in [json!(0), json!(1e300), json!(null), json!("fast"), json!(1)] {
        server.raw(101, Message::text(json!({ "op": 8, "d": { "heartbeat_interval": beat } }).to_string()));
    }
    sleep(Duration::from_secs(1)).await;
    let beats = server.room.lock().count(101, 3);
    assert!((1..=10).contains(&beats), "{beats} heartbeats in a second");
    server.raw(101, Message::text(json!({ "op": 8, "d": { "heartbeat_interval": 5000 } }).to_string()));

    for message in [
        r#"{"op":5,"d":{"ssrc":1,"speaking":-1,"user_id":"102"}}"#,
        r#"{"op":5,"d":{"ssrc":4294967295,"speaking":4294967295,"user_id":"102"}}"#,
        r#"{"op":5,"d":{"ssrc":99999999999,"speaking":1,"user_id":"102"}}"#,
        r#"{"op":5,"d":null}"#,
        r#"{"op":13,"d":{"user_id":"101"}}"#,
        r#"{"op":13,"d":{"user_id":"18446744073709551616"}}"#,
        r#"{"op":22,"d":{"transition_id":65535}}"#,
        r#"{"op":22,"d":{"transition_id":65536}}"#,
        r#"{"op":255}"#,
        r#"{"op":256}"#,
        r#"{"op":2,"d":{"ssrc":5,"ip":"127.0.0.1","port":9,"modes":["aead_aes256_gcm_rtpsize"]}}"#,
        r#"{"op":4,"d":{"mode":"aead_aes256_gcm_rtpsize","secret_key":null}}"#,
        r#"{"op":9,"d":null}"#,
        r#"{"op":"#,
        "[]",
        "",
    ] {
        server.raw(101, Message::text(message));
    }
    // Our own SSRC is not someone else's.
    let ours = server.ssrc(101);
    server.raw(
        101,
        Message::text(json!({ "op": 5, "d": { "ssrc": ours, "speaking": 1, "user_id": "102" } }).to_string()),
    );
    // The same person under a thousand SSRCs, then a crowd that only exists in the message.
    for ssrc in 1..1000 {
        let d = json!({ "ssrc": ssrc * 8 + 1_000_000, "speaking": 1, "user_id": "102" });
        server.raw(101, Message::text(json!({ "op": 5, "d": d }).to_string()));
    }
    let crowd: Vec<String> = (0..50_000).map(|n| (n + 1_000_000).to_string()).collect();
    server.raw(101, Message::text(json!({ "op": 11, "d": { "user_ids": crowd } }).to_string()));
    let speaking = json!({ "ssrc": server.ssrc(102), "speaking": 1, "user_id": "102" });
    server.raw(101, Message::text(json!({ "op": 5, "d": speaking }).to_string()));
    for bytes in [&[][..], &[0], &[0, 1, 27], &[255, 255, 29, 0], &[255, 255, 30, 0, 1, 2, 3], &[0, 0, 200]] {
        server.raw(101, Message::binary(bytes.to_vec()));
    }

    a.until("a crowd", |c| c.people.len() == 4096).await;
    assert_eq!(a.people[&102], PersonState::Ready);
    // Damaged packets, packets for nobody, and the same one again.
    let genuine = |ssrc, payload: &[u8]| {
        let header = Header { payload_type: OPUS, ssrc, ..Default::default() };
        server.sealed(101, &Packet { header, payload, ..Default::default() })
    };
    let mut damaged = vec![vec![], vec![0x80; 3], vec![0x80; 2000], vec![0xFF; 32], genuine(12345, &[1; 50])];
    damaged.extend([genuine(server.ssrc(102), &[]), genuine(server.ssrc(102), &[0xFA; 1200])]);
    let good = genuine(server.ssrc(102), &[1; 50]);
    damaged.extend((0..good.len()).map(|i| {
        let mut bad = good.clone();
        bad[i] ^= 1 << (i % 8);
        bad
    }));
    damaged.extend((0..good.len()).map(|n| good[..n].to_vec()));
    a.ear.0.lock().clear();
    for datagram in damaged.iter().chain([&good, &good, &good]) {
        server.datagram(101, datagram);
        sleep(Duration::from_micros(200)).await;
    }
    sleep(Duration::from_millis(50)).await;
    assert_eq!(*a.ear.0.lock(), [], "nothing of it is sound");

    // The call goes on.
    a.catch_up();
    assert_eq!((a.status, a.closed), (Some(CONNECTED), None));
    all_heard(&mut [&mut a, &mut b], 50).await;
}

#[tokio::test]
async fn the_token_goes_nowhere_else() {
    let server = Server::new().await;
    let elsewhere = tokio::net::TcpListener::bind("127.0.0.2:0").await;
    let mut target = target(&server, 101);
    let endpoints = server.endpoints();
    let ask = |endpoint: String| {
        let mut target = target.clone();
        target.access.endpoint = endpoint;
        Client::new(&endpoints, target, |_| {}).over()
    };
    // Not every system has a second address of its own.
    if let Ok(elsewhere) = elsewhere {
        assert_eq!(ask(format!("{}/voice", elsewhere.local_addr().unwrap())).await, Reason::Misplaced);
        assert!(timeout(Duration::from_millis(200), elsewhere.accept()).await.is_err(), "it was called");
    }
    for endpoint in ["", "example.org", "eu1.discord.media", "me@127.0.0.1", "127.0.0.1.example.org"] {
        assert_eq!(ask(endpoint.into()).await, Reason::Misplaced, "{endpoint}");
    }
    // Discord's name does not open Discord's rule to others, nor the reverse.
    target.access.endpoint = server.endpoint();
    assert_eq!(Client::new(&Endpoints::discord(), target, |_| {}).over().await, Reason::Misplaced);
    assert_eq!(server.room.lock().connections, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_way_through_it_says_so() {
    let server = Server::new().await;
    server.set(|k| k.network = Network::bad(100, (0, 0)));
    let start = Instant::now();
    assert_eq!(Client::join(&server, 101).over().await, Reason::NoRoute);
    assert!(start.elapsed() < Duration::from_secs(10));
    // Without UDP, on purpose, where there is no other way.
    let client = Client::new(&server.endpoints(), target(&server, 102), |o| o.udp = false);
    assert_eq!(client.over().await, Reason::NoRoute);
    assert_eq!(server.room.lock().count(102, 1), 0);
}

/// Behind a proxy, UDP would show what the proxy hides: nothing leaves that way, even when the
/// tunnel is cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_tunnel_is_used_when_udp_may_not_be() {
    const TUNNELED: Status = Status::Connected { encrypted: true, route: Route::Tunnel };
    let server = Server::new().await;
    server.set(|k| k.tunnel = true);
    let mut clients = [101, 102].map(|user| Client::new(&server.endpoints(), target(&server, user), |o| o.udp = false));
    for cut in [false, true] {
        if cut {
            server.set(|k| k.tunnel = false);
            for client in &mut clients {
                client.until("cut", |c| c.status == Some(Status::Reconnecting)).await;
            }
            server.set(|k| k.tunnel = true);
        }
        for (client, other) in clients.iter_mut().zip([102, 101]) {
            let ready = |c: &Client| c.status == Some(TUNNELED) && c.people.get(&other) == Some(&PersonState::Ready);
            client.until("together", |c| ready(c) && c.speaking.contains(&other)).await;
        }
        let [a, b] = &mut clients;
        all_heard(&mut [a, b], 50).await;
        assert_eq!(a.handle.measures().route, Some(Route::Tunnel));
    }
    let room = server.room.lock();
    assert_eq!((room.datagrams, room.count(101, 0), room.count(101, 1)), (0, 1, 1), "the same session");
}

/// The server offers a tunnel, and something on the way stops it too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tunnel_that_does_not_hold_is_no_way_either() {
    let server = Server::new().await;
    server.set(|k| (k.udp, k.tunnel) = (false, true));
    let client = Client::join(&server, 101);
    wait_for("the offer", || server.room.lock().count(101, 0) == 1).await;
    server.set(|k| k.tunnel = false);
    let start = Instant::now();
    assert_eq!(client.over().await, Reason::NoRoute);
    // It was tried more than once, and not for ever.
    assert!((3..12).contains(&(server.room.lock().connections - 1)), "{}", server.room.lock().connections);
    assert!((Duration::from_secs(12)..Duration::from_secs(20)).contains(&start.elapsed()), "{:?}", start.elapsed());
}

/// A router that forgets us, another network: the packets leave from another port.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_path_is_found_again() {
    let server = Server::new().await;
    let (mut a, mut b) = (Client::join(&server, 101), Client::join(&server, 102));
    settle(&mut [&mut a, &mut b]).await;
    // Once a first ping was answered.
    wait_for("an answer", || a.handle.measures().latency.is_some()).await;
    let before: HashSet<_> = server.room.lock().addresses().into_iter().collect();
    sleep(Duration::from_secs(4)).await;
    server.room.lock().blocked.clone_from(&before);
    a.handle.poke();
    b.handle.poke();
    a.until("cut", |c| c.status == Some(Status::Reconnecting)).await;
    a.until("back", |c| c.status == Some(CONNECTED)).await;
    b.until("back", |c| c.history.contains(&Status::Reconnecting) && c.status == Some(CONNECTED)).await;
    all_heard(&mut [&mut a, &mut b], 50).await;
    let room = server.room.lock();
    assert!(room.addresses().iter().all(|address| !before.contains(address)));
    assert_eq!((room.count(101, 0), room.count(101, 7)), (1, 0), "the same session");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn someone_can_be_muted_for_oneself() {
    let server = Server::new().await;
    let mut clients = [101, 102, 103].map(|u| Client::join(&server, u));
    let [a, b, c] = &mut clients;
    settle(&mut [a, b, c]).await;
    assert_eq!(server.room.lock().count(101, 15), 0, "nothing to say by default");
    a.handle.want(Snowflake(102), Want { sound: false, ..Want::default() });
    sleep(Duration::from_millis(100)).await;
    talk(&mut [b, c], 50).await;
    assert_eq!((a.heard(102).len(), a.heard(103).len()), (0, 50));
    let muted = server.ssrc(102).to_string();
    assert_eq!(server.room.lock().received.iter().rfind(|r| r.1 == 15).unwrap().2, json!({ "any": 100, muted: 0 }));
    // The server does not even send it.
    assert!(a.handle.measures().packets_received < 60);
    a.handle.want(Snowflake(102), Want::default());
    sleep(Duration::from_millis(100)).await;
    all_heard(&mut [a, b, c], 50).await;
    assert_eq!(a.handle.measures().packets_lost, 0);
}

/// An application that is busy elsewhere loses no event, and does not lose the call.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn events_wait_for_who_reads_them() {
    let server = Server::new().await;
    server.set(|k| k.heartbeat = json!(500));
    let (mut a, mut b) = (Client::join(&server, 101), Client::join(&server, 102));
    settle(&mut [&mut a, &mut b]).await;
    for n in 0..300 {
        server.say(101, 11, json!({ "user_ids": [(n + 1000).to_string()] }));
    }
    sleep(Duration::from_secs(2)).await;
    // The sound does not wait.
    for _ in 0..50 {
        b.say();
        sleep(Duration::from_millis(5)).await;
    }
    sleep(Duration::from_millis(100)).await;
    assert_eq!(a.heard(102).len(), 50);
    a.until("all of them", |c| c.people.len() == 301).await;
    assert!(!a.history.contains(&Status::Reconnecting), "{:?}", a.history);
    assert_eq!(server.room.lock().connections, 2);
}

/// A server that does not answer any more, though the connection holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_server_is_called_again() {
    let server = Server::new().await;
    server.set(|k| k.heartbeat = json!(300));
    let mut a = Client::join(&server, 101);
    a.until("connected", |c| c.status == Some(CONNECTED)).await;
    server.set(|k| k.silent = HashSet::from([3]));
    a.until("cut", |c| c.status == Some(Status::Reconnecting)).await;
    server.set(|k| k.silent.clear());
    a.until("back", |c| c.status == Some(CONNECTED)).await;
    // Before a session exists, there is nothing to resume: a new one is asked for.
    server.set(|k| k.refusing = true);
    let mut b = Client::join(&server, 102);
    sleep(Duration::from_millis(400)).await;
    server.set(|k| k.refusing = false);
    b.until("connected", |c| c.status == Some(CONNECTED)).await;
    // And one that was lost while it was being made cannot be saved.
    server.set(|k| k.silent = HashSet::from([1]));
    let c = Client::join(&server, 103);
    wait_for("an address", || server.room.lock().count(103, 1) == 1).await;
    server.cut(103);
    assert_eq!(c.over().await, Reason::SessionLost);
}

#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Written {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// On one thread, for everything written there to be seen.
#[tokio::test]
async fn secrets_are_neither_logged_nor_shown() {
    let written = Written::default();
    let writer = written.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .with_ansi(false)
        // The application silences these two when asked for details.
        .with_env_filter("trace,tungstenite=info,tokio_tungstenite=info")
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let records = Arc::<Records>::default();
    let server = Server::new().await;
    let mut a = Client::new(&server.endpoints(), target(&server, 101), |o| o.inspector = Some(records.clone()));
    let mut b = Client::join(&server, 102);
    settle(&mut [&mut a, &mut b]).await;
    talk(&mut [&mut a, &mut b], 20).await;
    server.set(|k| k.damaged = HashSet::from([101]));
    let mut c = Client::join(&server, 103);
    settle(&mut [&mut a, &mut b, &mut c]).await;
    server.cut(101);
    a.until("cut", |c| c.status == Some(Status::Reconnecting)).await;
    a.until("back", |c| c.status == Some(CONNECTED)).await;

    let records = records.0.lock();
    let mut seen = HashSet::new();
    for record in &*records {
        let Record::Gateway { opcode, event, payload: None, size, .. } = record else { panic!("{record:?}") };
        assert!(event.as_ref().unwrap().starts_with("Voice: ") && *size > 0);
        seen.insert(*opcode);
    }
    assert!([0, 1, 2, 4, 5, 7, 8, 9, 11, 22, 23, 25, 26, 27, 29, 31].iter().all(|op| seen.contains(op)), "{seen:?}");
    let log = String::from_utf8(written.0.lock().clone()).unwrap();
    assert!(log.contains("commit refused") && log.contains("voice connection cut"), "the log was read");
    let printed = format!("{records:?}{log}");
    let key = format!("{:?}", [101; 32]);
    for secret in ["hush", &key[1..20], a.code.as_deref().unwrap(), "secret_key"] {
        assert!(!printed.contains(secret), "{secret}");
    }
}

/// What one connection costs: talks and listens like a person, for 20 seconds, in this process.
/// The server and the other person are in another one.
///
/// `cargo test --release -p turbocord-client --test voice -- --ignored --nocapture cost`
#[cfg(target_os = "linux")]
mod cost {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
    };

    const FOR: Duration = Duration::from_secs(20);

    /// Time on a processor in clock ticks of 10 ms, and memory in KB.
    fn usage() -> (u64, u64) {
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
        let fields: Vec<&str> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let memory = status.lines().find_map(|l| l.strip_prefix("VmRSS:")).unwrap();
        let ticks = fields[11..13].iter().map(|n| n.parse::<u64>().unwrap()).sum();
        (ticks, memory.trim_end_matches("kB").trim().parse().unwrap())
    }

    async fn speak(client: &mut Client, length: Duration) {
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        for _ in 0..length.as_millis() / 20 {
            tick.tick().await;
            client.said += 1;
            // 64 kb/s.
            client.handle.sender().sound(client.said * 960, &[7; 160]);
        }
    }

    #[tokio::test]
    #[ignore = "the other side of the measure, started by it"]
    async fn cost_server() {
        let server = Server::new().await;
        println!("\nendpoint {}", server.endpoint());
        let mut other = Client::join(&server, 102);
        other.until("heard", |c| c.hears(&[101])).await;
        speak(&mut other, 2 * FOR).await;
    }

    #[tokio::test]
    #[ignore = "a measure, for a machine at rest"]
    async fn cost_of_a_connection() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "cost::cost_server", "--ignored", "--nocapture"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let endpoint = lines.find_map(|l| l.unwrap().strip_prefix("endpoint ").map(str::to_owned)).unwrap();
        // The HTTP client and the certificates of the system are there already in the application.
        let endpoints =
            common::endpoints("http://127.0.0.1:9", &format!("ws://{}/", endpoint.trim_end_matches("/voice")));
        let rest = turbocord_client::Rest::new(endpoints.clone(), None, Default::default()).unwrap();
        sleep(Duration::from_secs(1)).await;
        let (_, before) = usage();
        let access = Access { user: Snowflake(101), session: Secret::new("s"), token: Secret::new("t"), endpoint };
        let target = Target::guild(Snowflake(GUILD), Snowflake(CHANNEL), access);
        let mut client = Client::new(&endpoints, target, |_| {});
        client.until("heard", |c| c.hears(&[102])).await;
        let start = usage().0;
        speak(&mut client, FOR).await;
        let (ticks, after) = usage();
        let measures = client.handle.measures();
        println!(
            "talking and listening: {:.2} % of a processor, {} KB more, {measures:?}",
            (ticks - start) as f64 / FOR.as_secs_f64(),
            after.saturating_sub(before),
        );
        // Quiet, but connected.
        let start = usage().0;
        client.handle.want(Snowflake(102), Want { sound: false, ..Default::default() });
        sleep(FOR / 2).await;
        println!("quiet: {:.2} %", (usage().0 - start) as f64 / (FOR / 2).as_secs_f64());
        drop(client);
        drop(rest);
        child.kill().unwrap();
        child.wait().unwrap();
        // Very generous: a machine full of other work still passes.
        assert!(measures.packets_sent > 900 && measures.packets_received > 900);
    }
}

/// A window being resized changes what is wanted sixty times a second.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn videos_are_announced_and_wanted_in_few_words() {
    let server = Server::new().await;
    let watching = |o: &mut Options| o.video = VideoUse::Camera;
    let size = VideoFormat { width: 1280, height: 720, framerate: 30, bitrate: 2_500_000 };
    for ours in [true, false] {
        let (me, other) = if ours { (101, 102) } else { (103, 104) };
        let numbers = json!([{ "type": "video", "rid": "100", "ssrc": 5000, "rtx_ssrc": 5001, "quality": 100 }]);
        server.set(|k| k.ready = json!({ "streams": numbers }));
        if !ours {
            server.set(|k| k.ready["turbocord"] = json!(null));
        }
        let mut a = Client::new(&server.endpoints(), target(&server, me), watching);
        let mut b = Client::join(&server, other);
        a.until("connected", |c| c.people.get(&other) == Some(&PersonState::Ready)).await;
        b.until("connected", |c| c.people.get(&me) == Some(&PersonState::Ready)).await;
        // Said even with nothing to show, before anything else about video.
        let said = |op: u8| {
            let room = server.room.lock();
            let theirs = room.received.iter().filter(|(user, o, _)| (*user, *o) == (me, op));
            theirs.map(|(_, _, d)| d.clone()).collect::<Vec<_>>()
        };
        wait_for("an empty announcement", || !said(12).is_empty()).await;
        assert_eq!((&said(12)[0]["video_ssrc"], &said(12)[0]["streams"]), (&json!(0), &json!([])));
        assert_eq!(said(0)[0]["video"], json!(true));
        assert_eq!(said(0)[0]["streams"].as_array().unwrap().len(), MAX_LAYERS);
        assert_eq!(said(1)[0]["codecs"][1]["name"], "H264");
        let theirs = json!({ "user_id": other.to_string(), "audio_ssrc": 0, "video_ssrc": 6000, "streams": [
            { "type": "video", "rid": "100", "ssrc": 6000, "rtx_ssrc": 6001, "active": true, "quality": 100 },
        ] });
        server.say(me, 12, theirs);
        for i in 1..=200 {
            a.handle.want(Snowflake(other), Want { sound: true, video: 100, pixels: i });
            a.handle.publish(&[VideoFormat { width: 1000 + i, ..size }]);
            sleep(Duration::from_millis(5)).await;
        }
        let wanted = |d: &serde_json::Value| (d["6000"].clone(), d["pixelCounts"]["6000"].clone());
        wait_for("the last wish", || said(15).last().map(wanted) == Some((json!(100), json!(200)))).await;
        let last_size = || said(12).last().map(|d| d["streams"][0]["max_resolution"]["width"].clone());
        wait_for("the last size", || last_size() == Some(json!(1200))).await;
        // Three at once, then one every 0.4 s, on a machine that may be much slower than that.
        let (wants, videos) = (said(15), said(12));
        assert!(wants.len() < 30 && videos.len() < 30, "{} and {}", wants.len(), videos.len());
        // Only our own server is told what others would not understand.
        let expected = if ours { json!(0) } else { json!(null) };
        assert!(wants.iter().all(|d| d.get("any_video").cloned().unwrap_or_default() == expected), "{wants:?}");
        a.handle.publish(&[]);
        wait_for("the end", || last_size() == Some(json!(null))).await;
        drop((a, b));
        wait_for("alone", || server.room.lock().addresses().is_empty()).await;
    }
}
