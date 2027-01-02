use crate::harness::*;
use serde_json::{Value, json};

async fn friends(server: &TestServer, a: &Client, b: &Client) {
    let _ = server;
    let name = b.get("/users/@me").await.ok()["username"].clone();
    a.post("/users/@me/relationships", json!({"username": name})).await.ok();
    b.put(&format!("/users/@me/relationships/{}", a.id), json!({})).await.ok();
}

#[tokio::test]
async fn friend_requests_and_blocking() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (mut a, mut b) = (alice.connect().await, bob.connect().await);
    alice.post("/users/@me/relationships", json!({"username": "nobody"})).await.denied(400, 80004);
    alice.post("/users/@me/relationships", json!({"username": "alice"})).await.denied(400, 80003);
    alice.post("/users/@me/relationships", json!({"username": "bob"})).await.ok();
    assert_eq!(a.expect("RELATIONSHIP_ADD").await["type"], 4);
    let request = b.expect("RELATIONSHIP_ADD").await;
    assert_eq!((&request["type"], &request["user"]["username"]), (&json!(3), &json!("alice")));
    bob.put(&format!("/users/@me/relationships/{}", alice.id), json!({})).await.ok();
    assert_eq!(a.expect("RELATIONSHIP_ADD").await["type"], 1);
    assert_eq!(a.expect("PRESENCE_UPDATE").await["status"], "online");

    let dm = alice.post("/users/@me/channels", json!({"recipients": [bob.id]})).await.ok();
    let dm = dm["id"].as_str().unwrap();
    bob.put(&format!("/users/@me/relationships/{}", alice.id), json!({"type": 2})).await.ok();
    assert_eq!(a.expect("RELATIONSHIP_REMOVE").await["id"], bob.id);
    alice.post(&format!("/channels/{dm}/messages"), json!({"content": "?"})).await.denied(403, 50007);
    alice.post("/users/@me/relationships", json!({"username": "bob"})).await.denied(400, 80000);
    bob.delete(&format!("/users/@me/relationships/{}", alice.id)).await.ok();
    assert_eq!(bob.get("/users/@me/relationships").await.ok(), json!([]));

    bob.put(&format!("/users/@me/notes/{}", alice.id), json!({"note": "met online"})).await.ok();
    assert_eq!(bob.get("/users/@me/notes").await.ok()[&alice.id], "met online");
    assert_eq!(alice.get("/users/@me/notes").await.ok(), json!({}));
}

#[tokio::test]
async fn direct_conversations() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    friends(&server, &alice, &bob).await;
    let mut b = bob.connect().await;
    assert_eq!(b.ready["private_channels"], json!([]));
    let open = async || alice.post("/users/@me/channels", json!({"recipients": [bob.id]})).await.ok();
    let dm = open().await;
    assert_eq!(dm["recipients"][0]["id"], bob.id);
    let dm = dm["id"].as_str().unwrap();
    assert_eq!(open().await["id"], dm, "the same conversation");
    alice.say(dm, "psst").await;
    assert_eq!(b.expect("CHANNEL_CREATE").await["recipients"][0]["id"], alice.id);
    assert_eq!(b.expect("MESSAGE_CREATE").await["content"], "psst");
    let ready = bob.connect().await.ready;
    assert_eq!(ready["private_channels"][0]["recipient_ids"], json!([alice.id]));
    assert_eq!(ready["users"][0]["username"], "alice");
    let unread = ready["read_state"]["entries"].as_array().unwrap().iter().find(|e| e["id"] == dm).unwrap();
    assert_eq!(unread["mention_count"], 1);

    let eve = server.user("eve").await;
    eve.get(&format!("/channels/{dm}/messages")).await.denied(404, 10003);
    // Closed, it comes back with the next message.
    bob.delete(&format!("/channels/{dm}")).await.ok();
    assert_eq!(bob.get("/users/@me/channels").await.ok(), json!([]));
    alice.say(dm, "still there?").await;
    assert_eq!(bob.get("/users/@me/channels").await.ok()[0]["id"], dm);
}

#[tokio::test]
async fn group_conversations() {
    let server = TestServer::start();
    let (alice, bob, carol) = (server.user("alice").await, server.user("bob").await, server.user("carol").await);
    friends(&server, &alice, &bob).await;
    let create = json!({"recipients": [bob.id, carol.id]});
    alice.post("/users/@me/channels", create.clone()).await.denied(403, 50007);
    friends(&server, &alice, &carol).await;
    let mut c = carol.connect().await;
    let group = alice.post("/users/@me/channels", create).await.ok()["id"].as_str().unwrap().to_owned();
    assert_eq!(c.expect("CHANNEL_CREATE").await["recipients"].as_array().unwrap().len(), 2);
    alice.patch(&format!("/channels/{group}"), json!({"name": "Trip"})).await.ok();
    assert_eq!(c.expect("CHANNEL_UPDATE").await["name"], "Trip");

    let called = |who: &Client| format!("/channels/{group}/recipients/{}", who.id);
    alice.put(&called(&bob), json!({"nick": "Captain"})).await.ok();
    assert_eq!(c.expect("CHANNEL_UPDATE").await["nicks"], json!([{"id": bob.id, "nick": "Captain"}]));
    bob.put(&called(&carol), json!({"nick": "X"})).await.denied(403, 50013);
    assert_eq!(carol.connect().await.ready["private_channels"][0]["nicks"][0]["nick"], "Captain");
    bob.put(&called(&bob), json!({"nick": null})).await.ok();
    assert_eq!(c.expect("CHANNEL_UPDATE").await["nicks"], json!(null));

    bob.delete(&format!("/channels/{group}/recipients/{}", carol.id)).await.denied(403, 50013);
    alice.delete(&format!("/channels/{group}/recipients/{}", carol.id)).await.ok();
    assert_eq!(c.expect("CHANNEL_DELETE").await["id"], group);
    carol.get(&format!("/channels/{group}")).await.denied(404, 10003);
    bob.patch(&format!("/channels/{group}"), json!({"owner": bob.id})).await.denied(403, 50013);
    alice.delete(&format!("/channels/{group}")).await.ok();
    assert_eq!(bob.get(&format!("/channels/{group}")).await.ok()["owner_id"], bob.id);
}

#[tokio::test]
async fn notification_settings_are_kept() {
    let server = TestServer::start();
    let alice = server.user("alice").await;
    let (guild, channel) = alice.guild("Home").await;
    let mut a = alice.connect().await;
    let path = format!("/users/@me/guilds/{guild}/settings");
    let overrides = json!({&channel: {"message_notifications": 2, "muted": true}});
    alice.patch(&path, json!({"suppress_everyone": true, "channel_overrides": overrides})).await.ok();
    let changed = a.expect("USER_GUILD_SETTINGS_UPDATE").await;
    assert_eq!(changed["channel_overrides"][0]["channel_id"], channel);
    alice.patch(&path, json!({"muted": true})).await.ok();
    let ready = alice.connect().await.ready;
    let kept: &Value = &ready["user_guild_settings"]["entries"][0];
    assert_eq!((&kept["muted"], &kept["suppress_everyone"]), (&json!(true), &json!(true)));
    assert_eq!(kept["channel_overrides"][0]["muted"], true);
    alice.patch("/users/@me/guilds/1/settings", json!({"muted": true})).await.denied(404, 10004);

    // A mute with an end says when, to the devices that connect later too.
    let end = json!({"end_time": "2999-01-01T00:00:00.000000+00:00", "selected_time_window": 3600});
    alice.patch(&path, json!({"channel_overrides": {&channel: {"mute_config": end}}})).await.ok();
    let ready = alice.connect().await.ready;
    assert_eq!(ready["user_guild_settings"]["entries"][0]["channel_overrides"][0]["mute_config"], end);

    // A mute whose end has passed no longer applies.
    let ended = json!({"muted": true, "mute_config": {"end_time": "2020-01-01T00:00:00.000Z"}});
    let changed = alice.patch(&path, ended).await.ok();
    assert_eq!((&changed["muted"], &changed["suppress_everyone"]), (&json!(false), &json!(true)));

    alice.patch("/users/@me/settings", json!({"status": "dnd", "guild_folders": [{"guild_ids": [guild]}]})).await.ok();
    assert_eq!(a.expect("USER_SETTINGS_UPDATE").await["status"], "dnd");
    alice.patch("/users/@me/settings", json!({"status": "idle"})).await.ok();
    let kept = alice.get("/users/@me/settings").await.ok();
    assert_eq!((&kept["status"], &kept["guild_folders"][0]["guild_ids"][0]), (&json!("idle"), &json!(guild)));

    let proto = json!({"settings": "CgIIAQ=="});
    alice.patch("/users/@me/settings-proto/1", proto.clone()).await.ok();
    assert_eq!(alice.get("/users/@me/settings-proto/1").await.ok(), proto);
}

#[tokio::test]
async fn ignoring_someone_stays_between_us() {
    let server = TestServer::start();
    let (alice, bob, eve) = (server.user("alice").await, server.user("bob").await, server.user("eve").await);
    friends(&server, &alice, &bob).await;
    let dm = alice.post("/users/@me/channels", json!({"recipients": [bob.id]})).await.ok();
    let dm = dm["id"].as_str().unwrap();
    let (mut a, mut b) = (alice.connect().await, bob.connect().await);
    let route = format!("/users/@me/relationships/{}/ignore", bob.id);
    alice.delete(&route).await.denied(404, 10013);
    alice.put(&route, json!({})).await.ok();
    let told = a.expect("RELATIONSHIP_UPDATE").await;
    assert_eq!((&told["type"], &told["user_ignored"], &told["id"]), (&json!(1), &json!(true), &json!(bob.id)));

    // He can still write, and nothing tells him. She is not called.
    bob.say(dm, "hello?").await;
    assert_eq!(a.expect("MESSAGE_CREATE").await["content"], "hello?");
    let ready = alice.connect().await.ready;
    assert_eq!(ready["relationships"][0]["user_ignored"], true);
    let counted =
        ready["read_state"]["entries"].as_array().unwrap().iter().any(|e| e["id"] == dm && e["mention_count"] != 0);
    assert!(!counted, "{}", ready["read_state"]);

    // No longer friends, she still ignores him.
    bob.delete(&format!("/users/@me/relationships/{}", alice.id)).await.ok();
    assert_eq!(b.expect("RELATIONSHIP_REMOVE").await["id"], alice.id, "and nothing before");
    let told = a.expect("RELATIONSHIP_UPDATE").await;
    assert_eq!((&told["type"], &told["user_ignored"]), (&json!(0), &json!(true)));
    alice.delete(&format!("/users/@me/relationships/{}", bob.id)).await.denied(404, 10013);
    alice.delete(&route).await.ok();
    assert_eq!(a.expect("RELATIONSHIP_REMOVE").await["id"], bob.id);
    assert_eq!(alice.get("/users/@me/relationships").await.ok(), json!([]));

    // Nobody is found out this way.
    alice.put(&format!("/users/@me/relationships/{}/ignore", eve.id), json!({})).await.denied(404, 10013);
    alice.put(&format!("/users/@me/relationships/{}/ignore", alice.id), json!({})).await.denied(404, 10013);
}
