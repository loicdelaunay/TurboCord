//! Calls in private conversations and groups.

use crate::{caller::*, harness::*};
use serde_json::{Value, json};
use turbocord_model::voice::close;
use turbocord_rtp::Mode;

const LEAVE: fn() -> Value = || json!({"guild_id": null, "channel_id": null});

fn start(ring_seconds: u32) -> TestServer {
    TestServer::with(|c| {
        c.voice.port = Some(0);
        c.voice.ring_seconds = ring_seconds;
    })
}

async fn befriend(a: &Client, b: &Client) {
    a.put(&format!("/users/@me/relationships/{}", b.id), json!({})).await.ok();
    b.put(&format!("/users/@me/relationships/{}", a.id), json!({})).await.ok();
}

/// People who are friends of the first one.
async fn friends(server: &TestServer, names: &[&str]) -> Vec<Client> {
    let mut people = Vec::new();
    for name in names {
        people.push(server.user(name).await);
    }
    let (_, channel) = people[0].guild("Home").await;
    for other in &people[1..] {
        people[0].invite(&channel, other).await;
        befriend(&people[0], other).await;
    }
    people
}

async fn conversation(a: &Client, others: &[&Client]) -> String {
    let ids: Vec<_> = others.iter().map(|o| &o.id).collect();
    a.post("/users/@me/channels", json!({"recipients": ids})).await.ok()["id"].as_str().unwrap().to_owned()
}

async fn ring(by: &Client, channel: &str) -> Reply {
    by.post(&format!("/channels/{channel}/call/ring"), json!({"recipients": null})).await
}

async fn stop_ringing(by: &Client, channel: &str, whom: Value) -> Reply {
    by.post(&format!("/channels/{channel}/call/stop-ringing"), json!({"recipients": whom})).await
}

async fn last_message(by: &Client, channel: &str) -> Value {
    by.get(&format!("/channels/{channel}/messages?limit=1")).await.ok()[0].take()
}

/// What was received so far, but for who comes and goes.
async fn drain(gateway: &mut Gateway) -> Vec<Value> {
    let mut events = gateway.drain().await;
    events.retain(|e| e["t"] != "PRESENCE_UPDATE" && e["t"] != "SESSIONS_REPLACE");
    events
}

fn names(events: &[Value]) -> Vec<&str> {
    events.iter().filter_map(|e| e["t"].as_str()).collect()
}

fn about_calls(events: &[Value]) -> bool {
    names(events).iter().any(|n| n.starts_with("CALL") || n.starts_with("VOICE"))
}

#[tokio::test(flavor = "multi_thread")]
async fn two_people_call_each_other() {
    let server = start(30);
    let people = friends(&server, &["alice", "bob"]).await;
    let (alice, bob) = (&people[0], &people[1]);
    let (mut a, mut b) = (alice.connect().await, bob.connect().await);
    // Another device of the one who is called.
    let mut tablet = bob.connect().await;
    let dm = conversation(alice, &[bob]).await;
    assert_eq!(alice.get(&format!("/channels/{dm}/call")).await.ok(), json!({"ringable": true}));
    ring(alice, &dm).await.denied(400, 40032);

    let way = ask_private(alice, &mut a, &dm).await;
    let caller = Caller::connect(way, Mode::Aes256Gcm, Manner::Honest).await;
    // The conversation, which they never saw, then its message, then the call.
    let events = drain(&mut b).await;
    let said = ["CHANNEL_CREATE", "MESSAGE_CREATE", "CALL_CREATE", "VOICE_STATE_UPDATE"];
    assert_eq!(names(&events), said);
    let (message, call, state) = (&events[1]["d"], &events[2]["d"], &events[3]["d"]);
    assert_eq!((&message["type"], &message["call"]["participants"]), (&json!(3), &json!([alice.id])));
    assert_eq!(message["call"]["ended_timestamp"], Value::Null);
    assert_eq!((&call["message_id"], &call["ringing"]), (&message["id"], &json!([])));
    assert_eq!(call["voice_states"][0]["user_id"], alice.id);
    assert_eq!((&state["guild_id"], &state["channel_id"]), (&Value::Null, &json!(dm)));

    ring(alice, &dm).await.ok();
    for device in [&mut b, &mut tablet] {
        assert_eq!(device.expect("CALL_UPDATE").await["ringing"], json!([bob.id]));
    }
    // It rings already.
    ring(alice, &dm).await.ok();
    assert!(drain(&mut b).await.is_empty());

    let answered = ask_private(bob, &mut b, &dm).await;
    let events = drain(&mut tablet).await;
    // It stops there too, and says why.
    assert!(events.iter().any(|e| e["t"] == "CALL_UPDATE" && e["d"]["ringing"] == json!([])));
    assert!(events.iter().any(|e| e["t"] == "VOICE_STATE_UPDATE" && e["d"]["user_id"] == json!(bob.id)));
    let other = Caller::connect(answered, Mode::Aes256Gcm, Manner::Honest).await;
    together(&[&caller, &other]).await;
    all_hear(&[&caller, &other], 20).await;

    // The call goes on with one person, and ends with the last one.
    a.send(4, LEAVE()).await;
    assert_eq!(caller.closed().await, close::DISCONNECTED);
    drain(&mut b).await;
    assert_eq!(last_message(bob, &dm).await["call"]["ended_timestamp"], Value::Null);
    b.send(4, LEAVE()).await;
    let events = drain(&mut b).await;
    assert_eq!(names(&events), ["VOICE_STATE_UPDATE", "MESSAGE_UPDATE", "CALL_DELETE"]);
    let told = &events[1]["d"]["call"];
    assert_eq!(told["participants"], json!([alice.id, bob.id]));
    assert!(told["ended_timestamp"].is_string());
    assert_eq!(&last_message(alice, &dm).await["call"], told);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_is_refused_missed_or_given_up() {
    let server = start(1);
    let people = friends(&server, &["alice", "bob"]).await;
    let (alice, bob) = (&people[0], &people[1]);
    let (mut a, mut b) = (alice.connect().await, bob.connect().await);
    let mut tablet = bob.connect().await;
    let dm = conversation(alice, &[bob]).await;
    ask_private(alice, &mut a, &dm).await;
    let ringing = json!([bob.id]);
    ring(alice, &dm).await.ok();
    assert_eq!(tablet.expect("CALL_UPDATE").await["ringing"], ringing);
    // On one device, for all.
    stop_ringing(bob, &dm, Value::Null).await.ok();
    assert_eq!(tablet.expect("CALL_UPDATE").await["ringing"], json!([]));
    // Nobody answers: it stops by itself, and the one who calls may still wait.
    ring(alice, &dm).await.ok();
    assert_eq!(tablet.expect("CALL_UPDATE").await["ringing"], ringing);
    assert_eq!(tablet.expect("CALL_UPDATE").await["ringing"], json!([]));
    drain(&mut b).await;
    // The end of the first time, which was refused, came meanwhile without a word.
    stop_ringing(bob, &dm, Value::Null).await.ok();
    assert!(drain(&mut b).await.is_empty());
    // Given up: whoever is in the call may stop it for the others.
    ring(alice, &dm).await.ok();
    assert_eq!(b.expect("CALL_UPDATE").await["ringing"], ringing);
    stop_ringing(alice, &dm, json!([bob.id])).await.ok();
    assert_eq!(b.expect("CALL_UPDATE").await["ringing"], json!([]));
    a.send(4, LEAVE()).await;
    b.expect("CALL_DELETE").await;
    let missed = last_message(bob, &dm).await;
    assert_eq!(missed["call"]["participants"], json!([alice.id]));
    // Someone whose connection ends leaves too, and takes the ringing away.
    ask_private(alice, &mut a, &dm).await;
    ring(alice, &dm).await.ok();
    a.close().await;
    b.expect("CALL_DELETE").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn strangers_learn_nothing_and_disturb_nobody() {
    let server = start(30);
    let people = friends(&server, &["alice", "bob", "mallory"]).await;
    let (alice, bob, mallory) = (&people[0], &people[1], &people[2]);
    let mut a = alice.connect().await;
    let mut b = bob.connect().await;
    let mut m = mallory.connect().await;
    let dm = conversation(alice, &[bob]).await;
    let way = ask_private(alice, &mut a, &dm).await;
    ring(alice, &dm).await.ok();
    // Neither its events, nor its place, nor its existence.
    m.send(4, json!({"guild_id": null, "channel_id": dm})).await;
    m.send(13, json!({"channel_id": dm})).await;
    m.send(13, json!({"channel_id": "12"})).await;
    assert!(drain(&mut m).await.is_empty());
    for path in ["call/ring", "call/stop-ringing"] {
        let asked = json!({"recipients": [bob.id]});
        mallory.post(&format!("/channels/{dm}/{path}"), asked).await.denied(404, 10003);
    }
    mallory.get(&format!("/channels/{dm}/call")).await.denied(404, 10003);
    assert!(!about_calls(&mallory.connect_with_calls().await.1));
    // With the token of someone else, or for another channel than its own.
    let stolen = Way { user: mallory.id.parse().unwrap(), ..way.clone() };
    let mut socket = stolen.open().await;
    send(&mut socket, turbocord_model::voice::ClientMessage::Identify(stolen.identify())).await;
    assert_eq!(closed(&mut socket).await, close::AUTHENTICATION_FAILED);

    // Whoever is called decides for themselves only, and calls nobody else.
    stop_ringing(bob, &dm, json!([bob.id, alice.id])).await.denied(400, 40032);
    ring(bob, &dm).await.denied(400, 40032);
    drain(&mut b).await;
    let odd = json!({"recipients": [mallory.id, alice.id, "0"]});
    alice.post(&format!("/channels/{dm}/call/ring"), odd).await.ok();
    assert!(drain(&mut b).await.is_empty() && drain(&mut m).await.is_empty());
    alice.post(&format!("/channels/{dm}/call/ring"), json!({"recipients": "all"})).await.denied(400, 50035);

    // A channel of a guild is no conversation, whatever is said of it.
    let (guild, text) = mallory.guild("Elsewhere").await;
    mallory.get(&format!("/channels/{text}/call")).await.denied(400, 50024);
    ring(mallory, &text).await.denied(400, 50024);
    let made = mallory.post(&format!("/guilds/{guild}/channels"), json!({"name": "v", "type": 2})).await.ok();
    drain(&mut m).await;
    m.send(4, json!({"guild_id": null, "channel_id": made["id"]})).await;
    m.send(4, json!({"guild_id": guild, "channel_id": dm})).await;
    assert!(drain(&mut m).await.is_empty());

    // Calling again and again.
    let mut refused = 0;
    for _ in 0..8 {
        stop_ringing(alice, &dm, json!([bob.id])).await.ok();
        refused += u32::from(ring(alice, &dm).await.status == 429);
    }
    assert!(refused >= 4, "{refused}");
    let mut b = bob.connect().await;
    for _ in 0..10 {
        a.send(4, LEAVE()).await;
        a.send(4, json!({"guild_id": null, "channel_id": dm})).await;
    }
    drain(&mut a).await;
    let calls = names(&drain(&mut b).await).iter().filter(|n| **n == "CALL_CREATE").count();
    assert!((1..=6).contains(&calls), "{calls}");
}

#[tokio::test(flavor = "multi_thread")]
async fn those_who_blocked_each_other_do_not_call() {
    let server = start(30);
    let people = friends(&server, &["alice", "bob", "carol"]).await;
    let (alice, bob, carol) = (&people[0], &people[1], &people[2]);
    let (mut a, mut b, mut c) = (alice.connect().await, bob.connect().await, carol.connect().await);
    let dm = conversation(alice, &[bob]).await;
    ask_private(alice, &mut a, &dm).await;
    ask_private(bob, &mut b, &dm).await;
    // During a call, it ends for both.
    let path = format!("/users/@me/relationships/{}", alice.id);
    bob.put(&path, json!({"type": 2})).await.ok();
    for gateway in [&mut a, &mut b] {
        gateway.expect("CALL_DELETE").await;
    }
    for (who, gateway) in [(alice, &mut a), (bob, &mut b)] {
        drain(gateway).await;
        assert_eq!(who.get(&format!("/channels/{dm}/call")).await.ok(), json!({"ringable": false}));
        gateway.send(4, json!({"guild_id": null, "channel_id": dm})).await;
        assert!(drain(gateway).await.is_empty());
    }
    // In a group, one is not disturbed by whom one blocked. The others are.
    bob.delete(&path).await.ok();
    befriend(alice, bob).await;
    let group = conversation(alice, &[bob, carol]).await;
    bob.put(&path, json!({"type": 2})).await.ok();
    ask_private(alice, &mut a, &group).await;
    drain(&mut c).await;
    ring(alice, &group).await.ok();
    assert_eq!(c.expect("CALL_UPDATE").await["ringing"], json!([carol.id]));
    ask_private(carol, &mut c, &group).await;
    drain(&mut b).await;
    carol.post(&format!("/channels/{group}/call/ring"), json!({"recipients": [bob.id]})).await.ok();
    assert_eq!(b.expect("CALL_UPDATE").await["ringing"], json!([bob.id]));
}

/// Anybody of the same guild may write to someone, who then decides whether they know them.
#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_may_write_but_does_not_ring() {
    let server = start(30);
    let (alice, mallory) = (server.user("alice").await, server.user("mallory").await);
    let (_, channel) = alice.guild("Home").await;
    alice.invite(&channel, &mallory).await;
    let (mut a, mut m) = (alice.connect().await, mallory.connect().await);
    let dm = conversation(&mallory, &[&alice]).await;
    assert_eq!(mallory.get(&format!("/channels/{dm}/call")).await.ok(), json!({"ringable": false}));
    ask_private(&mallory, &mut m, &dm).await;
    ring(&mallory, &dm).await.denied(403, 50007);
    assert!(drain(&mut a).await.iter().all(|e| e["t"] != "CALL_UPDATE"), "it rang");
    // She answered once: they know each other.
    alice.post(&format!("/channels/{dm}/messages"), json!({"content": "Who are you?"})).await.ok();
    assert_eq!(mallory.get(&format!("/channels/{dm}/call")).await.ok(), json!({"ringable": true}));
    ring(&mallory, &dm).await.ok();
    assert_eq!(a.expect("CALL_UPDATE").await["ringing"], json!([alice.id]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_changes_during_its_call() {
    let server = start(30);
    let people = friends(&server, &["alice", "bob", "carol", "dave"]).await;
    let mut gateways = Vec::new();
    for one in &people {
        gateways.push(one.connect().await);
    }
    let [alice, bob, carol, dave] = &people[..] else { unreachable!() };
    let [a, b, c, d] = &mut gateways[..] else { unreachable!() };
    let group = conversation(alice, &[bob, carol]).await;
    let first = Caller::connect(ask_private(alice, a, &group).await, Mode::Aes256Gcm, Manner::Honest).await;
    let second = Caller::connect(ask_private(bob, b, &group).await, Mode::Aes256Gcm, Manner::Honest).await;
    let third = Caller::connect(ask_private(carol, c, &group).await, Mode::Aes256Gcm, Manner::Honest).await;
    together(&[&first, &second, &third]).await;
    assert!(!about_calls(&drain(d).await));

    // Whoever comes into the group hears of its call, without being called.
    alice.put(&format!("/channels/{group}/recipients/{}", dave.id), json!({})).await.ok();
    let events = drain(d).await;
    let at = |name: &str| events.iter().position(|e| e["t"] == name).unwrap();
    assert!(at("CHANNEL_CREATE") < at("CALL_CREATE"));
    let call = &events[at("CALL_CREATE")]["d"];
    assert_eq!((&call["ringing"], call["voice_states"].as_array().unwrap().len()), (&json!([]), 3));
    // Whoever leaves it leaves the call, and hears no more of it.
    alice.delete(&format!("/channels/{group}/recipients/{}", carol.id)).await.ok();
    assert_eq!(third.closed().await, close::CALL_ENDED);
    let events = drain(c).await;
    let gone = events.iter().position(|e| e["t"] == "CHANNEL_DELETE").unwrap();
    let after: Vec<_> = events[gone + 1..].iter().filter(|e| e["t"].is_string()).collect();
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!((&after[0]["d"]["user_id"], &after[0]["d"]["channel_id"]), (&json!(carol.id), &Value::Null));
    together(&[&first, &second]).await;
    all_hear(&[&first, &second], 10).await;
    ring(alice, &group).await.ok();
    assert_eq!(d.expect("CALL_UPDATE").await["ringing"], json!([dave.id]));
    assert!(!about_calls(&drain(c).await));
    carol.get(&format!("/channels/{group}/call")).await.denied(404, 10003);
    c.send(4, json!({"guild_id": null, "channel_id": group})).await;
    assert!(drain(c).await.is_empty());
    // Called, then out of the group.
    dave.delete(&format!("/channels/{group}")).await.ok();
    assert_eq!(b.expect("CALL_UPDATE").await["ringing"], json!([dave.id]));
    assert_eq!(b.expect("CALL_UPDATE").await["ringing"], json!([]));

    // From a call to the channel of a guild: those who only see the one are told of the other.
    let home = alice.get("/users/@me/guilds").await.ok()[0]["id"].as_str().unwrap().to_owned();
    let made = alice.post(&format!("/guilds/{home}/channels"), json!({"name": "v", "type": 2})).await.ok();
    drain(b).await;
    ask(bob, b, &home, made["id"].as_str().unwrap()).await;
    assert_eq!(second.closed().await, close::DISCONNECTED);
    drain(a).await;
    ask_private(bob, b, &group).await;
    let states: Vec<_> = drain(a).await.into_iter().filter(|e| e["t"] == "VOICE_STATE_UPDATE").collect();
    let places: Vec<_> = states.iter().map(|e| (&e["d"]["guild_id"], &e["d"]["channel_id"])).collect();
    assert_eq!(places, [(&json!(home), &Value::Null), (&Value::Null, &json!(group))]);
    assert!(drain(c).await.iter().all(|e| e["d"]["channel_id"] != json!(group)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_starts_hears_of_the_calls_going_on() {
    let data = tempfile::tempdir().unwrap();
    let at = |path: &std::path::Path| {
        TestServer::with(|c| {
            c.voice.port = Some(0);
            c.data_dir = path.to_owned();
        })
    };
    let server = at(data.path());
    let people = friends(&server, &["alice", "bob"]).await;
    let (alice, bob) = (&people[0], &people[1]);
    let dm = conversation(alice, &[bob]).await;
    let mut a = alice.connect().await;
    ask_private(alice, &mut a, &dm).await;
    ring(alice, &dm).await.ok();
    let (mut b, events) = bob.connect_with_calls().await;
    assert_eq!(names(&events)[..2], ["CALL_CREATE", "READY_SUPPLEMENTAL"]);
    let call = &events[0]["d"];
    assert_eq!((&call["channel_id"], &call["ringing"]), (&json!(dm), &json!([bob.id])));
    assert_eq!(call["voice_states"][0]["user_id"], alice.id);
    // The others ask.
    let mut old = bob.connect().await;
    assert!(!about_calls(&drain(&mut old).await));
    old.send(13, json!({"channel_id": dm})).await;
    assert_eq!(old.expect("CALL_CREATE").await["ringing"], json!([bob.id]));
    // Closing the conversation is no answer for the one who calls, but it does not ring any more.
    bob.delete(&format!("/channels/{dm}")).await.ok();
    assert_eq!(b.expect("CALL_UPDATE").await["ringing"], json!([]));
    ask_private(bob, &mut b, &dm).await;

    // A server that stops ends its calls, and one that was cut ends them when it is back.
    server.stop().await;
    let file = rusqlite::Connection::open(data.path().join("turbocord.db")).unwrap();
    for cut in [false, true] {
        if cut {
            assert_eq!(file.execute("UPDATE calls SET ended = NULL", []).unwrap(), 1);
        }
        let server = at(data.path());
        let bob = server.login("bob").await;
        let call = last_message(&bob, &dm).await["call"].take();
        assert_eq!(call["participants"], json!([alice.id, bob.id]));
        assert!(call["ended_timestamp"].is_string());
        server.stop().await;
    }
}
