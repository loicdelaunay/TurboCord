use crate::harness::*;
use serde_json::{Value, json};

/// Two members of the same guild, connected.
async fn pair(server: &TestServer) -> (Client, Client, String, String) {
    let (alice, bob) = (server.user("alice").await, server.user("bob").await);
    let (guild, channel) = alice.guild("Home").await;
    alice.invite(&channel, &bob).await;
    (alice, bob, guild, channel)
}

#[tokio::test]
async fn two_people_talk() {
    let server = TestServer::start();
    let (alice, bob, guild, channel) = pair(&server).await;
    let (mut a, mut b) = (alice.connect().await, bob.connect().await);
    assert_eq!(b.ready["guilds"][0]["id"], guild);
    assert_eq!(b.ready["guilds"][0]["channels"].as_array().unwrap().len(), 4);

    alice.post(&format!("/channels/{channel}/typing"), json!({})).await.ok();
    assert_eq!(b.expect("TYPING_START").await["user_id"], alice.id);

    let messages = format!("/channels/{channel}/messages");
    let sent = alice.post(&messages, json!({"content": format!(" hi <@{}> ", bob.id), "nonce": "n1"})).await.ok();
    assert_eq!((&sent["nonce"], &sent["content"]), (&json!("n1"), &json!(format!("hi <@{}>", bob.id))));
    let got = b.expect("MESSAGE_CREATE").await;
    assert_eq!((&got["id"], &got["guild_id"], &got["mentions"][0]["id"]), (&sent["id"], &json!(guild), &json!(bob.id)));
    assert_eq!(got["member"]["user"], Value::Null);

    let id = sent["id"].as_str().unwrap();
    let reply = json!({"content": "hello!", "message_reference": {"message_id": id}});
    let reply = bob.post(&messages, reply).await.ok();
    assert_eq!((&reply["type"], &reply["referenced_message"]["id"]), (&json!(19), &sent["id"]));
    a.expect("MESSAGE_CREATE").await;
    assert_eq!(a.expect("MESSAGE_CREATE").await["mentions"][0]["id"], alice.id, "a reply pings its author");

    alice.patch(&format!("{messages}/{id}"), json!({"content": "edited"})).await.ok();
    let update = b.expect("MESSAGE_UPDATE").await;
    assert_eq!((&update["content"], update["edited_timestamp"].is_string()), (&json!("edited"), true));
    bob.patch(&format!("{messages}/{id}"), json!({"content": "x"})).await.denied(403, 50005);
    bob.delete(&format!("{messages}/{id}")).await.denied(403, 50013);
    alice.delete(&format!("{messages}/{id}")).await.ok();
    assert_eq!(b.expect("MESSAGE_DELETE").await["id"], sent["id"]);

    let history = bob.get(&format!("{messages}?limit=2")).await.ok();
    assert_eq!(history[0]["id"], reply["id"]);
    assert_eq!(history[0]["referenced_message"], Value::Null, "deleted");
    let around = bob.get(&format!("{messages}?around={}&limit=3", reply["id"].as_str().unwrap())).await.ok();
    assert_eq!(around[0]["id"], reply["id"]);
}

#[tokio::test]
async fn sending_again_without_an_answer_does_not_write_twice() {
    let server = TestServer::start();
    let (alice, bob, _, channel) = pair(&server).await;
    let mut b = bob.connect().await;
    let messages = format!("/channels/{channel}/messages");
    let body = |content: &str, once: bool| json!({"content": content, "nonce": "n1", "enforce_nonce": once});

    let sent = alice.post(&messages, body("hi", true)).await.ok();
    let again = alice.post(&messages, body("hi", true)).await.ok();
    assert_eq!((&again["id"], &again["nonce"]), (&sent["id"], &json!("n1")));
    assert_eq!(b.expect("MESSAGE_CREATE").await["id"], sent["id"]);
    // The nonce of someone else, or without asking for it, is another message.
    assert_ne!(bob.post(&messages, body("me too", true)).await.ok()["id"], sent["id"]);
    assert_ne!(alice.post(&messages, body("hi", false)).await.ok()["id"], sent["id"]);
    assert_eq!(bob.get(&messages).await.ok().as_array().unwrap().iter().filter(|m| m["type"] == 0).count(), 3);
    // Once deleted it can be written again.
    alice.delete(&format!("{messages}/{}", sent["id"].as_str().unwrap())).await.ok();
    assert_ne!(alice.post(&messages, body("hi", true)).await.ok()["id"], sent["id"]);
}

#[tokio::test]
async fn unread_messages_are_counted() {
    let server = TestServer::start();
    let (alice, bob, _, channel) = pair(&server).await;
    alice.say(&channel, "nothing for bob").await;
    let last = alice.say(&channel, &format!("<@{}>", bob.id)).await;
    let state = |ready: &Value| {
        let entries = ready["read_state"]["entries"].as_array().unwrap();
        entries.iter().find(|e| e["id"] == channel).cloned().unwrap()
    };
    let mut b = bob.connect().await;
    assert_eq!(state(&b.ready)["mention_count"], 1);
    assert_ne!(state(&b.ready)["last_message_id"], last["id"]);
    let id = last["id"].as_str().unwrap();
    bob.post(&format!("/channels/{channel}/messages/{id}/ack"), json!({"token": null})).await.ok();
    assert_eq!(b.expect("MESSAGE_ACK").await["message_id"], id);
    let again = bob.connect().await;
    assert_eq!(
        (&state(&again.ready)["mention_count"], &state(&again.ready)["last_message_id"]),
        (&json!(0), &last["id"])
    );
    // @everyone takes a permission that members do not have by default.
    let shout = bob.say(&channel, "@everyone").await;
    assert_eq!(shout["mention_everyone"], false);
    assert_eq!(alice.say(&channel, "@everyone").await["mention_everyone"], true);
}

#[tokio::test]
async fn reactions_pins_and_polls() {
    let server = TestServer::start();
    let (alice, bob, _, channel) = pair(&server).await;
    let mut a = alice.connect().await;
    let messages = format!("/channels/{channel}/messages");
    let id = alice.say(&channel, "vote").await["id"].as_str().unwrap().to_owned();
    let reactions = format!("{messages}/{id}/reactions");
    for _ in 0..2 {
        bob.put(&format!("{reactions}/%F0%9F%91%8D/@me"), json!({})).await.ok();
    }
    assert_eq!(a.expect("MESSAGE_REACTION_ADD").await["emoji"]["name"], "👍");
    let seen = alice.get(&format!("{messages}/{id}")).await.ok();
    assert_eq!(
        seen["reactions"],
        json!([{"count": 1, "me": false, "emoji": {"id": null, "name": "👍", "animated": false}}])
    );
    assert_eq!(bob.get(&format!("{reactions}/%F0%9F%91%8D")).await.ok()[0]["id"], bob.id);
    bob.put(&format!("{reactions}/nope:123/@me"), json!({})).await.denied(404, 10014);
    bob.delete(&reactions).await.denied(403, 50013);
    bob.delete(&format!("{reactions}/%F0%9F%91%8D/@me")).await.ok();
    assert_eq!(a.expect("MESSAGE_REACTION_REMOVE").await["user_id"], bob.id);

    bob.put(&format!("/channels/{channel}/pins/{id}"), json!({})).await.denied(403, 50013);
    alice.put(&format!("/channels/{channel}/pins/{id}"), json!({})).await.ok();
    assert_eq!(a.expect("MESSAGE_UPDATE").await["pinned"], true);
    assert!(a.expect("CHANNEL_PINS_UPDATE").await["last_pin_timestamp"].is_string());
    assert_eq!(bob.get(&format!("/channels/{channel}/pins")).await.ok()[0]["id"], id);
    assert_eq!(bob.get(&format!("/channels/{channel}/messages/pins")).await.ok()["items"][0]["message"]["id"], id);

    let answers = json!([{"poll_media": {"text": "yes"}}, {"poll_media": {"text": "no"}}]);
    let poll = json!({"poll": {"question": {"text": "Lunch?"}, "answers": answers, "duration": 1}});
    let id = alice.post(&messages, poll).await.ok()["id"].as_str().unwrap().to_owned();
    let polls = format!("/channels/{channel}/polls/{id}");
    bob.put(&format!("{polls}/answers/@me"), json!({"answer_ids": ["1", "2"]})).await.denied(400, 50035);
    bob.put(&format!("{polls}/answers/@me"), json!({"answer_ids": ["2"]})).await.ok();
    assert_eq!(a.expect("MESSAGE_POLL_VOTE_ADD").await["answer_id"], 2);
    assert_eq!(alice.get(&format!("{polls}/answers/2")).await.ok()["users"][0]["id"], bob.id);
    bob.post(&format!("{polls}/expire"), json!({})).await.denied(403, 50013);
    let ended = alice.post(&format!("{polls}/expire"), json!({})).await.ok();
    assert_eq!(ended["poll"]["results"]["is_finalized"], true);
    bob.put(&format!("{polls}/answers/@me"), json!({"answer_ids": []})).await.denied(400, 520001);
}

#[tokio::test]
async fn search_finds_words() {
    let server = TestServer::start();
    let (alice, bob, guild, channel) = pair(&server).await;
    alice.say(&channel, "Un café à Orléans").await;
    let id = bob.say(&channel, "see https://example.org").await["id"].as_str().unwrap().to_owned();
    let search = async |query: &str| {
        let r = alice.get(&format!("/guilds/{guild}/messages/search?{query}")).await.ok();
        (r["total_results"].as_u64().unwrap(), r["messages"][0][0]["content"].clone())
    };
    assert_eq!(search("content=cafe%20orl").await, (1, json!("Un café à Orléans")));
    assert_eq!(search("content=orleans%20cafe").await.0, 1, "in any order");
    assert_eq!(search("content=nothing").await.0, 0);
    assert_eq!(search(&format!("author_id={}", bob.id)).await.0, 2, "the welcome message counts");
    assert_eq!(search("has=link").await.0, 1);
    bob.patch(&format!("/channels/{channel}/messages/{id}"), json!({"content": "changed"})).await.ok();
    assert_eq!(search("content=example").await.0, 0);
    assert_eq!(search("content=changed").await.0, 1);
    bob.patch(&format!("/channels/{channel}/messages/{id}"), json!({"content": "changed again"})).await.ok();
    assert_eq!(search("content=changed").await.0, 1, "an edit keeps the words it does not touch");
}

#[tokio::test]
async fn threads_and_forums() {
    let server = TestServer::start();
    let (alice, bob, guild, channel) = pair(&server).await;
    let mut b = bob.connect().await;
    let id = alice.say(&channel, "topic").await["id"].as_str().unwrap().to_owned();
    let thread =
        bob.post(&format!("/channels/{channel}/messages/{id}/threads"), json!({"name": "About it"})).await.ok();
    assert_eq!((&thread["id"], &thread["type"], &thread["parent_id"]), (&json!(id), &json!(11), &json!(channel)));
    assert_eq!(b.expect("THREAD_CREATE").await["name"], "About it");
    assert_eq!(alice.get(&format!("/channels/{channel}/messages/{id}")).await.ok()["thread"]["id"], id);
    // Its author is in it; others are once they write there.
    let own = |ready: &Value| {
        let threads = ready["guilds"][0]["threads"].as_array().unwrap().clone();
        threads.into_iter().find(|t| t["id"] == id).unwrap()["member"]["user_id"].clone()
    };
    assert_eq!((own(&alice.connect().await.ready), own(&bob.connect().await.ready)), (json!(null), json!(bob.id)));
    alice.say(&id, "inside").await;
    assert_eq!(b.expect("MESSAGE_CREATE").await["type"], 21);
    let joined = b.expect("THREAD_MEMBERS_UPDATE").await;
    assert_eq!((&joined["added_members"][0]["user_id"], &joined["member_count"]), (&json!(alice.id), &json!(2)));
    let read = |ready: &Value| ready["read_state"]["entries"].as_array().unwrap().iter().any(|r| r["id"] == id);
    assert!(read(&alice.connect().await.ready));
    alice.delete(&format!("/channels/{id}/thread-members/@me")).await.ok();
    let again = alice.connect().await.ready;
    assert!(own(&again).is_null() && !read(&again), "nothing remains of a thread one left");
    assert_eq!(b.expect("MESSAGE_CREATE").await["channel_id"], id);
    alice.patch(&format!("/channels/{id}"), json!({"archived": true, "locked": true})).await.ok();
    bob.post(&format!("/channels/{id}/messages"), json!({"content": "x"})).await.denied(403, 160005);
    let archived = bob.get(&format!("/channels/{channel}/threads/archived/public")).await.ok();
    assert_eq!(archived["threads"][0]["id"], id);

    let forum = json!({"name": "Help", "type": 15, "available_tags": [{"name": "solved"}, {"name": "open"}]});
    let forum = alice.post(&format!("/guilds/{guild}/channels"), forum).await.ok();
    let (tag, other) = (&forum["available_tags"][0]["id"], &forum["available_tags"][1]["id"]);
    let forum = forum["id"].as_str().unwrap();
    bob.post(&format!("/channels/{forum}/messages"), json!({"content": "x"})).await.denied(400, 50008);
    let post = json!({"name": "How?", "applied_tags": [tag], "message": {"content": "tell me"}});
    let post = bob.post(&format!("/channels/{forum}/threads"), post).await.ok();
    assert_eq!((&post["message"]["id"], &post["message"]["content"]), (&post["id"], &json!("tell me")));
    let tags = format!("tag={}&tag={}", tag.as_str().unwrap(), other.as_str().unwrap());
    let search = format!("/channels/{forum}/threads/search?{tags}");
    assert_eq!(alice.get(&format!("{search}&tag_setting=match_all")).await.ok()["total_results"], 0);
    let page = alice.get(&search).await.ok();
    assert_eq!((&page["total_results"], &page["first_messages"][0]["content"]), (&json!(1), &json!("tell me")));
    assert_eq!(alice.connect().await.ready["guilds"][0]["threads"][0]["id"], post["id"]);
}

#[tokio::test]
async fn slow_mode_and_message_limits() {
    let server = TestServer::start();
    let (alice, bob, _, channel) = pair(&server).await;
    alice.patch(&format!("/channels/{channel}"), json!({"rate_limit_per_user": 60})).await.ok();
    bob.say(&channel, "one").await;
    let r = bob.post(&format!("/channels/{channel}/messages"), json!({"content": "two"})).await;
    assert_eq!((r.status.as_u16(), &r.body["code"]), (429, &json!(20016)));
    alice.say(&channel, "moderators are not slowed down").await;
    let send = |content: String| alice.post_message(&channel, content);
    send("a".repeat(4001)).await.denied(400, 50035);
    send("  ".into()).await.denied(400, 50006);
    for _ in 0..2 {
        send("x".into()).await.ok();
    }
    assert_eq!(send("x".into()).await.status, 429);
}

impl Client {
    async fn post_message(&self, channel: &str, content: String) -> Reply {
        self.post(&format!("/channels/{channel}/messages"), json!({"content": content})).await
    }
}
