use crate::harness::*;
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};

#[tokio::test]
async fn a_program_writes_through_a_webhook() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    let mut b = bob.connect().await;

    let hooks = format!("/channels/{channel}/webhooks");
    bob.post(&hooks, json!({"name": "Mine"})).await.denied(403, 50013);
    bob.get(&hooks).await.denied(403, 50013);
    let hook = alice.post(&hooks, json!({"name": "CI", "avatar": crate::administration::image(9)})).await.ok();
    let id = hook["id"].as_str().unwrap();
    let url = hook["url"].as_str().unwrap();
    assert!(url.starts_with(&format!("{}/api/webhooks/{id}/", server.url)));

    // Without any account.
    let robot = server.anonymous();
    // Knowing its number is not enough to use up what it may send.
    for _ in 0..6 {
        let wrong = robot.http().post(format!("{}/api/webhooks/{id}/nope", server.url)).json(&json!({"content": "x"}));
        robot.reply(wrong).await.denied(401, 50027);
    }
    let send = |query: &str, body: Value| robot.reply(robot.http().post(format!("{url}{query}")).json(&body));
    let embeds = json!([{"title": "Failed", "image": {"url": "https://tracker/x.png"}}]);
    let ping = format!("done <@{}>", bob.id);
    assert_eq!(send("", json!({"content": ping, "embeds": embeds})).await.status, 204);
    let seen = b.expect("MESSAGE_CREATE").await;
    assert_eq!((&seen["author"]["username"], &seen["author"]["bot"]), (&json!("CI"), &json!(true)));
    assert_eq!((&seen["author"]["id"], &seen["webhook_id"]), (&json!(id), &json!(id)));
    assert_eq!((&seen["embeds"][0]["title"], &seen["embeds"][0]["image"]), (&json!("Failed"), &json!(null)));
    assert_eq!(seen["mentions"][0]["id"], bob.id);
    let quiet = json!({"content": ping, "allowed_mentions": {"parse": []}, "username": "Night CI"});
    let sent = send("?wait=true", quiet).await.ok();
    assert_eq!((&sent["author"]["username"], &sent["mentions"]), (&json!("Night CI"), &json!([])));
    send("", json!({"content": " "})).await.denied(400, 50006);

    // Its creator did not write any of it: it is unread, and cannot be edited.
    let state = |client: &Client| {
        let client = client.clone();
        let channel = channel.clone();
        async move {
            let ready = client.connect().await.ready;
            let states = ready["read_state"]["entries"].as_array().unwrap().clone();
            states.into_iter().find(|s| s["id"] == channel)
        }
    };
    assert_eq!(state(&bob).await.unwrap()["mention_count"], 1);
    assert!(state(&alice).await.is_none());
    let message = format!("/channels/{channel}/messages/{}", sent["id"].as_str().unwrap());
    alice.patch(&message, json!({"content": "mine"})).await.denied(403, 50005);
    let by = format!("/guilds/{guild}/messages/search?author_id={}", alice.id);
    assert_eq!(alice.get(&by).await.ok()["total_results"], 0);

    // Files, and a thread of the channel.
    let form = Form::new()
        .text("payload_json", json!({"content": "log"}).to_string())
        .part("files[0]", Part::bytes(b"it broke".to_vec()).file_name("log.txt"));
    let sent = robot.reply(robot.http().post(format!("{url}?wait=true")).multipart(form)).await.ok();
    assert_eq!(sent["attachments"][0]["filename"], "log.txt");
    let thread = alice.post(&format!("{message}/threads"), json!({"name": "why"})).await.ok();
    let sent = send(&format!("?wait=true&thread_id={}", thread["id"].as_str().unwrap()), json!({"content": "a"})).await;
    assert_eq!(sent.ok()["channel_id"], thread["id"]);
    // Five at once, no more.
    let elsewhere = send(&format!("?thread_id={guild}"), json!({"content": "a"})).await;
    assert_eq!(elsewhere.status, 429);

    let wrong = robot.http().get(format!("{}/api/webhooks/{id}/{}", server.url, "0".repeat(64)));
    robot.reply(wrong).await.denied(401, 50027);
    let shown = robot.reply(robot.http().get(url)).await.ok();
    assert_eq!((&shown["name"], &shown["user"]), (&json!("CI"), &json!(null)));
}

#[tokio::test]
async fn webhooks_are_managed_where_they_are_seen() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    // MANAGE_WEBHOOKS
    let role = json!({"name": "Bots", "permissions": (1u64 << 29).to_string()});
    let role = alice.post(&format!("/guilds/{guild}/roles"), role).await.ok();
    let role = role["id"].as_str().unwrap();
    alice.put(&format!("/guilds/{guild}/members/{}/roles/{role}", bob.id), json!({})).await.ok();
    let hidden =
        json!({"name": "hidden", "permission_overwrites": [{"id": guild, "type": 0, "allow": "0", "deny": "1024"}]});
    let category = json!({"name": "Rooms", "type": 4});
    let category = alice.post(&format!("/guilds/{guild}/channels"), category).await.ok()["id"].clone();
    let hidden = alice.post(&format!("/guilds/{guild}/channels"), hidden).await.ok()["id"].as_str().unwrap().to_owned();
    let secret = alice.post(&format!("/channels/{hidden}/webhooks"), json!({"name": "secret"})).await.ok();
    let secret = secret["id"].as_str().unwrap();
    let hook = bob.post(&format!("/channels/{channel}/webhooks"), json!({"name": "Open"})).await.ok();
    let path = format!("/webhooks/{}", hook["id"].as_str().unwrap());

    let listed = bob.get(&format!("/guilds/{guild}/webhooks")).await.ok();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(alice.get(&format!("/guilds/{guild}/webhooks")).await.ok().as_array().unwrap().len(), 2);
    bob.get(&format!("/webhooks/{secret}")).await.denied(404, 10015);
    bob.delete(&format!("/webhooks/{secret}")).await.denied(404, 10015);
    bob.patch(&path, json!({"channel_id": hidden})).await.denied(404, 10003);
    alice.patch(&path, json!({"channel_id": category})).await.denied(400, 50008);
    let mut a = alice.connect().await;
    let edited = bob.patch(&path, json!({"name": "Renamed", "avatar": crate::administration::image(1)})).await.ok();
    assert_eq!((&edited["name"], &edited["token"]), (&json!("Renamed"), &hook["token"]));
    assert_eq!(a.expect("WEBHOOKS_UPDATE").await["channel_id"], channel);
    assert_eq!(alice.patch(&path, json!({"channel_id": hidden})).await.ok()["channel_id"], hidden);
    alice.delete(&path).await.ok();
    alice.get(&path).await.denied(404, 10015);
    let log = alice.get(&format!("/guilds/{guild}/audit-logs")).await.ok();
    let actions: Vec<_> =
        log["audit_log_entries"].as_array().unwrap().iter().map(|e| e["action_type"].clone()).collect();
    assert_eq!(actions[..4], [52, 51, 51, 50]);
    let token = hook["token"].as_str().unwrap();
    assert!(!log.to_string().contains(token));
}
