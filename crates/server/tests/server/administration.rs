//! The audit log, and what each member decides for one guild.

use crate::harness::*;
use base64::{Engine, prelude::BASE64_STANDARD};
use reqwest::Method;
use serde_json::{Value, json};

fn find<'a>(log: &'a Value, action: u64) -> &'a Value {
    let mut entries = log["audit_log_entries"].as_array().unwrap().iter();
    entries.find(|e| e["action_type"] == action).unwrap_or_else(|| panic!("no entry {action}: {log}"))
}

fn change(entry: &Value, key: &str) -> (Value, Value) {
    let found = entry["changes"].as_array().unwrap().iter().find(|c| c["key"] == key);
    let found = found.unwrap_or_else(|| panic!("no change of {key}: {entry}"));
    (found["old_value"].clone(), found["new_value"].clone())
}

#[tokio::test]
async fn every_action_is_in_the_audit_log() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    let mut a = alice.connect().await;
    let mut b = bob.connect().await;
    let at = |path: &str| format!("/guilds/{guild}{path}");
    let id = |v: Value| v["id"].as_str().unwrap().to_owned();

    alice.patch(&at(""), json!({"name": "Our home"})).await.ok();
    // Changing nothing is not an event.
    alice.patch(&at(""), json!({"name": "Our home"})).await.ok();
    let room = id(alice.post(&at("/channels"), json!({"name": "ideas"})).await.ok());
    alice.patch(&format!("/channels/{room}"), json!({"topic": "Yours"})).await.ok();
    let overwrite = format!("/channels/{room}/permissions/{}", bob.id);
    for deny in ["2048", "0"] {
        alice.put(&overwrite, json!({"type": 1, "allow": "0", "deny": deny})).await.ok();
    }
    alice.delete(&overwrite).await.ok();
    let role = id(alice.post(&at("/roles"), json!({"name": "Crew", "color": 255})).await.ok());
    alice.patch(&at(&format!("/roles/{role}")), json!({"hoist": true})).await.ok();
    let member = at(&format!("/members/{}", bob.id));
    alice.patch(&member, json!({"nick": "Bobby", "roles": [role]})).await.ok();
    alice.delete(&format!("{member}/roles/{role}")).await.ok();
    alice.delete(&at(&format!("/roles/{role}"))).await.ok();
    let said = id(bob.say(&channel, "spam").await);
    alice.put(&format!("/channels/{channel}/pins/{said}"), json!({})).await.ok();
    alice.delete(&format!("/channels/{channel}/pins/{said}")).await.ok();
    alice.delete(&format!("/channels/{channel}/messages/{said}")).await.ok();
    // Deleting one's own message concerns nobody.
    let own = id(alice.say(&channel, "oops").await);
    alice.delete(&format!("/channels/{channel}/messages/{own}")).await.ok();
    let more = [id(bob.say(&channel, "1").await), id(bob.say(&channel, "2").await)];
    alice.post(&format!("/channels/{channel}/messages/bulk-delete"), json!({"messages": more})).await.ok();
    alice.delete(&format!("/channels/{room}")).await.ok();
    let ban = at(&format!("/bans/{}", bob.id));
    let request = alice.http().request(Method::PUT, format!("{}/api/v9{ban}", server.url));
    let request = request.header("authorization", alice.token.as_ref().unwrap());
    alice.reply(request.header("x-audit-log-reason", "d%C3%A9j%C3%A0+vu").json(&json!({}))).await.ok();
    alice.delete(&ban).await.ok();

    let log = alice.get(&at("/audit-logs?limit=100")).await.ok();
    let count =
        |action: u64| log["audit_log_entries"].as_array().unwrap().iter().filter(move |e| e["action_type"] == action);
    assert_eq!(change(find(&log, 1), "name"), (json!("Home"), json!("Our home")));
    assert_eq!(count(1).count(), 1);
    assert_eq!(change(find(&log, 10), "name"), (json!(null), json!("ideas")));
    assert_eq!(change(find(&log, 11), "topic"), (json!(null), json!("Yours")));
    assert_eq!(change(find(&log, 13), "deny").1, "2048");
    assert_eq!(change(find(&log, 14), "deny"), (json!("2048"), json!("0")));
    assert_eq!(find(&log, 15)["options"], json!({"id": bob.id, "type": "1", "role_name": null}));
    assert_eq!(change(find(&log, 24), "nick").1, "Bobby");
    let roles: Vec<_> = count(25).map(|e| e["changes"][0]["key"].clone()).collect();
    assert_eq!(roles, ["$remove", "$add"], "most recent first");
    assert_eq!(count(25).next().unwrap()["changes"][0]["new_value"], json!([{"id": role, "name": "Crew"}]));
    assert_eq!(change(find(&log, 31), "hoist"), (json!(false), json!(true)));
    assert_eq!(change(find(&log, 32), "color").0, 255);
    assert_eq!(find(&log, 74)["options"], json!({"channel_id": channel, "message_id": said}));
    assert_eq!(find(&log, 75)["target_id"], bob.id);
    assert_eq!(find(&log, 72)["options"], json!({"channel_id": channel, "count": "1"}));
    assert_eq!(count(72).count(), 1);
    assert_eq!(find(&log, 73)["options"]["count"], "2");
    assert_eq!(change(find(&log, 12), "name").0, "ideas");
    let banned = find(&log, 22);
    assert_eq!((&banned["target_id"], &banned["reason"]), (&json!(bob.id), &json!("déjà+vu")));
    find(&log, 23);
    find(&log, 40);
    assert!(log["users"].as_array().unwrap().iter().any(|u| u["username"] == "bob"));

    // Page by page, and filtered.
    let all = log["audit_log_entries"].as_array().unwrap();
    let page = alice.get(&at(&format!("/audit-logs?limit=2&before={}", all[1]["id"].as_str().unwrap()))).await.ok();
    assert_eq!(page["audit_log_entries"].as_array().unwrap()[..], all[2..4]);
    let bans = alice.get(&at(&format!("/audit-logs?action_type=22&user_id={}", alice.id))).await.ok();
    assert_eq!(bans["audit_log_entries"].as_array().unwrap().len(), 1);
    assert_eq!(a.expect("GUILD_AUDIT_LOG_ENTRY_CREATE").await["action_type"], 1);

    // Only those allowed to see it do.
    assert!(!Value::from(b.drain().await).to_string().contains("GUILD_AUDIT_LOG_ENTRY_CREATE"));
    bob.get(&at("/audit-logs")).await.denied(404, 10004);
    alice.invite(&channel, &bob).await;
    bob.get(&at("/audit-logs")).await.denied(403, 50013);
}

#[tokio::test]
async fn an_avatar_for_one_guild() {
    let server = TestServer::start();
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    let mut a = alice.connect().await;
    let picture = image(3);
    let own = format!("/guilds/{guild}/members/@me");
    let member = bob.patch(&own, json!({"avatar": picture})).await.ok();
    let hash = member["avatar"].as_str().unwrap().to_owned();
    assert_eq!(a.expect("GUILD_MEMBER_UPDATE").await["avatar"], hash);
    assert_eq!(bob.get("/users/@me").await.ok()["avatar"], json!(null));
    bob.say(&channel, "look").await;
    assert_eq!(a.expect("MESSAGE_CREATE").await["member"]["avatar"], hash);

    let address = format!("{}/guilds/{guild}/users/{}/avatars/{hash}.webp?size=16", server.url, bob.id);
    let get = async |address: &str| bob.http().get(address).send().await.unwrap();
    let shown = get(&address).await;
    assert_eq!((shown.status().as_u16(), shown.headers()["content-type"].to_str().unwrap()), (200, "image/jpeg"));
    // Another picture for the account does not take it away, going back does.
    bob.patch("/users/@me", json!({"avatar": image(200)})).await.ok();
    assert_eq!(get(&address).await.status(), 200);
    bob.patch(&own, json!({"avatar": null})).await.ok();
    assert_eq!(get(&address.replace("?size=16", "")).await.status(), 404);
    assert!(bob.get("/users/@me").await.ok()["avatar"].is_string());
}

/// A grey square, as clients send pictures.
pub fn image(level: u8) -> String {
    let mut png = std::io::Cursor::new(Vec::new());
    let square = image::GrayImage::from_pixel(32, 32, image::Luma([level]));
    square.write_to(&mut png, image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", BASE64_STANDARD.encode(png.into_inner()))
}
