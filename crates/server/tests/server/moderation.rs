//! What someone kept from acting, or a program, could do all the same.

use crate::{files::send_file, harness::*};
use serde_json::{Value, json};
use std::time::Duration;

struct Scene {
    alice: Client,
    bob: Client,
    guild: String,
    channel: String,
}

/// Alice owns a guild where Bob is a member like any other.
async fn scene(server: &TestServer) -> Scene {
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    Scene { alice, bob, guild, channel }
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or_else(|| panic!("no identifier: {v}")).to_owned()
}

fn soon() -> String {
    let end = time::OffsetDateTime::now_utc() + Duration::from_secs(3600);
    end.format(&time::format_description::well_known::Rfc3339).unwrap()
}

const THUMB: &str = "%F0%9F%91%8D";

#[tokio::test]
async fn leaving_and_coming_back_lifts_nothing() {
    let server = TestServer::start();
    let Scene { alice, bob, guild, channel } = scene(&server).await;
    let channels = format!("/guilds/{guild}/channels");
    let secret = id(&alice.post(&channels, json!({"name": "secret"})).await.ok());
    let given = id(&alice.post(&channels, json!({"name": "given"})).await.ok());
    let of = |channel: &str| format!("/channels/{channel}/permissions/{}", bob.id);
    // Denied VIEW_CHANNEL, given SEND_MESSAGES.
    alice.put(&of(&secret), json!({"type": 1, "allow": "2048", "deny": "1024"})).await.ok();
    alice.put(&of(&given), json!({"type": 1, "allow": "2048", "deny": "0"})).await.ok();
    let until = json!({"communication_disabled_until": soon()});
    let until = alice.patch(&format!("/guilds/{guild}/members/{}", bob.id), until).await.ok();

    bob.delete(&format!("/users/@me/guilds/{guild}")).await.ok();
    let overwrites = async |channel: &str| {
        let all = alice.get(&format!("/channels/{channel}")).await.ok()["permission_overwrites"].clone();
        all.as_array().unwrap().clone()
    };
    let kept = overwrites(&secret).await;
    assert_eq!(kept, [json!({"id": bob.id, "type": 1, "allow": "0", "deny": "1024"})]);
    assert!(overwrites(&given).await.is_empty(), "what was given is lost");
    // Clients send back the whole list, and copy that of a category.
    alice.patch(&format!("/channels/{secret}"), json!({"name": "s", "permission_overwrites": kept})).await.ok();
    alice.post(&channels, json!({"name": "same", "permission_overwrites": kept})).await.ok();

    alice.invite(&channel, &bob).await;
    bob.post(&format!("/channels/{channel}/messages"), json!({"content": "x"})).await.denied(403, 50013);
    bob.get(&format!("/channels/{secret}/messages")).await.denied(404, 10003);
    let back = alice.get(&format!("/guilds/{guild}/members/{}", bob.id)).await.ok();
    assert_eq!(back["communication_disabled_until"], until["communication_disabled_until"]);

    // Nothing is kept of a deleted account.
    bob.post("/users/@me/delete", json!({"password": PASSWORD})).await.ok();
    assert!(overwrites(&secret).await.is_empty());
}

#[tokio::test]
async fn a_timeout_silences_in_every_way() {
    let server = TestServer::start();
    let Scene { alice, bob, guild, channel } = scene(&server).await;
    let thread = bob.post(&format!("/channels/{channel}/threads"), json!({"name": "nice", "type": 11})).await.ok();
    let poll = json!({"poll": {"question": {"text": "q"}, "answers": [{"poll_media": {"text": "a"}}]}});
    let message = id(&alice.post(&format!("/channels/{channel}/messages"), poll).await.ok());
    let react = format!("/channels/{channel}/messages/{message}/reactions/{THUMB}/@me");
    alice.put(&react, json!({})).await.ok();
    let vote = format!("/channels/{channel}/polls/{message}/answers/@me");
    let rename = format!("/channels/{}", id(&thread));
    let member = format!("/guilds/{guild}/members/{}", bob.id);

    alice.patch(&member, json!({"communication_disabled_until": soon()})).await.ok();
    bob.patch(&rename, json!({"name": "you are all idiots"})).await.denied(403, 50013);
    bob.patch(&rename, json!({"archived": true})).await.denied(403, 50013);
    bob.put(&react, json!({})).await.denied(403, 50013);
    bob.put(&vote, json!({"answer_ids": [1]})).await.denied(403, 50013);

    alice.patch(&member, json!({"communication_disabled_until": null})).await.ok();
    bob.patch(&rename, json!({"name": "sorry"})).await.ok();
    bob.put(&react, json!({})).await.ok();
    bob.put(&vote, json!({"answer_ids": [1]})).await.ok();
}

#[tokio::test]
async fn one_closes_a_post_of_ones_own_where_nobody_may_answer() {
    let server = TestServer::start();
    let Scene { bob, alice, guild, .. } = scene(&server).await;
    // SEND_MESSAGES_IN_THREADS
    let quiet = json!([{"id": guild, "type": 0, "allow": "0", "deny": (1u64 << 38).to_string()}]);
    let forum = json!({"name": "ideas", "type": 15, "permission_overwrites": quiet});
    let forum = id(&alice.post(&format!("/guilds/{guild}/channels"), forum).await.ok());
    let post = json!({"name": "An idea", "message": {"content": "What about this?"}});
    let post = format!("/channels/{}", id(&bob.post(&format!("/channels/{forum}/threads"), post).await.ok()));
    bob.patch(&post, json!({"name": "an answer after all"})).await.denied(403, 50013);
    let closed = bob.patch(&post, json!({"archived": true})).await.ok();
    assert_eq!(closed["thread_metadata"]["archived"], true);
}

#[tokio::test]
async fn blocking_ends_everything_in_a_direct_conversation() {
    let server = TestServer::start();
    let Scene { alice, bob, .. } = scene(&server).await;
    let dm = id(&bob.post("/users/@me/channels", json!({"recipients": [alice.id]})).await.ok());
    let poll = json!({"poll": {"question": {"text": "q"}, "answers": [{"poll_media": {"text": "a"}}]}});
    let poll = id(&alice.post(&format!("/channels/{dm}/messages"), poll).await.ok());
    let said = id(&bob.say(&dm, "hello").await);
    let pinned = id(&bob.say(&dm, "remember").await);
    bob.put(&format!("/channels/{dm}/pins/{pinned}"), json!({})).await.ok();
    alice.put(&format!("/users/@me/relationships/{}", bob.id), json!({"type": 2})).await.ok();
    let mut a = alice.connect().await;

    let message = format!("/channels/{dm}/messages/{said}");
    bob.post(&format!("/channels/{dm}/messages"), json!({"content": "x"})).await.denied(403, 50007);
    bob.patch(&message, json!({"content": "you cannot block me"})).await.denied(403, 50007);
    bob.put(&format!("/channels/{dm}/pins/{said}"), json!({})).await.denied(403, 50007);
    bob.delete(&format!("/channels/{dm}/pins/{pinned}")).await.denied(403, 50007);
    bob.put(&format!("{message}/reactions/{THUMB}/@me"), json!({})).await.denied(403, 50007);
    bob.put(&format!("/channels/{dm}/polls/{poll}/answers/@me"), json!({"answer_ids": [1]})).await.denied(403, 50007);
    bob.post(&format!("/channels/{dm}/typing"), json!({})).await.denied(403, 50007);
    let seen = a.drain().await;
    assert!(seen.iter().all(|f| f["t"] == "PRESENCE_UPDATE"), "{seen:?}");
    // What one said can still be taken back.
    bob.delete(&message).await.ok();
}

#[tokio::test]
async fn slow_mode_holds_in_forums_and_after_a_deletion() {
    let server = TestServer::start();
    let Scene { alice, bob, guild, channel } = scene(&server).await;
    alice.patch(&format!("/channels/{channel}"), json!({"rate_limit_per_user": 21600})).await.ok();
    let slowed = |r: Reply| assert_eq!((r.status.as_u16(), &r.body["code"]), (429, &json!(20016)), "{}", r.body);
    let said = id(&bob.say(&channel, "one").await);
    bob.delete(&format!("/channels/{channel}/messages/{said}")).await.ok();
    slowed(bob.post(&format!("/channels/{channel}/messages"), json!({"content": "two"})).await);

    let forum = json!({"name": "help", "type": 15, "rate_limit_per_user": 21600});
    let forum = id(&alice.post(&format!("/guilds/{guild}/channels"), forum).await.ok());
    let post = |content: &str| json!({"name": "How?", "message": {"content": content}});
    let open = format!("/channels/{forum}/threads");
    // What was refused does not count.
    bob.post(&open, post(" ")).await.denied(400, 50006);
    let first = id(&bob.post(&open, post("tell me")).await.ok());
    slowed(bob.post(&open, post("and this")).await);
    // Answering is another matter.
    bob.say(&first, "please").await;
    bob.say(&first, "please?").await;
    alice.post(&open, post("rules")).await.ok();
    alice.post(&open, post("more rules")).await.ok();
}

#[tokio::test]
async fn syncing_with_a_category_takes_the_permissions_it_changes() {
    let server = TestServer::start();
    let Scene { alice, bob, guild, .. } = scene(&server).await;
    // MANAGE_CHANNELS | MANAGE_ROLES
    let role = json!({"name": "Staff", "permissions": ((1u64 << 4) | (1 << 28)).to_string()});
    let role = id(&alice.post(&format!("/guilds/{guild}/roles"), role).await.ok());
    alice.put(&format!("/guilds/{guild}/members/{}/roles/{role}", bob.id), json!({})).await.ok();
    let channels = format!("/guilds/{guild}/channels");
    // Nobody may write.
    let quiet = json!([{"id": guild, "type": 0, "allow": "0", "deny": "2048"}]);
    let news = json!({"name": "news", "permission_overwrites": quiet});
    let news = id(&alice.post(&channels, news).await.ok());
    let category = id(&bob.post(&channels, json!({"name": "Mine", "type": 4})).await.ok());
    let sync = |parent: &str| json!([{"id": news, "parent_id": parent, "lock_permissions": true}]);
    bob.patch(&channels, sync(&category)).await.denied(403, 50013);
    bob.post(&format!("/channels/{news}/messages"), json!({"content": "x"})).await.denied(403, 50013);

    // One that changes nothing they lack is fine, and so is moving alone.
    let same = json!({"name": "Quiet", "type": 4, "permission_overwrites": quiet});
    let same = id(&alice.post(&channels, same).await.ok());
    bob.patch(&channels, sync(&same)).await.ok();
    bob.patch(&channels, json!([{"id": news, "parent_id": category}])).await.ok();
    alice.patch(&channels, sync(&category)).await.ok();
    let news = alice.get(&format!("/channels/{news}")).await.ok();
    assert_eq!((&news["parent_id"], &news["permission_overwrites"]), (&json!(category), &json!([])));
}

#[tokio::test]
async fn tags_have_a_short_emoji() {
    let server = TestServer::start();
    let Scene { alice, guild, .. } = scene(&server).await;
    let forum = id(&alice.post(&format!("/guilds/{guild}/channels"), json!({"name": "f", "type": 15})).await.ok());
    let tags = |emoji: &str| json!({"available_tags": [{"name": "t", "emoji_name": emoji}]});
    alice.patch(&format!("/channels/{forum}"), tags(&"x".repeat(1 << 20))).await.denied(400, 50035);
    let forum = alice.patch(&format!("/channels/{forum}"), tags("👍")).await.ok();
    assert_eq!(forum["available_tags"][0]["emoji_name"], "👍");
}

#[tokio::test]
async fn a_forward_brings_no_file_where_none_may_be_sent() {
    let server = TestServer::start();
    let Scene { alice, bob, guild, channel } = scene(&server).await;
    // ATTACH_FILES
    let deny = json!({"type": 0, "allow": "0", "deny": (1 << 15).to_string()});
    alice.put(&format!("/channels/{channel}/permissions/{guild}"), deny).await.ok();
    let (_, own) = bob.guild("Mine").await;
    let forward = async |message: Value| {
        let reference = json!({"type": 1, "message_id": message["id"], "channel_id": own});
        bob.post(&format!("/channels/{channel}/messages"), json!({"message_reference": reference})).await
    };
    forward(send_file(&bob, &own, "a.txt", vec![1]).await).await.denied(403, 50013);
    forward(bob.say(&own, "only words").await).await.ok();
}

#[tokio::test]
async fn renaming_and_pinning_count_as_messages() {
    let server = TestServer::start();
    let Scene { alice, bob, .. } = scene(&server).await;
    let carol = server.user("carol").await;
    for friend in [&alice, &carol] {
        friend.post("/users/@me/relationships", json!({"username": "bob"})).await.ok();
        bob.put(&format!("/users/@me/relationships/{}", friend.id), json!({})).await.ok();
    }
    let recipients = json!({"recipients": [alice.id, carol.id]});
    let group = id(&bob.post("/users/@me/channels", recipients.clone()).await.ok());
    let path = format!("/channels/{group}");
    // The same name again says nothing, and counts for nothing.
    for _ in 0..6 {
        bob.patch(&path, json!({"name": "Trip"})).await.ok();
    }
    assert_eq!(alice.get(&format!("{path}/messages")).await.ok().as_array().unwrap().len(), 1);
    let mut renamed = 0;
    // Few enough not to meet the limit of the whole account.
    for i in 0..10 {
        renamed += u32::from(bob.patch(&path, json!({"name": format!("{i}")})).await.status.is_success());
    }
    assert!((1..10).contains(&renamed), "{renamed}");

    let group = id(&bob.post("/users/@me/channels", recipients).await.ok());
    let said = id(&alice.say(&group, "hello").await);
    let pin = format!("/channels/{group}/pins/{said}");
    let mut pinned = 0;
    for _ in 0..10 {
        pinned += u32::from(alice.put(&pin, json!({})).await.status.is_success());
        alice.delete(&pin).await.ok();
    }
    assert!((1..10).contains(&pinned), "{pinned}");
}

#[tokio::test]
async fn one_address_does_not_keep_the_owner_of_an_account_out() {
    let server = TestServer::with(|c| c.trusted_proxies = vec!["127.0.0.0/8".parse().unwrap()]);
    server.admin.add_user("alice", PASSWORD, false).unwrap();
    let login = async |from: &str, password: &str| {
        let guest = server.anonymous();
        let request = guest.http().post(format!("{}/api/v9/auth/login", server.url)).header("x-forwarded-for", from);
        guest.reply(request.json(&json!({"login": "alice", "password": password}))).await
    };
    for _ in 0..10 {
        login("203.0.113.6", "wrong").await.denied(400, 50035);
    }
    assert_eq!(login("203.0.113.6", PASSWORD).await.status, 429);
    login("198.51.100.7", PASSWORD).await.ok();
}
