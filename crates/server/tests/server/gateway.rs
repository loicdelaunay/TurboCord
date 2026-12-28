use crate::harness::*;
use serde_json::json;

#[tokio::test]
async fn a_dropped_connection_resumes_where_it_stopped() {
    let server = TestServer::start();
    let alice = server.user("alice").await;
    let (_, channel) = alice.guild("Home").await;
    let mut first = alice.connect().await;
    alice.say(&channel, "seen").await;
    first.expect("MESSAGE_CREATE").await;
    let (session, seq) = (first.ready["session_id"].clone(), first.seq);
    drop(first);
    alice.say(&channel, "missed").await;

    let resume = |token: &str, seq| json!({"token": token, "session_id": session, "seq": seq});
    let token = alice.token.as_deref().unwrap();
    let mut second = Gateway::open(&server.url, "").await;
    second.send(6, resume(token, seq)).await;
    let missed = second.frame().await.unwrap();
    assert_eq!((&missed["d"]["content"], missed["s"].as_u64()), (&json!("missed"), Some(seq + 1)));
    assert_eq!(second.frame().await.unwrap()["t"], "RESUMED");
    alice.say(&channel, "live again").await;
    assert_eq!(second.expect("MESSAGE_CREATE").await["content"], "live again");

    // An unknown session has to start over, on the same connection.
    let mut third = Gateway::open(&server.url, "").await;
    third.send(6, json!({"token": token, "session_id": "nope", "seq": 1})).await;
    assert_eq!(third.frame().await.unwrap(), json!({"op": 9, "d": false}));
    third.send(2, json!({"token": token})).await;
    third.expect("READY").await;

    // Nor can someone else take a session over.
    let mallory = server.user("mallory").await;
    let mut fourth = Gateway::open(&server.url, "").await;
    fourth.send(6, resume(mallory.token.as_deref().unwrap(), seq)).await;
    assert_eq!(fourth.frame().await.unwrap()["op"], 9);

    // A deliberate close ends the session at once.
    second.close().await;
    let mut fifth = Gateway::open(&server.url, "").await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    fifth.send(6, resume(token, seq)).await;
    assert_eq!(fifth.frame().await.unwrap()["op"], 9);
}

#[tokio::test]
async fn compressed_streams_carry_the_same_events() {
    let server = TestServer::start();
    let alice = server.user("alice").await;
    let (_, channel) = alice.guild("Home").await;
    for compress in ["zlib-stream", "zstd-stream"] {
        let mut gateway = alice.connect_with(compress).await;
        for text in ["one", "two"] {
            alice.say(&channel, text).await;
            assert_eq!(gateway.expect("MESSAGE_CREATE").await["content"], text, "{compress}");
        }
    }
}

#[tokio::test]
async fn protocol_errors_close_with_the_right_code() {
    let server = TestServer::start();
    let alice = server.user("alice").await;
    let open = || Gateway::open(&server.url, "");
    let mut bad_token = open().await;
    bad_token.send(2, json!({"token": "nope"})).await;
    assert_eq!(bad_token.closed().await, 4004);
    let mut too_soon = open().await;
    too_soon.send(3, json!({})).await;
    assert_eq!(too_soon.closed().await, 4003);
    let mut twice = alice.connect().await;
    twice.send(2, json!({"token": alice.token})).await;
    assert_eq!(twice.closed().await, 4005);
    let mut flood = alice.connect().await;
    for _ in 0..121 {
        flood.send(99, json!(null)).await;
    }
    assert_eq!(flood.closed().await, 4008);
}

#[tokio::test]
async fn presences_and_member_lists() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    let role = alice.post(&format!("/guilds/{guild}/roles"), json!({"name": "Crew", "hoist": true})).await.ok();
    let role = role["id"].as_str().unwrap();
    alice.put(&format!("/guilds/{guild}/members/{}/roles/{role}", bob.id), json!({})).await.ok();

    let mut a = alice.connect().await;
    a.send(37, json!({"subscriptions": {&guild: {"channels": {&channel: [[0, 99]]}}}})).await;
    let list = a.expect("GUILD_MEMBER_LIST_UPDATE").await;
    assert_eq!((&list["id"], &list["member_count"]), (&json!("everyone"), &json!(2)));
    let ids = |list: &serde_json::Value| {
        let item = |i: &serde_json::Value| match i["group"]["id"].as_str() {
            Some(group) => group.to_owned(),
            None => i["member"]["user"]["username"].as_str().unwrap().to_owned(),
        };
        list["ops"][0]["items"].as_array().unwrap().iter().map(item).collect::<Vec<_>>()
    };
    assert_eq!(ids(&list), ["online", "alice", "offline", "bob"]);

    let mut b = bob.connect().await;
    let online = a.expect("PRESENCE_UPDATE").await;
    assert_eq!((&online["user"]["id"], &online["status"]), (&json!(bob.id), &json!("online")));
    let list = a.expect("GUILD_MEMBER_LIST_UPDATE").await;
    assert_eq!(ids(&list), [role, "bob", "online", "alice"]);

    b.send(3, json!({"status": "invisible", "since": 0, "activities": [], "afk": false})).await;
    assert_eq!(a.expect("PRESENCE_UPDATE").await["status"], "offline");
    b.send(3, json!({"status": "dnd", "since": 0, "activities": [{"name": "Custom", "type": 4, "state": "busy"}], "afk": false}))
        .await;
    let busy = a.expect("PRESENCE_UPDATE").await;
    assert_eq!((&busy["status"], &busy["activities"][0]["state"]), (&json!("dnd"), &json!("busy")));

    a.send(8, json!({"guild_id": guild, "query": "bo", "limit": 10, "presences": true, "nonce": "q"})).await;
    let chunk = a.expect("GUILD_MEMBERS_CHUNK").await;
    assert_eq!((&chunk["members"][0]["user"]["id"], &chunk["nonce"]), (&json!(bob.id), &json!("q")));
    assert_eq!(chunk["presences"][0]["status"], "dnd");
    b.close().await;
    assert_eq!(a.expect("PRESENCE_UPDATE").await["status"], "offline");
}

#[tokio::test]
async fn stopping_tells_clients_to_come_back() {
    let server = TestServer::start();
    let mut gateway = server.user("alice").await.connect().await;
    server.stop().await;
    // Not one of the codes that mean "give up".
    assert_eq!(gateway.closed().await, 4000);
}
