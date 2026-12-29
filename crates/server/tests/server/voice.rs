//! Calls, with real WebSockets and UDP on this machine.

#[cfg(target_os = "linux")]
use crate::program::Program;
use crate::{caller::*, harness::*};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{net::UdpSocket, time::timeout};
use turbocord_model::voice::*;
use turbocord_rtp::{Mode, ping};

/// Any free port: many servers run at once here.
fn start() -> TestServer {
    TestServer::with(|c| c.voice.port = Some(0))
}

pub async fn voice_channel(owner: &Client, guild: &str, name: &str) -> String {
    let made = owner.post(&format!("/guilds/{guild}/channels"), json!({"name": name, "type": 2})).await.ok();
    made["id"].as_str().unwrap().to_owned()
}

/// People of one guild, the first one owning it, with a voice channel.
pub struct Party {
    pub server: TestServer,
    pub people: Vec<Client>,
    pub gateways: Vec<Gateway>,
    pub guild: String,
    pub voice: String,
}

impl Party {
    pub async fn of(server: TestServer, count: usize) -> Self {
        let mut people = Vec::new();
        for i in 0..count {
            people.push(server.user(&format!("user{i}")).await);
        }
        let (guild, text) = people[0].guild("Home").await;
        for guest in &people[1..] {
            people[0].invite(&text, guest).await;
        }
        let voice = voice_channel(&people[0], &guild, "Living room").await;
        let mut gateways = Vec::new();
        for one in &people {
            gateways.push(one.connect().await);
        }
        Self { server, people, gateways, guild, voice }
    }

    pub async fn ask(&mut self, i: usize) -> Way {
        ask(&self.people[i], &mut self.gateways[i], &self.guild, &self.voice).await
    }

    async fn join(&mut self, i: usize) -> Caller {
        let way = self.ask(i).await;
        Caller::connect(way, Mode::Aes256Gcm, Manner::Honest).await
    }

    async fn moderate(&self, i: usize, target: usize, change: Value) -> Reply {
        let path = format!("/guilds/{}/members/{}", self.guild, self.people[target].id);
        self.people[i].patch(&path, change).await
    }

    /// The next voice state of someone, as `i` is told.
    pub async fn state(&mut self, i: usize, of: usize) -> Value {
        loop {
            let state = self.gateways[i].expect("VOICE_STATE_UPDATE").await;
            if state["user_id"] == json!(self.people[of].id) {
                return state;
            }
        }
    }

    pub async fn update(&mut self, i: usize, channel: Option<&str>, mute: bool, deaf: bool) {
        let wanted = json!({"guild_id": self.guild, "channel_id": channel, "self_mute": mute, "self_deaf": deaf});
        self.gateways[i].send(4, wanted).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn people_hear_each_other_as_they_come_and_go() {
    let mut p = Party::of(start(), 5).await;
    let a = p.join(0).await;
    assert_eq!(a.way.channel.to_string(), p.voice);
    // With the other way to seal packets.
    let way = p.ask(1).await;
    let b = Caller::connect(way, Mode::XChaCha20Poly1305, Manner::Honest).await;
    together(&[&a, &b]).await;
    all_hear(&[&a, &b], 30).await;
    let (c, d) = (p.join(2).await, p.join(3).await);
    together(&[&a, &b, &c, &d]).await;
    all_hear(&[&a, &b, &c, &d], 20).await;
    // Nobody has the code of an earlier group.
    let before = a.seen(|s| s.code.clone());
    c.order(Order::HangUp);
    p.update(2, None, false, false).await;
    together(&[&a, &b, &d]).await;
    assert_ne!(a.seen(|s| s.code.clone()), before);
    let e = p.join(4).await;
    together(&[&a, &b, &d, &e]).await;
    all_hear(&[&a, &b, &d, &e], 20).await;
    for caller in [&a, &b, &d, &e] {
        caller.seen(|s| assert_eq!((s.undecryptable, s.resets), (0, 0), "{}", caller.user));
    }
    // One remains, then someone comes back.
    for (i, caller) in [(1, b), (3, d), (4, e)] {
        caller.order(Order::HangUp);
        p.update(i, None, false, false).await;
    }
    a.until("a group of their own", |s| s.resets == 1 && s.people.is_empty()).await;
    let b = p.join(1).await;
    together(&[&a, &b]).await;
    all_hear(&[&a, &b], 10).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_connection_goes_on_where_it_stopped() {
    let mut p = Party::of(start(), 4).await;
    let (a, b) = (p.join(0).await, p.join(1).await);
    together(&[&a, &b]).await;
    // Sound does not go through the WebSocket: it goes on meanwhile.
    a.order(Order::Cut(Duration::from_millis(600)));
    b.order(Order::Talk(50));
    let c = p.join(2).await;
    a.until("the end of the cut", |s| s.resumed == 1).await;
    together(&[&a, &b, &c]).await;
    a.until("what was said meanwhile", |s| s.heard.get(&b.user).is_some_and(|h| h.len() == 50)).await;
    all_hear(&[&a, &b, &c], 20).await;
    // The change that a missed was waited for, or given again after the time was out: no new group.
    assert_eq!((a.seen(|s| s.resets), b.seen(|s| s.resets), a.seen(|s| s.closed)), (0, 0, None));

    // With what one has, nobody else resumes, and nobody opens a second connection.
    let mut again = a.way.open().await;
    send(&mut again, ClientMessage::Identify(a.way.identify())).await;
    assert_eq!(closed(&mut again).await, close::SESSION_INVALID);
    let resume = |way: &Way, seq: i64| {
        let way = way.identify();
        let back =
            Resume { server_id: way.server_id, session_id: way.session_id, token: way.token, ..Default::default() };
        ClientMessage::Resume(Resume { seq_ack: Some(seq), ..back })
    };
    for (way, seq) in [
        (Way { token: "0".repeat(64), ..a.way.clone() }, 1),
        (Way { session: b.way.session.clone(), ..a.way.clone() }, 1),
        (Way { server: 5, ..a.way.clone() }, 1),
        (a.way.clone(), 60_000),
    ] {
        let mut stranger = way.open().await;
        send(&mut stranger, resume(&way, seq)).await;
        assert_eq!(closed(&mut stranger).await, close::SESSION_INVALID);
    }
    for (way, code) in [
        (Way { token: "0".repeat(64), ..a.way.clone() }, close::AUTHENTICATION_FAILED),
        (Way { user: b.way.user, ..a.way.clone() }, close::AUTHENTICATION_FAILED),
    ] {
        let mut stranger = way.open().await;
        send(&mut stranger, ClientMessage::Identify(way.identify())).await;
        assert_eq!(closed(&mut stranger).await, code);
    }
    // Whoever cannot resume asks the main gateway again: the same state twice says so.
    let way = p.ask(0).await;
    assert_ne!(way.token, a.way.token);
    assert_eq!(a.closed().await, close::DISCONNECTED);
    let a = Caller::connect(way, Mode::Aes256Gcm, Manner::Honest).await;
    together(&[&a, &b, &c]).await;
    all_hear(&[&a, &b, &c], 10).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_commit_refused_by_everybody_does_not_silence_a_channel() {
    let mut p = Party::of(start(), 5).await;
    let (a, b, c) = (p.join(0).await, p.join(1).await, p.join(2).await);
    together(&[&a, &b, &c]).await;
    // Nobody is faster than the forger.
    b.order(Order::Manner(Manner::Forger));
    a.order(Order::Manner(Manner::Shy));
    c.order(Order::Manner(Manner::Shy));
    let d = p.join(3).await;
    d.until("a new group for all", |s| s.resets > 0).await;
    [&a, &b, &c].into_iter().for_each(|one| one.order(Order::Manner(Manner::Honest)));
    // They are all there, the forger too.
    together(&[&a, &b, &c, &d]).await;
    all_hear(&[&a, &b, &c, &d], 10).await;
    assert!([&a, &b, &c, &d].iter().all(|one| one.seen(|s| s.closed.is_none())));
}

#[tokio::test(flavor = "multi_thread")]
async fn neither_silence_nor_lies_stop_the_others() {
    let mut p = Party::of(start(), 6).await;
    let mut there = Vec::new();
    for i in 0..4 {
        there.push(p.join(i).await);
    }
    together(&there.iter().collect::<Vec<_>>()).await;
    let way = p.ask(4).await;
    let silent = Caller::connect(way, Mode::Aes256Gcm, Manner::Silent).await;
    silent.until("a change", |s| s.executed > 0).await;
    let others: Vec<_> = there.iter().collect();
    all_hear(&others, 10).await;
    // Refuses every commit, alone: removed and added again, up to a limit.
    let way = p.ask(5).await;
    let liar = Caller::connect(way, Mode::Aes256Gcm, Manner::Liar).await;
    all_hear(&others, 200).await;
    for caller in &there {
        caller.seen(|s| assert_eq!((s.resets, s.closed, s.undecryptable), (0, None, 0)));
    }
    assert_eq!(liar.seen(|s| s.closed), None);
    let changes = there[0].seen(|s| s.executed);
    assert!(changes < 16, "one person caused {changes} changes");
}

#[tokio::test(flavor = "multi_thread")]
async fn permissions_and_moderators_decide_on_each_packet() {
    let mut p = Party::of(start(), 3).await;
    let (a, b, c) = (p.join(0).await, p.join(1).await, p.join(2).await);
    together(&[&a, &b, &c]).await;
    all_hear(&[&a, &b, &c], 5).await;
    let priority = |s: &Seen, of: &Caller| s.speaking[&of.user].speaking.contains(SpeakingFlags::PRIORITY);
    assert!(c.seen(|s| priority(s, &a) && !priority(s, &b)), "only the owner may lower the others");

    p.gateways[0].drain().await;
    // By themselves, then by a moderator: the relay does not count on the client.
    p.update(1, Some(&p.voice.clone()), true, false).await;
    assert_eq!(p.state(0, 1).await["self_mute"], true);
    b.order(Order::Talk(20));
    b.until("what they said", |s| s.sent == 25).await;
    p.update(1, Some(&p.voice.clone()), false, false).await;
    assert_eq!(p.state(0, 1).await["self_mute"], false);
    p.moderate(1, 2, json!({"mute": true})).await.denied(403, 50013);
    p.moderate(0, 1, json!({"mute": true, "deaf": true})).await.ok();
    let muted = p.state(0, 1).await;
    assert_eq!((&muted["mute"], &muted["deaf"], &muted["suppress"]), (&json!(true), &json!(true), &json!(false)));
    b.order(Order::Talk(20));
    c.order(Order::Talk(20));
    a.until("the others", |s| s.heard[&c.user].len() == 25).await;
    b.until("what they said", |s| s.sent == 45).await;
    p.moderate(0, 1, json!({"mute": false, "deaf": false})).await.ok();
    p.state(0, 1).await;
    all_hear(&[&a, &b, &c], 5).await;
    assert_eq!(a.heard(b.user), 10, "heard while muted");
    assert_eq!(b.heard(c.user), 10, "hears while deafened");

    // Without the permission to speak.
    let path = format!("/channels/{}/permissions/{}", p.voice, p.people[1].id);
    let speak = 1u64 << 21;
    p.people[0].put(&path, json!({"type": 1, "allow": "0", "deny": speak.to_string()})).await.ok();
    assert_eq!(p.state(0, 1).await["suppress"], true);
    b.order(Order::Talk(10));
    b.until("what they said", |s| s.sent == 60).await;
    p.people[0].delete(&path).await.ok();
    assert_eq!(p.state(0, 1).await["suppress"], false);
    all_hear(&[&a, &b, &c], 5).await;
    assert_eq!(a.heard(b.user), 15, "heard without the permission");

    // Disconnected by a moderator, then not allowed to connect any more.
    p.moderate(1, 2, json!({"channel_id": null})).await.denied(403, 50013);
    p.moderate(0, 2, json!({"channel_id": null})).await.ok();
    assert_eq!(p.state(0, 2).await["channel_id"], Value::Null);
    assert_eq!(c.closed().await, close::DISCONNECTED);
    p.moderate(0, 2, json!({"mute": true})).await.denied(400, 40032);
    let connect = 1u64 << 20;
    p.people[0].put(&path, json!({"type": 1, "allow": "0", "deny": connect.to_string()})).await.ok();
    assert_eq!(b.closed().await, close::DISCONNECTED);
    a.until("a call of one", |s| s.people.is_empty()).await;
    p.gateways[1].drain().await;
    p.update(1, Some(&p.voice.clone()), false, false).await;
    assert!(p.gateways[1].drain().await.is_empty(), "no answer");
    // The channel goes, and the call with it.
    p.people[0].delete(&format!("/channels/{}", p.voice)).await.ok();
    assert_eq!(a.closed().await, close::CALL_ENDED);
    let entries = p.people[0].get(&format!("/guilds/{}/audit-logs", p.guild)).await.ok();
    let actions: Vec<_> = entries["audit_log_entries"].as_array().unwrap().iter().map(|e| &e["action_type"]).collect();
    assert!(actions.contains(&&json!(24)) && actions.contains(&&json!(27)), "{actions:?}");
}

/// A channel of a guild is not a private call because someone in it says so, nor the other way round:
/// they would escape the moderators, and be heard and hear without being shown.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_renames_the_place_where_they_are() {
    let mut p = Party::of(start(), 2).await;
    let (a, b) = (p.join(0).await, p.join(1).await);
    together(&[&a, &b]).await;
    p.moderate(0, 1, json!({"mute": true})).await.ok();
    while p.state(0, 1).await["mute"] != json!(true) {}
    let (guild, voice) = (p.guild.clone(), p.voice.clone());
    let wanted = |guild: Value, channel: &str| json!({"guild_id": guild, "channel_id": channel});
    p.gateways[1].send(4, wanted(Value::Null, &voice)).await;
    p.gateways[1].drain().await;
    b.order(Order::Talk(10));
    b.until("what they said", |s| s.sent == 10).await;
    a.order(Order::Talk(10));
    b.until("the other one", |s| s.heard.get(&a.user).is_some_and(|heard| heard.len() == 10)).await;
    assert_eq!(a.heard(b.user), 0, "heard while muted");
    assert!(p.gateways[0].drain().await.iter().all(|e| e["t"] != "VOICE_STATE_UPDATE"), "shown elsewhere");
    // Still ruled by the guild.
    p.moderate(0, 1, json!({"channel_id": null})).await.ok();
    assert_eq!(b.closed().await, close::DISCONNECTED);

    let (one, two) = (p.people[0].id.clone(), p.people[1].id.clone());
    p.people[0].put(&format!("/users/@me/relationships/{two}"), json!({})).await.ok();
    p.people[1].put(&format!("/users/@me/relationships/{one}"), json!({})).await.ok();
    let dm = p.people[0].post("/users/@me/channels", json!({"recipients": [two]})).await.ok();
    let dm = dm["id"].as_str().unwrap().to_owned();
    let mut ends = Vec::new();
    for (client, gateway) in p.people.iter().zip(&mut p.gateways) {
        ends.push(ask_private(client, gateway, &dm).await);
    }
    let mut calls = Vec::new();
    for way in ends {
        calls.push(Caller::connect(way, Mode::Aes256Gcm, Manner::Honest).await);
    }
    together(&[&calls[0], &calls[1]]).await;
    p.gateways[0].drain().await;
    p.gateways[1].send(4, wanted(json!(guild), &dm)).await;
    p.gateways[1].drain().await;
    let events = p.gateways[0].drain().await;
    assert!(events.iter().all(|e| e["t"] != "VOICE_STATE_UPDATE" && e["t"] != "CALL_DELETE"), "{events:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_from_a_channel_to_another() {
    let mut p = Party::of(start(), 3).await;
    let kitchen = voice_channel(&p.people[0], &p.guild, "Kitchen").await;
    let (a, b) = (p.join(0).await, p.join(1).await);
    together(&[&a, &b]).await;
    // By oneself: the old connection ends, the next one is announced.
    let way = ask(&p.people[1], &mut p.gateways[1], &p.guild, &kitchen).await;
    assert_eq!(way.channel.to_string(), kitchen);
    assert_eq!(b.closed().await, close::DISCONNECTED);
    let b = Caller::connect(way, Mode::Aes256Gcm, Manner::Honest).await;
    a.until("being alone", |s| s.people.is_empty()).await;
    // By a moderator, even where they could not connect by themselves.
    let c = Caller::join(&p.people[2], &mut p.gateways[2], &p.guild, &kitchen).await;
    together(&[&b, &c]).await;
    let connect = 1u64 << 20;
    let path = format!("/channels/{}/permissions/{}", p.voice, p.guild);
    p.people[0].put(&path, json!({"type": 0, "allow": "0", "deny": connect.to_string()})).await.ok();
    p.moderate(0, 2, json!({"channel_id": p.voice})).await.ok();
    let way = told(&p.people[2], &mut p.gateways[2]).await;
    assert_eq!((way.channel.to_string(), c.closed().await), (p.voice.clone(), close::DISCONNECTED));
    let c = Caller::connect(way, Mode::Aes256Gcm, Manner::Honest).await;
    together(&[&a, &c]).await;
    all_hear(&[&a, &c], 5).await;
    // Another change in the guild does not send them away.
    p.people[0].patch(&format!("/channels/{kitchen}"), json!({"name": "Cellar"})).await.ok();
    all_hear(&[&a, &c], 5).await;
    p.moderate(0, 2, json!({"channel_id": p.guild})).await.denied(404, 10003);

    // A text channel, a full one, and nothing at all are no answer.
    let limited = json!({"user_limit": 1, "bitrate": 96_000});
    let edited = p.people[0].patch(&format!("/channels/{kitchen}"), limited).await.ok();
    assert_eq!((&edited["user_limit"], &edited["bitrate"]), (&json!(1), &json!(96_000)));
    let text = p.people[0].get(&format!("/guilds/{}", p.guild)).await.ok()["system_channel_id"].clone();
    p.gateways[2].drain().await;
    for refused in [&*kitchen, text.as_str().unwrap(), "12"] {
        p.update(2, Some(refused), false, false).await;
        assert!(p.gateways[2].drain().await.is_empty(), "{refused}");
    }
    all_hear(&[&a, &c], 5).await;
    let too_much = json!({"bitrate": 1_000_000});
    p.people[0].patch(&format!("/channels/{kitchen}"), too_much).await.denied(400, 50035);
    drop(b);
}

#[tokio::test(flavor = "multi_thread")]
async fn those_who_connect_are_told_who_talks() {
    let mut p = Party::of(start(), 3).await;
    let hidden = voice_channel(&p.people[0], &p.guild, "Secret").await;
    let see = 1u64 << 10;
    let path = format!("/channels/{hidden}/permissions/{}", p.guild);
    p.people[0].put(&path, json!({"type": 0, "allow": "0", "deny": see.to_string()})).await.ok();
    let a = Caller::join(&p.people[0], &mut p.gateways[0], &p.guild, &hidden).await;
    let b = p.join(1).await;
    let state = p.state(2, 1).await;
    assert_eq!((&state["channel_id"], &state["member"]["user"]["username"]), (&json!(p.voice), &json!("user1")));

    // In the first message, for whoever may see the channel.
    let users = |guild: &Value| {
        let states = guild["voice_states"].as_array().cloned().unwrap_or_default();
        states.into_iter().map(|s| s["user_id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let owner = p.people[0].connect().await;
    assert_eq!(users(&owner.ready["guilds"][0]), [&*p.people[0].id, &*p.people[1].id]);
    let mut guest = Gateway::open(&p.server.url, "").await;
    guest.send(2, json!({"token": p.people[2].token})).await;
    assert_eq!(users(&guest.expect("READY").await["guilds"][0]), [&*p.people[1].id]);
    let more = guest.expect("READY_SUPPLEMENTAL").await;
    assert_eq!(more["merged_members"][0][0]["user"]["id"], json!(p.people[1].id));

    // A channel appears, then disappears, with who is in it.
    p.gateways[2].drain().await;
    p.people[0].delete(&path).await.ok();
    assert_eq!(p.state(2, 0).await["channel_id"], json!(hidden));
    p.people[0].put(&path, json!({"type": 0, "allow": "0", "deny": see.to_string()})).await.ok();
    assert_eq!(p.state(2, 0).await["channel_id"], Value::Null);
    // From a channel they see to one they do not: they are told of a departure.
    let way = ask(&p.people[0], &mut p.gateways[0], &p.guild, &p.voice).await;
    assert_eq!(p.state(2, 0).await["channel_id"], json!(p.voice));
    let _a = Caller::connect(way, Mode::Aes256Gcm, Manner::Honest).await;
    ask(&p.people[0], &mut p.gateways[0], &p.guild, &hidden).await;
    assert_eq!(p.state(2, 0).await["channel_id"], Value::Null);

    // Someone who joins the guild gets it in `GUILD_CREATE`.
    let late = p.server.user("late").await;
    let mut gateway = late.connect().await;
    let text = p.people[0].get(&format!("/guilds/{}", p.guild)).await.ok()["system_channel_id"].clone();
    p.people[0].invite(text.as_str().unwrap(), &late).await;
    let guild = gateway.expect("GUILD_CREATE").await;
    assert_eq!(users(&guild), [&*p.people[1].id]);
    assert!(guild["members"].as_array().unwrap().iter().any(|m| m["user"]["id"] == json!(p.people[1].id)));

    // Leaving the guild is leaving the call.
    p.people[1].delete(&format!("/users/@me/guilds/{}", p.guild)).await.ok();
    assert_eq!(p.state(2, 1).await["channel_id"], Value::Null);
    assert_eq!(b.closed().await, close::DISCONNECTED);
    drop(a);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_place_for_each_account() {
    let mut p = Party::of(start(), 2).await;
    let (a, b) = (p.join(0).await, p.join(1).await);
    together(&[&a, &b]).await;
    // From another device: the first one is told, and has nothing to say about it any more.
    let mut other = p.people[1].connect().await;
    let way = ask(&p.people[1], &mut other, &p.guild, &p.voice).await;
    assert_eq!(b.closed().await, close::DISCONNECTED);
    let own = other.ready["session_id"].clone();
    while p.state(1, 1).await["session_id"] != own {}
    let b = Caller::connect(way, Mode::Aes256Gcm, Manner::Honest).await;
    p.update(1, None, false, false).await;
    p.gateways[1].drain().await;
    together(&[&a, &b]).await;
    all_hear(&[&a, &b], 5).await;
    // The session of the gateway ends, and the call with it.
    other.close().await;
    assert_eq!(b.closed().await, close::DISCONNECTED);
    while p.state(0, 1).await["channel_id"] != Value::Null {}
    a.until("being alone", |s| s.people.is_empty()).await;
    // The server stops: clients try to resume, then ask again.
    p.server.stop().await;
    assert_eq!(a.closed().await, close::SERVER_CRASHED);
}

#[tokio::test(flavor = "multi_thread")]
async fn limits_of_the_server() {
    let server = TestServer::with(|c| {
        (c.voice.port, c.voice.people_per_channel, c.voice.people) = (Some(0), 2, 3);
    });
    let mut p = Party::of(server, 5).await;
    let other = voice_channel(&p.people[0], &p.guild, "Other").await;
    let _there = (p.join(0).await, p.join(1).await);
    p.gateways[2].drain().await;
    p.update(2, Some(&p.voice.clone()), false, false).await;
    assert!(p.gateways[2].drain().await.is_empty(), "the channel is full");
    let _third = Caller::join(&p.people[2], &mut p.gateways[2], &p.guild, &other).await;
    p.gateways[3].drain().await;
    p.update(3, Some(&other), false, false).await;
    assert!(p.gateways[3].drain().await.is_empty(), "the server is full");
    p.moderate(0, 2, json!({"channel_id": p.voice})).await.denied(400, 50035);
    // Going round in circles stops being answered.
    let mut answered = 0;
    for _ in 0..25 {
        p.update(2, None, false, false).await;
        p.update(2, Some(&other), false, false).await;
        answered += p.gateways[2].drain().await.iter().filter(|f| f["t"] == "VOICE_SERVER_UPDATE").count();
    }
    assert!((15..=21).contains(&answered), "{answered}");

    let off = TestServer::with(|c| c.voice.enabled = false);
    let owner = off.user("owner").await;
    let (guild, _) = owner.guild("Home").await;
    owner.post(&format!("/guilds/{guild}/channels"), json!({"name": "x", "type": 2})).await.denied(400, 50035);
}

#[tokio::test(flavor = "multi_thread")]
async fn odd_connections_are_closed_with_the_right_code() {
    let mut p = Party::of(start(), 2).await;
    let way = p.ask(0).await;
    let mut early = way.open().await;
    send(&mut early, ClientMessage::Wants(Wants::default())).await;
    assert_eq!(closed(&mut early).await, close::NOT_AUTHENTICATED);
    let mut clear = way.open().await;
    let hello = Identify { max_dave_protocol_version: 0, ..way.identify() };
    send(&mut clear, ClientMessage::Identify(hello)).await;
    assert_eq!(closed(&mut clear).await, close::ENCRYPTION_REQUIRED);

    let udp = |mode: &str| SelectProtocol {
        protocol: "udp".into(),
        data: ProtocolData { address: "127.0.0.1".into(), port: 9, mode: mode.into(), proof: None },
        codecs: Vec::new(),
    };
    let good = udp(Mode::Aes256Gcm.name());
    let web = SelectProtocol { protocol: "webrtc".into(), ..Default::default() };
    for (chosen, code) in [
        (vec![udp("xsalsa20_poly1305")], close::UNKNOWN_MODE),
        (vec![web], close::UNKNOWN_PROTOCOL),
        (vec![good.clone(), good], close::ALREADY_AUTHENTICATED),
    ] {
        let way = p.ask(0).await;
        let mut socket = way.open().await;
        send(&mut socket, ClientMessage::Identify(way.identify())).await;
        assert!(matches!(next_json(&mut socket).await, Some((ServerMessage::Ready(_), None))));
        for chosen in chosen {
            send(&mut socket, ClientMessage::SelectProtocol(chosen)).await;
        }
        assert_eq!(closed(&mut socket).await, code);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn strangers_get_nothing_and_change_nothing() {
    let mut p = Party::of(start(), 3).await;
    let (a, b) = (p.join(0).await, p.join(1).await);
    together(&[&a, &b]).await;
    let way = p.ask(2).await;
    let mut socket = way.open().await;
    send(&mut socket, ClientMessage::Identify(way.identify())).await;
    let Some((ServerMessage::Ready(ready), _)) = next_json(&mut socket).await else { panic!() };
    let server = (ready.ip.parse::<std::net::IpAddr>().unwrap(), ready.port);
    let stranger = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut buffer = [0; 2048];

    // Neither a ping nor a discovery for nobody, nor anything else.
    let mut state = 7u32;
    let mut random = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 8
    };
    stranger.send_to(&ping::request(1), server).await.unwrap();
    stranger.send_to(&turbocord_rtp::discovery::request(4242, true), server).await.unwrap();
    for i in 0..20_000u32 {
        let length = random() as usize % 200;
        let mut junk: Vec<u8> = (0..length).map(|_| random() as u8).collect();
        // Most of them pretend to be from someone who talks.
        if junk.len() > 12 {
            (junk[0], junk[1]) = ([0x80, 0x90, 0xBF][i as usize % 3], [0x78, 200, 0x67][i as usize / 3 % 3]);
            junk[8..12].copy_from_slice(&a.ssrc.to_be_bytes());
            junk[4..8].copy_from_slice(&a.ssrc.to_be_bytes());
        }
        stranger.send_to(&junk, server).await.unwrap();
    }
    let answer = timeout(Duration::from_millis(300), stranger.recv_from(&mut buffer)).await;
    assert!(answer.is_err(), "answered to a stranger");
    all_hear(&[&a, &b], 10).await;

    // A known number is told where it is seen, with another proof for each place.
    let first = discover(&stranger, server.into(), ready.ssrc).await;
    let second = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let other = discover(&second, server.into(), ready.ssrc).await;
    assert!(first.proof.is_some() && first.proof != other.proof);

    // A router forgets where someone was: their next packet tells.
    a.order(Order::Rebind);
    a.order(Order::Talk(1));
    b.until("the first packet from there", |s| s.heard[&a.user].len() == 11).await;
    all_hear(&[&a, &b], 10).await;
}

/// Where UDP is blocked: the same packets, by the same rules, through a WebSocket.
#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_is_only_another_way_to_the_same_call() {
    let mut p = Party::of(start(), 4).await;
    let a = p.join(0).await;
    let way = p.ask(1).await;
    let b = Caller::tunneled(way).await;
    together(&[&a, &b]).await;
    all_hear(&[&a, &b], 30).await;
    // From one way to the other, without anything lost.
    a.order(Order::Tunnel(true));
    all_hear(&[&a, &b], 20).await;
    a.order(Order::Tunnel(false));
    // Until something comes from there, what they are sent goes to the tunnel, which is gone.
    a.order(Order::Talk(1));
    b.until("the first packet from there", |s| s.heard[&a.user].len() == 51).await;
    all_hear(&[&a, &b], 20).await;
    let way = p.ask(2).await;
    let c = Caller::tunneled(way).await;
    together(&[&a, &b, &c]).await;
    all_hear(&[&a, &b, &c], 20).await;

    // The same rights as over UDP.
    p.moderate(0, 1, json!({"mute": true})).await.ok();
    p.state(1, 1).await;
    let before = (a.heard(b.user), c.heard(b.user));
    b.order(Order::Talk(20));
    a.order(Order::Talk(20));
    b.until("what the others say", |s| s.heard[&a.user].len() == 111).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!((a.heard(b.user), c.heard(b.user)), before);
    p.moderate(0, 1, json!({"mute": false, "deaf": true})).await.ok();
    while p.state(1, 1).await["deaf"] != json!(true) {}
    let before = b.heard(a.user);
    a.order(Order::Talk(20));
    b.order(Order::Talk(20));
    c.until("both", |s| s.heard[&a.user].len() == 60 && s.heard[&b.user].len() == 40).await;
    assert_eq!(b.heard(a.user), before);
    for caller in [&a, &b, &c] {
        caller.seen(|s| assert_eq!((s.undecryptable, s.resets), (0, 0), "{}", caller.user));
    }
}

/// Without the token of a call that goes on, a tunnel leads nowhere. With it, only to one's own place.
#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_gives_nothing_to_a_stranger() {
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let mut p = Party::of(start(), 3).await;
    let (a, b) = (p.join(0).await, p.join(1).await);
    together(&[&a, &b]).await;
    for token in ["", "x", &"0".repeat(64), &a.way.token, &a.way.session] {
        assert_eq!(closed(&mut a.way.open_tunnel(token).await).await, close::AUTHENTICATION_FAILED, "{token}");
    }
    // What is too long to be a packet, and what comes before any token.
    let mut odd = a.way.open_tunnel(&"0".repeat(5000)).await;
    assert_ne!(closed(&mut odd).await, close::AUTHENTICATION_FAILED);

    let way = p.ask(2).await;
    let mut socket = way.open().await;
    send(&mut socket, ClientMessage::Identify(way.identify())).await;
    let Some((ServerMessage::Ready(ready), _)) = next_json(&mut socket).await else { panic!() };
    let token = ready.turbocord.unwrap().tunnel_token.unwrap();
    let mut own = way.open_tunnel(token.expose()).await;
    // Neither the place of someone else, nor what they receive, nor an answer before being in the call.
    let own_request = turbocord_rtp::discovery::request(ready.ssrc, false).to_vec();
    let mut forged = vec![0x80, 0x78];
    forged.extend([0; 6]);
    forged.extend(a.ssrc.to_be_bytes());
    forged.extend([0; 60]);
    let others = turbocord_rtp::discovery::request(a.ssrc, true).to_vec();
    for junk in [others, ping::request(1).to_vec(), forged, vec![], vec![7; 1500], own_request] {
        own.send(Message::binary(junk)).await.unwrap();
    }
    let answer = timeout(Duration::from_secs(5), own.next()).await.unwrap().unwrap().unwrap().into_data();
    let found = turbocord_rtp::discovery::Response::read(&answer).unwrap();
    assert_eq!((found.ssrc, found.address.is_unspecified(), found.port, found.proof), (ready.ssrc, true, 0, None));
    all_hear(&[&a, &b], 10).await;
    // Nothing but what measures the way.
    while let Ok(heard) = timeout(Duration::from_millis(200), own.next()).await {
        assert!(matches!(heard, Some(Ok(Message::Ping(_)))), "it heard something: {heard:?}");
    }
    // One each: the newest.
    let mut second = way.open_tunnel(token.expose()).await;
    assert_eq!(closed(&mut own).await, 1000);
    // It goes with the call, and its token too.
    p.update(2, None, false, false).await;
    assert_eq!(closed(&mut second).await, 1000);
    assert_eq!(closed(&mut way.open_tunnel(token.expose()).await).await, close::AUTHENTICATION_FAILED);
    // Whoever sends without end is put out, and nobody else notices.
    let mut noisy = b.way.open_tunnel(&b.token).await;
    for _ in 0..3000 {
        if noisy.send(Message::binary(vec![9; 100])).await.is_err() {
            break;
        }
    }
    assert!(matches!(closed(&mut noisy).await, close::RATE_LIMITED | 0));
    all_hear(&[&a, &b], 10).await;
}

/// Damaged messages over the WebSocket, always the same ones: each may close its connection,
/// none may stop the others.
#[tokio::test(flavor = "multi_thread")]
async fn damaged_messages_only_hurt_their_author() {
    use futures::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    let mut p = Party::of(start(), 3).await;
    let (a, b) = (p.join(0).await, p.join(1).await);
    together(&[&a, &b]).await;
    let mut state = 99u32;
    let mut random = move |n: usize| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as usize % n.max(1)
    };
    let examples = [
        r#"{"op":5,"d":{"speaking":1,"delay":0,"ssrc":1}}"#,
        r#"{"op":12,"d":{"audio_ssrc":1,"video_ssrc":2,"streams":[{"type":"video","rid":"100","ssrc":2,"active":true}]}}"#,
        r#"{"op":15,"d":{"any":100,"1234":0,"pixelCounts":{"1234":921600.5}}}"#,
        r#"{"op":23,"d":{"transition_id":1}}"#,
        r#"{"op":31,"d":{"transition_id":1}}"#,
        r#"{"op":3,"d":{"t":1,"seq_ack":-5}}"#,
        r#"{"op":3,"d":{"t":1,"seq_ack":9223372036854775807}}"#,
    ];
    for round in 0..12 {
        let way = p.ask(2).await;
        let mut socket = way.open().await;
        send(&mut socket, ClientMessage::Identify(way.identify())).await;
        assert!(matches!(next_json(&mut socket).await, Some((ServerMessage::Ready(_), None))));
        let data = ProtocolData { mode: Mode::Aes256Gcm.name().into(), ..Default::default() };
        let chosen = SelectProtocol { protocol: "udp".into(), data, codecs: Vec::new() };
        send(&mut socket, ClientMessage::SelectProtocol(chosen)).await;
        for _ in 0..200 {
            let message = if random(3) == 0 {
                let mut bytes = vec![[26, 28, 27, 0][random(4)]];
                bytes.extend((0..random(3000)).map(|i| if i % 7 == 0 { 0 } else { (i * 31 % 251) as u8 }));
                Message::binary(bytes)
            } else {
                let mut text = examples[random(examples.len())].to_owned().into_bytes();
                // The first rounds keep the JSON valid, to go further.
                if round > 5 {
                    let at = random(text.len());
                    text[at] = b"0{}[]\",:9-n"[random(11)];
                }
                Message::text(String::from_utf8(text).unwrap())
            };
            if socket.send(message).await.is_err() {
                break;
            }
        }
        drop(socket);
    }
    together(&[&a, &b]).await;
    all_hear(&[&a, &b], 10).await;
}

/// `cargo test -p turbocord-server --test server measure_fifty -- --ignored --nocapture`, with
/// `SERVER_PROGRAM` naming a program built for release.
#[cfg(target_os = "linux")]
#[ignore = "a measure, for a quiet machine"]
#[tokio::test(flavor = "multi_thread")]
async fn measure_fifty_people() {
    measure::<50>(false).await;
}

/// The same with 10, by UDP then through tunnels.
#[cfg(target_os = "linux")]
#[ignore = "a measure, for a quiet machine"]
#[tokio::test(flavor = "multi_thread")]
async fn measure_ten_people_in_tunnels() {
    measure::<10>(false).await;
    measure::<10>(true).await;
}

/// What that many people cost, 3 of them talking. Processor time is that of the server alone.
#[cfg(target_os = "linux")]
async fn measure<const PEOPLE: usize>(tunneled: bool) {
    const SECONDS: u64 = 20;
    // The accounts are made here, and used by the program: each login from an address of its own.
    let mut p = {
        let server = TestServer::with(|c| c.voice.enabled = false);
        for i in 0..PEOPLE {
            server.admin.add_user(&format!("user{i}"), PASSWORD, false).unwrap();
        }
        server
    };
    let program = Program::start(&p, &[("PEOPLE_PER_CHANNEL", PEOPLE)]);
    p.url = program.url.clone();
    let status = |name: &str| program.memory(name);
    let spent = || program.spent("voice");
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut people = Vec::new();
    for i in 0..PEOPLE {
        people.push(p.login_from(&format!("user{i}"), &format!("10.0.0.{i}")).await);
    }
    let (guild, _) = people[0].guild("Home").await;
    people[0].patch(&format!("/guilds/{guild}"), json!({"features": ["DISCOVERABLE"]})).await.ok();
    let voice = voice_channel(&people[0], &guild, "Voice").await;
    let mut gateways = Vec::new();
    for (i, guest) in people.iter().enumerate() {
        guest.put(&format!("/guilds/{guild}/members/@me"), json!({})).await.ok();
        // One address may only open so many at once.
        tokio::time::sleep(Duration::from_millis(if i < 28 { 0 } else { 2100 })).await;
        gateways.push(guest.connect().await);
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    println!("{PEOPLE} connected, nobody in voice: {:.1} MB", status("VmRSS"));
    let before = spent();
    let mut callers = Vec::new();
    for (one, gateway) in people.iter().zip(&mut gateways) {
        let way = ask(one, gateway, &guild, &voice).await;
        callers.push(match tunneled {
            true => Caller::tunneled(way).await,
            false => Caller::connect(way, Mode::Aes256Gcm, Manner::Honest).await,
        });
    }
    let all: Vec<_> = callers.iter().collect();
    together(&all).await;
    let changes = all[0].seen(|s| s.executed);
    println!(
        "all in voice after {changes} changes: {:.1} MB, {} ms of processor",
        status("VmRSS"),
        (spent().0 - before.0) * 10
    );
    let rate =
        |a: (u64, u64), b: (u64, u64)| ((b.0 - a.0) as f64 / SECONDS as f64, (b.1 - a.1) as f64 / SECONDS as f64);
    let quiet = spent();
    tokio::time::sleep(Duration::from_secs(SECONDS)).await;
    let (whole, thread) = rate(quiet, spent());
    println!("nobody talks: {whole:.2} % of a core, of which packets {thread:.2} %");
    let talking = spent();
    let heard = |who: &Caller| all[3..].iter().map(|c| c.heard(who.user)).sum::<usize>();
    let frames = SECONDS as u32 * 50;
    all[..3].iter().for_each(|c| c.order(Order::Talk(frames)));
    tokio::time::sleep(Duration::from_secs(SECONDS)).await;
    let (whole, thread) = rate(talking, spent());
    tokio::time::sleep(Duration::from_secs(2)).await;
    let arrived = all[..3].iter().map(|c| heard(c)).sum::<usize>() as f64 / (3 * frames as usize * (PEOPLE - 3)) as f64;
    println!(
        "3 talk: {whole:.2} % of a core, of which packets {thread:.2} %; {:.1} MB, {:.1} at most",
        status("VmRSS"),
        status("VmHWM")
    );
    println!("{:.2} % of the sound arrived", arrived * 100.);
    let mut delays: Vec<_> = all.iter().flat_map(|c| c.seen(|s| s.delays.clone())).collect();
    delays.sort();
    let part = |hundredth: usize| delays[(delays.len() - 1) * hundredth / 100];
    println!("tunnels: {tunneled}; delay {:?} for half, {:?} for 99 %, {:?} at most", part(50), part(99), part(100));
}

/// Whoever changes what they say of themselves all the time wears out neither the others nor what
/// is kept for someone who is cut: they would have to join again.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_says_too_much_cuts_nobody() {
    let mut p = Party::of(start(), 3).await;
    let (a, b) = (p.join(0).await, p.join(1).await);
    together(&[&a, &b]).await;
    let way = p.ask(2).await;
    let mut socket = way.open().await;
    send(&mut socket, ClientMessage::Identify(way.identify())).await;
    assert!(matches!(next_json(&mut socket).await, Some((ServerMessage::Ready(_), None))));
    let data = ProtocolData { mode: Mode::Aes256Gcm.name().into(), ..Default::default() };
    let chosen = SelectProtocol { protocol: "udp".into(), data, codecs: Vec::new() };
    send(&mut socket, ClientMessage::SelectProtocol(chosen)).await;
    a.until("the noisy one", |s| s.people.len() == 2).await;
    a.order(Order::Cut(Duration::from_secs(2)));
    tokio::time::sleep(Duration::from_millis(200)).await;
    for i in 0..580 {
        let speaking = if i % 2 == 0 { SpeakingFlags::MICROPHONE } else { SpeakingFlags::empty() };
        send(&mut socket, ClientMessage::Speaking(Speaking { speaking, ..Default::default() })).await;
    }
    a.until("resumed", |s| s.resumed == 1 || s.closed.is_some()).await;
    assert_eq!(a.seen(|s| (s.resumed, s.closed)), (1, None));
    assert!(a.seen(|s| s.replayed) < 100);
    all_hear(&[&a, &b], 10).await;
}

/// Without a token, nobody learns who is in a channel. Nor do members, for one they do not see.
#[tokio::test(flavor = "multi_thread")]
async fn who_is_in_a_channel_is_not_told_to_anybody() {
    let mut p = Party::of(start(), 3).await;
    let way = p.ask(0).await;
    let mut codes = Vec::new();
    for user in [way.user, p.people[1].id.parse().unwrap()] {
        let mut socket = way.open().await;
        let hello = Identify {
            user_id: turbocord_model::Snowflake(user),
            token: turbocord_model::Secret::new("x"),
            ..way.identify()
        };
        send(&mut socket, ClientMessage::Identify(hello)).await;
        codes.push(closed(&mut socket).await);
    }
    assert_eq!(codes, [close::AUTHENTICATION_FAILED; 2]);

    let everyone = json!({"type": 0, "allow": "0", "deny": "1024"});
    p.people[0].put(&format!("/channels/{}/permissions/{}", p.voice, p.guild), everyone).await.ok();
    let there = p.moderate(1, 0, json!({"mute": true})).await;
    let away = p.moderate(1, 2, json!({"mute": true})).await;
    assert_eq!((there.status, there.body), (away.status, away.body));
}

/// Going to a channel of another guild leaves the first one, for those who see only one of them too.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_shown_in_two_guilds() {
    let mut p = Party::of(start(), 3).await;
    let (second, _) = p.people[0].guild("Elsewhere").await;
    let other = voice_channel(&p.people[0], &second, "Cellar").await;
    p.ask(0).await;
    assert_eq!(p.state(1, 0).await["channel_id"], json!(p.voice));
    ask(&p.people[0], &mut p.gateways[0], &second, &other).await;
    let state = p.state(1, 0).await;
    assert_eq!((&state["channel_id"], &state["guild_id"]), (&json!(null), &json!(p.guild)));
}

/// Leaving and coming back does not end what a moderator decided, no more than a timeout.
#[tokio::test(flavor = "multi_thread")]
async fn silence_waits_for_those_who_left() {
    let mut p = Party::of(start(), 2).await;
    let member = format!("/guilds/{}/members/{}", p.guild, p.people[1].id);
    p.ask(1).await;
    for (decided, leaves) in [((true, false), true), ((false, true), false), ((false, false), true)] {
        let _ = p.moderate(0, 1, json!({"mute": decided.0, "deaf": decided.1})).await.ok();
        if leaves {
            p.people[1].delete(&format!("/users/@me/guilds/{}", p.guild)).await.ok();
        } else {
            p.people[0].delete(&member).await.ok();
        }
        assert_eq!(p.people[0].get(&member).await.status, 404);
        p.people[0].invite(&p.voice, &p.people[1]).await;
        while p.state(0, 1).await["channel_id"] != json!(null) {}
        p.ask(1).await;
        let back = p.state(0, 1).await;
        assert_eq!((&back["mute"], &back["deaf"]), (&json!(decided.0), &json!(decided.1)));
        assert_eq!(p.people[0].get(&member).await.ok()["communication_disabled_until"], json!(null));
    }
}

/// A new guild can be talked in at once, unless voice is off.
#[tokio::test]
async fn a_new_guild_has_a_channel_to_talk() {
    for enabled in [true, false] {
        let server = TestServer::with(|c| (c.voice.port, c.voice.enabled) = (Some(0), enabled));
        let alice = server.user("alice").await;
        let (guild, text) = alice.guild("Home").await;
        let channels = alice.get(&format!("/guilds/{guild}/channels")).await.ok();
        let kinds: Vec<_> = channels.as_array().unwrap().iter().map(|c| (&c["name"], &c["type"])).collect();
        let expected = json!([["Text", 4], ["general", 0], ["Voice", 4], ["General", 2]]);
        let expected = expected.as_array().unwrap().iter().map(|c| (&c[0], &c[1]));
        assert_eq!(kinds, expected.take(if enabled { 4 } else { 2 }).collect::<Vec<_>>());
        assert_eq!(channels[1]["id"], json!(text));
        if enabled {
            assert_eq!(channels[3]["parent_id"], channels[2]["id"]);
        }
    }
}
