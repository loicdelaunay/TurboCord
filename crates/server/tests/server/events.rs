use crate::harness::*;
use serde_json::{Value, json};
use turbocord_model::Snowflake;

fn date(user: &Client, seconds: i64) -> String {
    // The clock of the server, read in an identifier it gave.
    let now = Snowflake(user.id.parse().unwrap()).timestamp_ms() as i64 / 1000;
    let date = time::OffsetDateTime::from_unix_timestamp(now + seconds).unwrap();
    date.format(&time::format_description::well_known::Rfc3339).unwrap()
}

#[tokio::test]
async fn events_are_planned_followed_and_cancelled() {
    let server = TestServer::start();
    let (alice, bob, mallory) = (server.user("alice").await, server.user("bob").await, server.user("mallory").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    let mut b = bob.connect().await;
    let events = format!("/guilds/{guild}/scheduled-events");
    let party = |start: i64, end: i64| {
        json!({"name": "Party", "privacy_level": 2, "entity_type": 3, "entity_metadata": {"location": "Garden"},
               "scheduled_start_time": date(&alice, start), "scheduled_end_time": date(&alice, end)})
    };
    bob.post(&events, party(3600, 7200)).await.denied(403, 50013);
    mallory.get(&events).await.denied(404, 10004);
    alice.post(&events, party(7200, 3600)).await.denied(400, 50035);
    alice.post(&events, party(-7200, -3600)).await.denied(400, 50035);
    alice.post(&events, json!({"name": "Party"})).await.denied(400, 50035);
    let mut voice = party(3600, 7200);
    voice["entity_type"] = json!(2);
    alice.post(&events, voice).await.denied(400, 50035);

    let event = alice.post(&events, party(3600, 7200)).await.ok();
    assert_eq!((&event["status"], &event["user_count"]), (&json!(1), &json!(1)), "its author will be there");
    let id = event["id"].as_str().unwrap();
    assert_eq!(b.expect("GUILD_SCHEDULED_EVENT_CREATE").await["entity_metadata"]["location"], "Garden");
    let path = format!("{events}/{id}");
    for _ in 0..2 {
        bob.put(&format!("{path}/users/@me"), json!({})).await.ok();
    }
    assert_eq!(b.expect("GUILD_SCHEDULED_EVENT_USER_ADD").await["user_id"], bob.id);
    assert_eq!(bob.get(&events).await.ok()[0]["user_count"], 2);
    let mine = bob.get(&format!("/users/@me/scheduled-events?guild_ids={guild}")).await.ok();
    assert_eq!(mine[0]["guild_scheduled_event_id"], id);
    assert_eq!(bob.get(&format!("{path}/users?after={}", alice.id)).await.ok()[0]["user"]["username"], "bob");
    bob.delete(&format!("{path}/users/@me")).await.ok();
    bob.patch(&path, json!({"name": "Mine"})).await.denied(403, 50013);
    assert_eq!(bob.connect().await.ready["guilds"][0]["guild_scheduled_events"][0]["name"], "Party");

    let edit = json!({"description": "Bring a cake", "image": crate::administration::image(50)});
    let edited = alice.patch(&path, edit).await.ok();
    let image = format!("{}/guild-events/{id}/{}.png", server.url, edited["image"].as_str().unwrap());
    assert_eq!(bob.http().get(&image).send().await.unwrap().status(), 200);
    alice.patch(&path, json!({"status": 3})).await.denied(400, 50035);
    assert_eq!(alice.patch(&path, json!({"status": 4})).await.ok()["status"], 4);
    alice.patch(&path, json!({"name": "Again"})).await.denied(400, 180000);
    assert_eq!(bob.get(&events).await.ok(), json!([]));

    // One that has begun, by the clock alone.
    let event = alice.post(&events, party(0, 3600)).await.ok();
    assert_eq!(event["status"], 2);
    let path = format!("{events}/{}", event["id"].as_str().unwrap());
    alice.delete(&path).await.ok();
    alice.get(&path).await.denied(404, 10070);
    let log = alice.get(&format!("/guilds/{guild}/audit-logs")).await.ok();
    let actions: Vec<Value> =
        log["audit_log_entries"].as_array().unwrap().iter().map(|e| e["action_type"].clone()).collect();
    assert_eq!(actions[..5], [102, 100, 101, 101, 100]);
}
