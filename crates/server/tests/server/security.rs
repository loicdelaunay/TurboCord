//! Second factor, deleted and disabled accounts.

use crate::harness::*;
use aws_lc_rs::hmac;
use reqwest::Method;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

/// The secret of the RFC 6238 examples, in base32.
const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

/// What an authenticator application shows, `later` periods from now.
fn code(later: u64) -> String {
    let step = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 30 + later;
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, b"12345678901234567890");
    let tag = hmac::sign(&key, &step.to_be_bytes());
    let at = usize::from(tag.as_ref()[19] & 15);
    let number = u32::from_be_bytes(tag.as_ref()[at..at + 4].try_into().unwrap()) & 0x7fff_ffff;
    format!("{:06}", number % 1_000_000)
}

/// Returns the backup codes, and the code already used.
async fn enroll(user: &mut Client) -> (Vec<Value>, String) {
    let first = code(0);
    let enable = json!({"password": PASSWORD, "secret": SECRET, "code": first});
    let answer = user.post("/users/@me/mfa/totp/enable", enable).await.ok();
    user.token = answer["token"].as_str().map(str::to_owned);
    (answer["backup_codes"].as_array().unwrap().clone(), first)
}

/// Answers the challenge of a refused action, and returns the proof to join.
async fn prove(user: &Client, refused: Reply, data: &str) -> Reply {
    assert_eq!((refused.status.as_u16(), &refused.body["code"]), (401, &json!(60003)), "{}", refused.body);
    assert_eq!(refused.body["mfa"]["methods"][0]["type"], "totp");
    let finish = json!({"ticket": refused.body["mfa"]["ticket"], "mfa_type": "totp", "data": data});
    user.post("/mfa/finish", finish).await
}

async fn proven(user: &Client, method: Method, path: &str, proof: &Value, body: Value) -> Reply {
    let request = user.http().request(method, format!("{}/api/v9{path}", user.url)).json(&body);
    let request = request.header("authorization", user.token.as_ref().unwrap());
    user.reply(request.header("x-discord-mfa-authorization", proof.as_str().unwrap())).await
}

#[tokio::test]
async fn logging_in_with_a_second_factor() {
    let server = TestServer::start();
    let mut alice = server.user("alice").await;
    let other = server.login("alice").await;
    let mut gateway = alice.connect().await;

    let enable = |secret: &str, code: &str| json!({"password": PASSWORD, "secret": secret, "code": code});
    let route = "/users/@me/mfa/totp/enable";
    alice.post(route, json!({"password": "wrong"})).await.denied(400, 50035);
    // The password alone is a way to check it first.
    alice.post(route, json!({"password": PASSWORD})).await.denied(400, 60005);
    alice.post(route, enable(SECRET, "000000")).await.denied(400, 60008);
    let old = alice.clone();
    let (backup, used) = enroll(&mut alice).await;
    assert_eq!((backup.len(), &backup[0]["consumed"]), (10, &json!(false)));
    old.get("/users/@me").await.denied(401, 0);
    other.get("/users/@me").await.denied(401, 0);
    assert_eq!(alice.get("/users/@me").await.ok()["mfa_enabled"], true);
    // This device stays connected.
    assert_eq!(gateway.expect("USER_UPDATE").await["mfa_enabled"], true);
    gateway.drain().await;

    let guest = server.anonymous();
    let login = json!({"login": "alice", "password": PASSWORD});
    let step = guest.post("/auth/login", login).await.ok();
    assert_eq!((&step["mfa"], &step["totp"], &step["token"]), (&json!(true), &json!(true), &json!(null)));
    let finish = |code: &str| json!({"ticket": step["ticket"], "code": code});
    guest.post("/auth/mfa/totp", json!({"ticket": "x", "code": code(1)})).await.denied(400, 60006);
    guest.post("/auth/mfa/totp", finish(&used)).await.denied(400, 60008);
    let next = code(1);
    let phone = guest.with_token(&guest.post("/auth/mfa/totp", finish(&next)).await.ok()["token"]);
    assert_eq!(phone.get("/users/@me").await.ok()["username"], "alice");
    guest.post("/auth/mfa/totp", finish(&next)).await.denied(400, 60008);

    // A backup code works once, however it is typed.
    let spare = backup[3]["code"].as_str().unwrap().to_uppercase().replace('-', " ");
    guest.post("/auth/mfa/totp", finish(&spare)).await.ok();
    guest.post("/auth/mfa/backup", finish(&spare)).await.denied(400, 60008);
    // Few attempts are allowed, whatever the address.
    assert_eq!(guest.post("/auth/mfa/totp", finish("000000")).await.status, 429);
}

#[tokio::test]
async fn sensitive_actions_want_the_second_factor() {
    let server = TestServer::start();
    let mut alice = server.user("alice").await;
    let bob = server.user("bob").await;
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    let (backup, _) = enroll(&mut alice).await;
    let spare = |i: usize| backup[i]["code"].as_str().unwrap().to_owned();

    let path = format!("/guilds/{guild}");
    // Ordinary settings do not need it.
    alice.patch(&path, json!({"name": "New"})).await.ok();
    let refused = alice.patch(&path, json!({"owner_id": bob.id})).await;
    let ticket = refused.body["mfa"]["ticket"].clone();
    prove(&alice, refused, "nope").await.denied(400, 60008);
    // A challenge is for the login it was made for.
    bob.post("/mfa/finish", json!({"ticket": ticket, "mfa_type": "totp", "data": spare(0)})).await.denied(400, 60006);
    let refused = alice.delete(&path).await;
    let proof = prove(&alice, refused, &spare(0)).await.ok()["token"].clone();
    proven(&bob, Method::DELETE, &path, &proof, json!({})).await.denied(403, 50013);
    proven(&alice, Method::DELETE, &path, &proof, json!({})).await.ok();

    let password = json!({"password": PASSWORD, "new_password": "another long one"});
    assert_eq!(alice.patch("/users/@me", password).await.body["code"], 60003);
    let renew = json!({"password": PASSWORD, "regenerate": true});
    assert_eq!(alice.post("/users/@me/mfa/codes", renew.clone()).await.body["code"], 60003);
    let codes = proven(&alice, Method::POST, "/users/@me/mfa/codes", &proof, renew).await.ok();
    assert!(codes["backup_codes"].as_array().unwrap().iter().all(|c| c["code"] != backup[1]["code"]));

    alice.post("/users/@me/mfa/totp/disable", json!({})).await.denied(401, 60003);
    let off = proven(&alice, Method::POST, "/users/@me/mfa/totp/disable", &proof, json!({})).await.ok();
    let alice = alice.with_token(&off["token"]);
    assert_eq!(alice.get("/users/@me").await.ok()["mfa_enabled"], false);
    assert_eq!(server.login("alice").await.id, alice.id);
}

#[tokio::test]
async fn the_owner_of_the_machine_can_lift_a_second_factor() {
    let server = TestServer::start();
    let mut alice = server.user("alice").await;
    enroll(&mut alice).await;
    server.admin.reset_second_factor("alice").unwrap();
    assert!(server.admin.reset_second_factor("nobody").is_err());
    assert_eq!(server.login("alice").await.id, alice.id);
}

#[tokio::test]
async fn a_deleted_account_leaves_its_messages_without_a_name() {
    let server = TestServer::start();
    let (alice, bob, carol) = (server.user("alice").await, server.user("bob").await, server.user("carol").await);
    let (guild, channel) = alice.guild("Home").await;
    for guest in [&bob, &carol] {
        alice.invite(&channel, guest).await;
        guest.post("/users/@me/relationships", json!({"username": "alice"})).await.ok();
        alice.put(&format!("/users/@me/relationships/{}", guest.id), json!({})).await.ok();
    }
    let said = bob.say(&channel, "I was here").await["id"].as_str().unwrap().to_owned();
    let dm = bob.post("/users/@me/channels", json!({"recipients": [alice.id]})).await.ok();
    let dm = dm["id"].as_str().unwrap();
    bob.say(dm, "hello").await;
    let group = alice.post("/users/@me/channels", json!({"recipients": [bob.id, carol.id]})).await.ok();
    let mut a = alice.connect().await;
    let mut b = bob.connect().await;

    alice.post("/users/@me/delete", json!({"password": PASSWORD})).await.denied(400, 40011);
    bob.post("/users/@me/delete", json!({"password": "wrong"})).await.denied(400, 50035);
    bob.post("/users/@me/delete", json!({"password": PASSWORD})).await.ok();
    assert_eq!(b.closed().await, 4004);
    bob.get("/users/@me").await.denied(401, 0);
    let events = Value::from(a.drain().await);
    for name in ["GUILD_MEMBER_REMOVE", "RELATIONSHIP_REMOVE", "CHANNEL_RECIPIENT_REMOVE"] {
        assert!(events.as_array().unwrap().iter().any(|e| e["t"] == name), "{name}");
    }

    let author = alice.get(&format!("/channels/{channel}/messages/{said}")).await.ok()["author"].clone();
    assert_eq!((&author["global_name"], &author["avatar"]), (&json!("Deleted User"), &json!(null)));
    assert_eq!(author["username"], format!("deleted_user_{}", bob.id));
    assert!(!alice.get(&format!("/guilds/{guild}/members")).await.ok().to_string().contains(&bob.id));
    let left = alice.get(&format!("/channels/{}", group["id"].as_str().unwrap())).await.ok();
    assert_eq!(left["recipients"].as_array().unwrap().len(), 1);
    // The conversation can be read, not continued.
    assert_eq!(alice.get(&format!("/channels/{dm}/messages")).await.ok()[0]["content"], "hello");
    alice.post(&format!("/channels/{dm}/messages"), json!({"content": "?"})).await.denied(403, 50007);
    alice.put(&format!("/users/@me/relationships/{}", bob.id), json!({})).await.denied(400, 80004);

    let guest = server.anonymous();
    guest.post("/auth/login", json!({"login": "bob", "password": PASSWORD})).await.denied(400, 50035);
    // The name is free again, the one that replaced it is nobody's.
    assert!(server.admin.add_user(&format!("deleted_user_{}", carol.id), PASSWORD, false).is_err());
    assert_ne!(server.user("bob").await.id, bob.id);
}

#[tokio::test]
async fn a_disabled_account_is_kept_out() {
    let server = TestServer::start();
    let bob = server.user("bob").await;
    let mut gateway = bob.connect().await;
    server.admin.set_disabled("bob", true).unwrap();
    bob.get("/users/@me").await.denied(401, 0);
    gateway.send(1, json!(null)).await;
    assert_eq!(gateway.closed().await, 4004);
    let guest = server.anonymous();
    let login = |password: &str| json!({"login": "bob", "password": password});
    let codes = |r: Reply| r.body["errors"]["login"]["_errors"][0]["code"].clone();
    assert_eq!(codes(guest.post("/auth/login", login(PASSWORD)).await), "ACCOUNT_DISABLED");
    assert_eq!(codes(guest.post("/auth/login", login("wrong")).await), "INVALID_LOGIN");
    server.admin.set_disabled("bob", false).unwrap();
    assert_eq!(server.login("bob").await.id, bob.id);
    assert!(server.admin.set_disabled("nobody", true).is_err());
}
