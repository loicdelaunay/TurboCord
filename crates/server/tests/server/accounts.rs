use crate::harness::*;
use serde_json::json;
use turbocord_model::Snowflake;

#[tokio::test]
async fn registering_takes_an_invitation() {
    let server = TestServer::start();
    let guest = server.anonymous();
    let account = |name: &str, invite: Option<&str>| json!({"username": name, "password": PASSWORD, "invite": invite});

    guest.post("/auth/register", account("alice", None)).await.denied(400, 50035);
    let r = guest.post("/auth/register", account("alice", Some("nope"))).await;
    assert_eq!(r.body["errors"]["invite"]["_errors"][0]["code"], "INVITE_INVALID");

    let owner = server.user("owner").await;
    let (guild, channel) = owner.guild("Home").await;
    let code = server.admin.invite(1, 3600, Some(Snowflake(guild.parse().unwrap()))).unwrap();
    let r = guest.post("/auth/register", account("Alice", Some(&code))).await;
    assert_eq!(r.body["errors"]["username"]["_errors"][0]["code"], "USERNAME_INVALID");
    // A refused attempt does not use the invitation up; a link works as well.
    let link = format!("{}/invite/{code}", server.url);
    let body = guest.post("/auth/register", account("alice", Some(&link))).await.ok();
    let alice = guest.with_token(&body["token"]);
    assert_eq!(alice.get("/users/@me").await.ok()["username"], "alice");
    assert_eq!(alice.get("/users/@me/guilds").await.ok()[0]["id"], guild);
    guest.post("/auth/register", account("bob", Some(&code))).await.denied(400, 50035);

    // Guild invitations only open accounts if the configuration says so.
    let invite = owner.post(&format!("/channels/{channel}/invites"), json!({})).await.ok();
    guest.post("/auth/register", account("carol", invite["code"].as_str())).await.denied(400, 50035);
}

#[tokio::test]
async fn guild_invitations_may_open_accounts() {
    let server = TestServer::with(|c| c.registration.guild_invites = true);
    let owner = server.user("owner").await;
    let (guild, channel) = owner.guild("Home").await;
    let invite = owner.post(&format!("/channels/{channel}/invites"), json!({"max_uses": 1})).await.ok();
    let account = |name| json!({"username": name, "password": PASSWORD, "invite": invite["code"]});
    let guest = server.anonymous();
    let preview = guest.get(&format!("/invites/{}", invite["code"].as_str().unwrap())).await.ok();
    assert_eq!((&preview["guild"]["name"], &preview["uses"]), (&json!("Home"), &json!(null)));
    let alice = guest.with_token(&guest.post("/auth/register", account("alice")).await.ok()["token"]);
    alice.get(&format!("/guilds/{guild}")).await.ok();
    guest.post("/auth/register", account("bob")).await.denied(400, 50035);
}

#[tokio::test]
async fn only_administrators_invite_to_the_server() {
    let server = TestServer::start();
    server.admin.add_user("boss", PASSWORD, true).unwrap();
    let (boss, user) = (server.login("boss").await, server.user("user").await);
    user.post("/instance/invites", json!({})).await.denied(403, 50013);
    user.get("/instance/invites").await.denied(403, 50013);
    let code = boss.post("/instance/invites", json!({"max_uses": 2})).await.ok()["code"].clone();
    assert_eq!(boss.get("/instance/invites").await.ok()[0]["code"], code);
    boss.delete(&format!("/instance/invites/{}", code.as_str().unwrap())).await.ok();
    let account = json!({"username": "late", "password": PASSWORD, "invite": code});
    server.anonymous().post("/auth/register", account).await.denied(400, 50035);
}

#[tokio::test]
async fn login_attempts_are_limited() {
    let server = TestServer::start();
    server.admin.add_user("alice", PASSWORD, false).unwrap();
    let guest = server.anonymous();
    for _ in 0..10 {
        guest.post("/auth/login", json!({"login": "alice", "password": "wrong"})).await.denied(400, 50035);
    }
    let r = guest.post("/auth/login", json!({"login": "alice", "password": PASSWORD})).await;
    assert_eq!(r.status, 429);
    let seconds = r.body["retry_after"].as_f64().unwrap();
    assert!(seconds > 1.0 && r.body["global"] == false, "{}", r.body);
    let header = |name| r.headers[name].to_str().unwrap().parse::<f64>().unwrap();
    assert!(header("retry-after") >= seconds);
    assert_eq!(header("x-ratelimit-remaining"), 0.0);
}

#[tokio::test]
async fn sessions_can_be_listed_and_ended() {
    let server = TestServer::start();
    let phone = server.user("alice").await;
    let laptop = server.login("alice").await;
    let mut gateway = laptop.connect().await;

    let sessions = phone.get("/auth/sessions").await.ok()["user_sessions"].as_array().unwrap().clone();
    assert_eq!(sessions.len(), 2);
    let other = sessions.iter().find(|s| s["current"] == false).unwrap()["id_hash"].clone();
    let end = |password| json!({"session_id_hashes": [other], "password": password});
    phone.post("/auth/sessions/logout", end("wrong")).await.denied(400, 50035);
    phone.post("/auth/sessions/logout", end(PASSWORD)).await.ok();
    laptop.get("/users/@me").await.denied(401, 0);
    assert_eq!(gateway.closed().await, 4004);

    phone.post("/auth/logout", json!({})).await.ok();
    phone.get("/users/@me").await.denied(401, 0);
}

#[tokio::test]
async fn a_new_password_signs_every_device_out() {
    let server = TestServer::start();
    let mut alice = server.user("alice").await;
    let other = server.login("alice").await;
    let change = |old| json!({"password": old, "new_password": "another long one"});
    alice.patch("/users/@me", change("wrong")).await.denied(400, 50035);
    let r = alice.patch("/users/@me", change(PASSWORD)).await.ok();
    other.get("/users/@me").await.denied(401, 0);
    alice.get("/users/@me").await.denied(401, 0);
    alice.token = Some(r["token"].as_str().unwrap().into());
    assert_eq!(alice.get("/users/@me").await.ok()["username"], "alice");

    // From the command line, a connected client notices at its next heartbeat.
    let mut gateway = alice.connect().await;
    server.admin.reset_password("alice", "yet another one").unwrap();
    gateway.send(1, json!(null)).await;
    assert_eq!(gateway.closed().await, 4004);
}

#[tokio::test]
async fn the_server_describes_itself() {
    let server = TestServer::start();
    let get = async |path: &str| {
        let r = server.anonymous();
        r.reply(r.http().get(format!("{}{path}", server.url))).await.ok()
    };
    let client = get("/.well-known/spacebar/client").await;
    assert_eq!(client["api"]["baseUrl"], format!("{}/api", server.url));
    assert_eq!(client["gateway"]["baseUrl"], server.url.replacen("http", "ws", 1));
    assert_eq!(get("/.well-known/spacebar").await["api"], format!("{}/api/v9", server.url));
    for version in ["/v9", "/v10", ""] {
        assert_eq!(get(&format!("/api{version}/ping")).await["ping"], "pong!");
        assert!(get(&format!("/api{version}/policies/instance/domains")).await["gateway"].is_string());
    }
    let r = server.anonymous().get("/does/not/exist").await;
    assert_eq!((r.status.as_u16(), &r.body["code"]), (404, &json!(0)));
    server.anonymous().get("/users/@me").await.denied(401, 0);
}
