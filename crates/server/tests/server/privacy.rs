//! What a member must never learn about a channel they cannot see.

use crate::harness::*;
use serde_json::{Value, json};

const VIEW: &str = "1024";
const SECRET: &str = "xyzzy";

struct Scene {
    alice: Client,
    bob: Client,
    guild: String,
    open: String,
    hidden: String,
}

async fn scene(server: &TestServer) -> Scene {
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, open) = alice.guild("Home").await;
    alice.invite(&open, &bob).await;
    let deny = json!([{"id": guild, "type": 0, "allow": "0", "deny": VIEW}]);
    let hidden = json!({"name": SECRET, "permission_overwrites": deny});
    let hidden = alice.post(&format!("/guilds/{guild}/channels"), hidden).await.ok()["id"].as_str().unwrap().into();
    Scene { alice, bob, guild, open, hidden }
}

#[tokio::test]
async fn nothing_leaks_from_a_hidden_channel() {
    let server = TestServer::start();
    let Scene { alice, bob, guild, open, hidden } = scene(&server).await;
    let mut b = bob.connect().await;

    // Everything that can happen there.
    let ping = alice.say(&hidden, &format!("{SECRET} <@{}> @everyone", bob.id)).await;
    let id = ping["id"].as_str().unwrap();
    alice.post(&format!("/channels/{hidden}/typing"), json!({})).await.ok();
    alice.put(&format!("/channels/{hidden}/messages/{id}/reactions/%F0%9F%91%8D/@me"), json!({})).await.ok();
    alice.put(&format!("/channels/{hidden}/pins/{id}"), json!({})).await.ok();
    alice.patch(&format!("/channels/{hidden}/messages/{id}"), json!({"content": format!("{SECRET} 2")})).await.ok();
    alice.patch(&format!("/channels/{hidden}"), json!({"topic": SECRET})).await.ok();
    let thread = alice.post(&format!("/channels/{hidden}/messages/{id}/threads"), json!({"name": SECRET})).await.ok();
    assert_eq!(thread["id"], id);
    alice.say(id, SECRET).await;
    // Asked for a list of who sees it, the server does not answer.
    b.send(14, json!({"guild_id": guild, "channels": {&hidden: [[0, 99]]}})).await;
    b.send(37, json!({"subscriptions": {&guild: {"channels": {id: [[0, 99]]}}}})).await;
    alice.say(&open, "in the open").await;

    let frames = b.drain().await;
    let text = Value::from(frames.clone()).to_string();
    assert!(text.contains("in the open"));
    for leak in [SECRET, &hidden, id, "MEMBER_LIST", "REACTION", "TYPING", "THREAD"] {
        assert!(!text.contains(leak), "{leak} leaked: {text}");
    }

    let again = bob.connect().await;
    let ready = again.ready.to_string();
    assert!(!ready.contains(SECRET) && !ready.contains(&hidden) && !ready.contains(id), "{ready}");
    let channels = bob.get(&format!("/guilds/{guild}/channels")).await.ok().to_string();
    assert!(channels.contains(&open) && !channels.contains(&hidden));
    let search = async |q: &str| bob.get(&format!("/guilds/{guild}/messages/search?{q}")).await;
    for query in [format!("content={SECRET}"), format!("channel_id={hidden}"), format!("channel_id={id}")] {
        assert_eq!(search(&query).await.ok()["total_results"], 0, "{query}");
    }
    assert_eq!(bob.get("/users/@me/mentions").await.ok(), json!([]));
    assert_eq!(bob.get(&format!("/guilds/{guild}/threads/active")).await.ok()["threads"], json!([]));

    // Nor does any request about it work, or tell that it exists.
    let message = format!("/channels/{hidden}/messages/{id}");
    for path in [
        format!("/channels/{hidden}"),
        format!("/channels/{hidden}/messages"),
        message.clone(),
        format!("{message}/reactions/%F0%9F%91%8D"),
        format!("/channels/{hidden}/pins"),
        format!("/channels/{hidden}/invites"),
        format!("/channels/{hidden}/messages/search?content=a"),
        format!("/channels/{hidden}/threads/archived/public"),
        format!("/channels/{hidden}/threads/search"),
        format!("/channels/{id}"),
        format!("/channels/{id}/messages"),
        format!("/channels/{id}/thread-members"),
    ] {
        bob.get(&path).await.denied(404, 10003);
    }
    for path in [
        format!("/channels/{hidden}/messages"),
        format!("/channels/{hidden}/typing"),
        format!("/channels/{hidden}/invites"),
        format!("/channels/{hidden}/threads"),
        format!("/channels/{hidden}/attachments"),
        format!("{message}/ack"),
        format!("{message}/threads"),
    ] {
        let body = json!({"content": "x", "name": "x", "files": [{"filename": "a", "file_size": 1}]});
        bob.post(&path, body).await.denied(404, 10003);
    }
    bob.put(&format!("{message}/reactions/%F0%9F%91%8D/@me"), json!({})).await.denied(404, 10003);
    bob.put(&format!("/channels/{id}/thread-members/@me"), json!({})).await.denied(404, 10003);
    bob.delete(&format!("/channels/{hidden}")).await.denied(404, 10003);
    // A forward would copy the content out.
    let forward = json!({"message_reference": {"type": 1, "message_id": id, "channel_id": hidden}});
    bob.post(&format!("/channels/{open}/messages"), forward).await.denied(404, 10003);
    let refer = |reference: Value| {
        let body = json!({"content": "x", "message_reference": reference});
        async { bob.post(&format!("/channels/{open}/messages"), body).await }
    };
    refer(json!({"message_id": id, "channel_id": hidden})).await.denied(404, 10008);
    refer(json!({"message_id": id})).await.denied(404, 10008);
    // Nor would a reference of an odd kind.
    refer(json!({"type": 1, "message_id": id})).await.denied(400, 50035);
    refer(json!({"type": 2, "message_id": id, "channel_id": hidden})).await.denied(400, 50035);
}

#[tokio::test]
async fn channels_appear_and_vanish_with_access() {
    let server = TestServer::start();
    let Scene { alice, bob, guild, hidden, .. } = scene(&server).await;
    let id = alice.say(&hidden, "old").await["id"].as_str().unwrap().to_owned();
    alice.post(&format!("/channels/{hidden}/messages/{id}/threads"), json!({"name": "t"})).await.ok();
    let mut b = bob.connect().await;

    let role = alice.post(&format!("/guilds/{guild}/roles"), json!({"name": "Crew"})).await.ok();
    let role = role["id"].as_str().unwrap();
    let overwrite = format!("/channels/{hidden}/permissions/{role}");
    alice.put(&overwrite, json!({"type": 0, "allow": VIEW, "deny": "0"})).await.ok();
    let membership = format!("/guilds/{guild}/members/{}/roles/{role}", bob.id);
    alice.put(&membership, json!({})).await.ok();
    let shown = b.expect("CHANNEL_CREATE").await;
    assert_eq!((&shown["id"], &shown["name"]), (&json!(hidden), &json!(SECRET)));
    assert_eq!(b.expect("THREAD_LIST_SYNC").await["threads"][0]["id"], id);
    alice.say(&hidden, "now visible").await;
    assert_eq!(b.expect("MESSAGE_CREATE").await["content"], "now visible");

    alice.delete(&membership).await.ok();
    assert_eq!(b.expect("CHANNEL_DELETE").await["id"], hidden);
    alice.say(&hidden, "hidden again").await;
    assert!(!Value::from(b.drain().await).to_string().contains("hidden again"));
}

#[tokio::test]
async fn private_threads_are_for_their_members() {
    let server = TestServer::start();
    let Scene { alice, bob, guild, open, .. } = scene(&server).await;
    let carol = server.user("carol").await;
    alice.invite(&open, &carol).await;
    let (mut b, mut c) = (bob.connect().await, carol.connect().await);
    let thread = alice.post(&format!("/channels/{open}/threads"), json!({"name": SECRET, "type": 12})).await.ok();
    let id = thread["id"].as_str().unwrap();
    alice.put(&format!("/channels/{id}/thread-members/{}", bob.id), json!({})).await.ok();
    alice.say(id, SECRET).await;
    assert_eq!(b.expect("THREAD_CREATE").await["id"], id);
    assert_eq!(b.expect("MESSAGE_CREATE").await["content"], SECRET);

    let seen = Value::from(c.drain().await).to_string();
    assert!(!seen.contains(SECRET) && !seen.contains(id), "{seen}");
    assert!(!carol.connect().await.ready.to_string().contains(SECRET));
    carol.get(&format!("/channels/{id}/messages")).await.denied(404, 10003);
    let search = format!("/guilds/{guild}/messages/search?content={SECRET}");
    assert_eq!(carol.get(&search).await.ok()["total_results"], 0);
    assert_eq!(bob.get(&search).await.ok()["total_results"], 1);
}

#[tokio::test]
async fn outsiders_see_nothing_of_a_guild() {
    let server = TestServer::start();
    let Scene { alice, guild, open, .. } = scene(&server).await;
    let mallory = server.user("mallory").await;
    for path in ["", "/channels", "/members", "/roles", "/emojis", "/bans", "/invites", "/messages/search?content=a"] {
        mallory.get(&format!("/guilds/{guild}{path}")).await.denied(404, 10004);
    }
    mallory.get(&format!("/channels/{open}/messages")).await.denied(404, 10003);
    mallory.get(&format!("/users/{}", alice.id)).await.denied(404, 10013);
    mallory.get(&format!("/users/{}/profile", alice.id)).await.denied(404, 10013);
    mallory.post("/users/@me/channels", json!({"recipients": [alice.id]})).await.denied(404, 10013);
    // Asking to be friends gives no right by itself.
    mallory.post("/users/@me/relationships", json!({"username": "alice"})).await.ok();
    mallory.post("/users/@me/channels", json!({"recipients": [alice.id]})).await.denied(404, 10013);
    mallory.get(&format!("/users/{}/profile", alice.id)).await.denied(404, 10013);
    let mut m = mallory.connect().await;
    m.send(8, json!({"guild_id": guild, "query": "", "limit": 0})).await;
    m.send(14, json!({"guild_id": guild, "channels": {&open: [[0, 99]]}})).await;
    alice.say(&open, "between us").await;
    let own_presence = |f: &Value| f["t"] == "PRESENCE_UPDATE" && f["d"]["user"]["id"] == mallory.id;
    assert!(m.drain().await.iter().all(own_presence));
}

#[tokio::test]
async fn moderation_respects_the_hierarchy() {
    let server = TestServer::start();
    let Scene { alice, bob, guild, open, .. } = scene(&server).await;
    let carol = server.user("carol").await;
    alice.invite(&open, &carol).await;
    let member = |c: &Client| format!("/guilds/{guild}/members/{}", c.id);
    bob.delete(&member(&carol)).await.denied(403, 50013);
    bob.patch(&format!("/guilds/{guild}"), json!({"name": "mine"})).await.denied(403, 50013);
    bob.post(&format!("/guilds/{guild}/roles"), json!({})).await.denied(403, 50013);
    bob.post(&format!("/guilds/{guild}/channels"), json!({"name": "x"})).await.denied(403, 50013);

    // KICK_MEMBERS | BAN_MEMBERS | MANAGE_ROLES
    let staff = json!({"name": "Staff", "permissions": (2u64 | 4 | (1 << 28)).to_string()});
    let staff = alice.post(&format!("/guilds/{guild}/roles"), staff).await.ok()["id"].as_str().unwrap().to_owned();
    alice.put(&format!("{}/roles/{staff}", member(&bob)), json!({})).await.ok();
    bob.delete(&member(&alice)).await.denied(403, 50013);
    let admin = json!({"name": "Sneaky", "permissions": "8"});
    bob.post(&format!("/guilds/{guild}/roles"), admin).await.denied(403, 50013);
    bob.patch(&format!("/guilds/{guild}/roles/{staff}"), json!({"name": "x"})).await.denied(403, 50013);
    bob.put(&format!("{}/roles/{staff}", member(&carol)), json!({})).await.denied(403, 50013);

    let mut c = carol.connect().await;
    let ban = format!("/guilds/{guild}/bans/{}", carol.id);
    bob.put(&ban, json!({"reason": "spam", "delete_message_seconds": 60})).await.ok();
    assert_eq!(c.expect("GUILD_DELETE").await["id"], guild);
    assert_eq!(bob.get(&ban).await.ok()["reason"], "spam");
    let invite = alice.post(&format!("/channels/{open}/invites"), json!({})).await.ok();
    let join = format!("/invites/{}", invite["code"].as_str().unwrap());
    carol.post(&join, json!({})).await.denied(403, 40007);
    bob.delete(&ban).await.ok();
    carol.post(&join, json!({})).await.ok();
    assert_eq!(c.expect("GUILD_CREATE").await["id"], guild);

    // A member who was timed out reads but does not write.
    alice
        .patch(&member(&carol), json!({"communication_disabled_until": "2999-01-01T00:00:00Z"}))
        .await
        .denied(400, 50035);
    let soon = turbocord_model::Snowflake(carol.id.parse().unwrap());
    let soon = time::OffsetDateTime::from_unix_timestamp((soon.timestamp_ms() / 1000 + 3600) as i64).unwrap();
    let soon = soon.format(&time::format_description::well_known::Rfc3339).unwrap();
    alice.patch(&member(&carol), json!({"communication_disabled_until": soon})).await.ok();
    carol.get(&format!("/channels/{open}/messages")).await.ok();
    carol.post(&format!("/channels/{open}/messages"), json!({"content": "x"})).await.denied(403, 50013);
    carol.delete(&format!("/users/@me/guilds/{guild}")).await.ok();
    alice.delete(&format!("/users/@me/guilds/{guild}")).await.denied(400, 50055);
}
