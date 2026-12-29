mod common;

use common::*;
use parking_lot::Mutex;
use serde_json::json;
use std::{sync::Arc, time::Duration};
use turbocord_core::{
    Change, DeleteDecision, Error, Hooks, InstanceId, Key, Location, Notice, Outgoing, PaneId, RailEntry, RailFolder,
    Side, Snowflake, Unfinished,
    client::{CustomStatus, Upload},
    clock,
    gif::GifSource,
    state::{CallEnd, CallStatus, Connection, Delivery, RailItem, SendFailure},
};
use turbocord_model::{Event, Message, Status};

#[tokio::test]
async fn two_servers_with_the_same_identifiers_never_mix() {
    let (red, blue) = (Server::start("red").await, Server::start("blue").await);
    red.write(GENERAL, 100, ANA, "from red");
    blue.write(GENERAL, 100, ANA, "from blue");
    let app = App::plain().await;
    let (r, b) = (app.join(&red).await, app.join(&blue).await);
    assert_ne!(r, b);

    app.show(key(r, GENERAL)).await;
    app.show(key(b, GENERAL)).await;
    assert_eq!(app.texts(key(r, GENERAL)), ["from red"]);
    assert_eq!(app.texts(key(b, GENERAL)), ["from blue"]);
    app.core.read(|s| {
        assert_eq!(s.channel_name(key(r, GENERAL)), "general-red");
        assert_eq!(s.quick_switch("general", 9).len(), 2);
    });

    let id = Snowflake(100);
    app.core.send(key(r, GENERAL), Outgoing::text("to red")).await.unwrap();
    app.core.delete_message(key(b, GENERAL), id).await.unwrap();
    app.core.pin(key(r, GENERAL), id).await.unwrap();
    app.core.ban(key(b, GUILD), Snowflake(ANA), 0, "spam".into()).await.unwrap();
    app.core
        .toggle_reaction(key(r, GENERAL), id, serde_json::from_value(json!({ "name": "👍" })).unwrap())
        .await
        .unwrap();
    red.dispatch("MESSAGE_DELETE", json!({ "id": "100", "channel_id": GENERAL.to_string() }));
    app.until(|_| app.texts(key(r, GENERAL)) == ["to red"]).await;
    assert_eq!(app.texts(key(b, GENERAL)), ["from blue"]);

    let to = |server: &Server, line: &str| server.count(line);
    assert_eq!((to(&red, "POST /channels/11/messages"), to(&blue, "POST /channels/11/messages")), (1, 0));
    assert_eq!((to(&red, "DELETE"), to(&blue, "DELETE /channels/11/messages/100")), (0, 1));
    assert_eq!((to(&red, "PUT /channels/11/pins/100"), to(&blue, "PUT /channels/11/pins")), (1, 0));
    assert_eq!((to(&red, "PUT /guilds"), to(&blue, "PUT /guilds/10/bans/2")), (0, 1));
    assert_eq!((red.tokens(), blue.tokens()), (vec![red.token().to_owned()], vec![blue.token().to_owned()]));

    // Leaving one leaves the other alone.
    app.core.remove_instance(r).await.unwrap();
    assert!(app.core.read(|s| s.instance(r).is_none() && s.channel(key(b, GENERAL)).is_some()));
    assert!(matches!(app.core.pin(key(r, GENERAL), id).await, Err(Error::UnknownInstance)));
    assert_eq!(to(&red, "POST /auth/logout"), 1);
    let again = app.join(&red).await;
    assert_ne!(again, r, "identifiers are never reused");
}

#[tokio::test]
async fn forwarding_elsewhere_carries_names_and_calls_nobody() {
    let (red, blue) = (Server::start("red").await, Server::start("blue").await);
    red.write(GENERAL, 100, ANA, "@everyone see <#11>, <@2> <:wave:123>");
    let app = App::plain().await;
    let (r, b) = (app.join(&red).await, app.join(&blue).await);
    app.show(key(r, GENERAL)).await;
    app.core.forward(key(r, GENERAL), Snowflake(100), key(b, GENERAL)).await.unwrap();
    let sent = blue.body("POST /channels/11/messages");
    let text = sent["content"].as_str().unwrap();
    assert!(text.starts_with("@everyone see #general-red, @"), "{text}");
    assert!(text.ends_with(" :wave:") && !text.contains('<'), "{text}");
    assert_eq!(sent["allowed_mentions"], json!({ "parse": [], "replied_user": false }));
    // On the same server, the message itself is forwarded.
    app.core.forward(key(r, GENERAL), Snowflake(100), key(r, OTHER)).await.unwrap();
    assert_eq!(red.body("POST /channels/12/messages")["message_reference"]["message_id"], "100");
}

#[tokio::test]
async fn a_tab_finds_its_archived_thread_again() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    app.core.go(Location::Channel(key(id, 77)));
    app.until(|core| core.read(|s| s.messages(key(id, 77)).is_some_and(|w| w.ready))).await;
    app.core.read(|s| assert_eq!((s.tabs().active().title.as_str(), s.is_gone(key(id, 77))), ("old", false)));
    app.core.go(Location::Channel(key(id, 78)));
    app.until(|core| core.read(|s| s.is_gone(key(id, 78)))).await;
    assert_eq!(server.count("GET /channels/78"), 1, "asked once");
}

#[tokio::test]
async fn accounts_tabs_and_settings_survive_a_restart() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    let general = key(id, GENERAL);
    app.show(general).await;
    app.core.tabs(|t| t.open(Location::Settings("appearance".into()), true));
    app.core.set_draft(general, "not sent yet");
    app.core.update_settings(|s| s.theme = "forest".into());
    app.core.shutdown().await;

    let files = ["config.toml", "state.json"].map(|f| std::fs::read_to_string(app.dir.path().join(f)).unwrap());
    assert!(files.iter().all(|f| !f.contains(server.token())), "a token was written on the disk");
    let App { core, changes, dir, secrets } = app;
    drop((core, changes));

    let app = App::open(dir, secrets, Arc::new(turbocord_core::NoHooks)).await;
    app.until(|core| core.read(|s| s.instance(id).is_some_and(|i| i.ready))).await;
    app.core.read(|s| {
        assert_eq!(s.settings.theme, "forest");
        assert_eq!(s.draft(general), Some("not sent yet"));
        assert_eq!(s.tabs().list().len(), 2);
        assert_eq!(s.tabs().list()[0].title, "general-home");
        assert_eq!(s.entrance(key(id, GUILD)), Location::Channel(general));
    });
    // The same account again only renews its token.
    assert_eq!(app.join(&server).await, id);

    // Dropping the application saves what the delayed task had no time to.
    app.core.set_draft(general, "last words");
    let App { core, changes, dir, .. } = app;
    drop((core, changes));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(std::fs::read_to_string(dir.path().join("state.json")).unwrap().contains("last words"));
}

#[tokio::test]
async fn sending_failing_and_trying_again() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let general = key(app.join(&server).await, GENERAL);
    app.show(general).await;
    app.core.set_draft(general, "hello");
    server.refuse_next(403, json!({ "code": 50013, "message": "Missing Permissions" }));
    let sent = app.core.send(general, Outgoing::text("hello")).await;
    assert_eq!(sent, Err(SendFailure::Forbidden));
    let nonce = app.core.read(|s| {
        // Whoever sends what was in the field clears it.
        assert_eq!(s.draft(general), Some("hello"));
        let item = s.messages(general).unwrap().iter().next().unwrap();
        assert_eq!(item.delivery, Delivery::Failed(SendFailure::Forbidden));
        assert_eq!(item.message.author.username, "loic");
        item.message.nonce.clone().unwrap()
    });
    let id = app.core.retry(general, &nonce).await.unwrap();
    app.until(|_| app.texts(general) == ["hello"]).await;
    app.core.read(|s| assert_eq!(s.messages(general).unwrap().get(id).unwrap().delivery, Delivery::Sent));
    assert_eq!(server.count("POST /channels/11/messages"), 2);
    assert_eq!(server.body("POST /channels/11/messages")["nonce"], nonce);

    let missing = Outgoing { files: vec![Upload::file("/nowhere/file.png").unwrap()], ..Default::default() };
    assert_eq!(app.core.send(general, missing).await, Err(SendFailure::File));
    let nonce = app.core.read(|s| {
        let item = s.messages(general).unwrap().iter().next_back().unwrap().clone();
        assert_eq!(item.message.attachments[0].filename, "file.png");
        item.message.nonce.clone().unwrap()
    });
    app.core.cancel(general, &nonce);
    assert_eq!(app.texts(general), ["hello"]);
    assert!(app.core.retry(general, &nonce).await.is_err());
}

#[tokio::test]
async fn a_lost_connection_catches_up_on_what_is_displayed() {
    let server = Server::start("home").await;
    for n in 0..60 {
        server.write(GENERAL, 1000 + n, ANA, &format!("m{n}"));
    }
    let app = App::plain().await;
    let id = app.join(&server).await;
    let general = key(id, GENERAL);
    app.show(general).await;
    assert_eq!(app.texts(general).len(), 50);
    app.core.load_older(general);
    app.until(|_| app.texts(general).len() == 60).await;
    app.core.load_older(general);

    server.write(GENERAL, 2000, ANA, "missed");
    server.remove(GENERAL, 1059);
    server.drop_clients();
    app.until(|_| app.texts(general).last().is_some_and(|t| t == "missed")).await;
    let texts = app.texts(general);
    assert_eq!(texts.len(), 60);
    assert!(!texts.contains(&"m59".into()), "deleted while we were away");
    assert!(app.core.read(|s| s.instance(id).unwrap().connection == Connection::Online));
}

struct Plugin(Mutex<Vec<String>>);

impl Hooks for Plugin {
    fn before_send(&self, _: Key, content: String) -> String {
        content.replace("cat", "dog")
    }
    fn on_event(&self, _: InstanceId, event: &Event) {
        self.0.lock().push(event.name().to_owned());
    }
    fn on_delete(&self, message: &Message, _: Key) -> DeleteDecision {
        if message.content.contains("keep") { DeleteDecision::Keep } else { DeleteDecision::Remove }
    }
    fn on_edit(&self, before: &Message, _: Key) -> bool {
        before.content.contains("keep")
    }
    fn on_edited(&self, before: &Message, after: &Message, _: Key) {
        self.0.lock().push(format!("{} -> {}", before.content, after.content));
    }
    fn on_typing_stop(&self, channel: Key, user: Snowflake) {
        self.0.lock().push(format!("{user} stopped in {}", channel.id));
    }
    fn wants_recent_messages(&self) -> bool {
        true
    }
}

#[tokio::test]
async fn plugins_rewrite_and_retain() {
    let server = Server::start("home").await;
    server.write(GENERAL, 100, ANA, "keep me");
    server.write(GENERAL, 101, ANA, "forget me");
    let plugin = Arc::new(Plugin(Mutex::default()));
    let app = App::start(plugin.clone()).await;
    let id = app.join(&server).await;
    let (general, other) = (key(id, GENERAL), key(id, OTHER));
    // Received while the channel was closed, then deleted.
    server.dispatch("TYPING_START", json!({ "channel_id": OTHER.to_string(), "user_id": ANA.to_string() }));
    server.dispatch("MESSAGE_CREATE", message(OTHER, 200, ANA, "keep this too"));
    server.dispatch("MESSAGE_DELETE", json!({ "id": "200", "channel_id": OTHER.to_string() }));
    app.show(general).await;
    server.dispatch("MESSAGE_UPDATE", json!({ "id": "100", "channel_id": GENERAL.to_string(), "content": "keep it" }));
    let ids = json!(["100", "101"]);
    server.dispatch("MESSAGE_DELETE_BULK", json!({ "ids": ids, "channel_id": GENERAL.to_string() }));
    app.until(|_| app.texts(general) == ["keep it"]).await;
    app.core.read(|s| {
        let item = s.message(general, Snowflake(100)).unwrap();
        assert!(item.deleted_at.is_some());
        assert_eq!(item.edits[0].content, "keep me");
        assert_eq!(s.ghosts(), 2);
    });
    app.core.dismiss_message(general, Snowflake(100));
    assert!(app.texts(general).is_empty());
    app.show(other).await;
    assert_eq!(app.texts(other), ["keep this too"]);

    app.core.send(other, Outgoing::text("a cat")).await.unwrap();
    assert_eq!(server.body("POST /channels/12/messages")["content"], "a dog");
    app.core.show_local_message(other, "plugin", "only for you");
    assert_eq!(app.texts(other).last().unwrap(), "only for you");
    assert_eq!(server.count("POST /channels/12"), 1);
    let seen = plugin.0.lock();
    for expected in ["READY", "keep me -> keep it", "2 stopped in 12"] {
        assert_eq!(seen.iter().filter(|e| *e == expected).count(), 1, "{expected}: {seen:?}");
    }
}

#[tokio::test]
async fn reading_is_told_once_and_echoes_are_ignored() {
    let server = Server::start("home").await;
    server.write(GENERAL, 100, ANA, "one");
    let app = App::plain().await;
    let id = app.join(&server).await;
    let general = key(id, GENERAL);
    app.show(general).await;
    // What the interface says once the end is on screen.
    app.core.view(|v| v.set_at_bottom(PaneId(0), true));
    for n in 101..110 {
        server.dispatch("MESSAGE_CREATE", message(GENERAL, n, ANA, "more"));
    }
    app.until(|_| server.count("POST /channels/11/messages/109/ack") == 1).await;
    assert_eq!(server.lines().iter().filter(|l| l.ends_with("/ack")).count(), 1);
    // The confirmation comes after we read one more.
    server.dispatch("MESSAGE_CREATE", message(GENERAL, 110, ANA, "last"));
    server.dispatch("MESSAGE_ACK", json!({ "channel_id": GENERAL.to_string(), "message_id": "109" }));
    app.until(|_| app.texts(general).last().is_some_and(|t| t == "last")).await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    app.core.read(|s| assert!(!s.instance(id).unwrap().is_unread(general.id)));
    // Another device goes back.
    server
        .dispatch("MESSAGE_ACK", json!({ "channel_id": GENERAL.to_string(), "message_id": "105", "mention_count": 3 }));
    app.until(|c| c.read(|s| s.badge(id, Some(Snowflake(GUILD))).mentions == 3)).await;

    app.core.mark_unread(general, Snowflake(103)).await.unwrap();
    assert_eq!(server.body("POST /channels/11/messages/102/ack")["manual"], true);
    app.core.read(|s| {
        assert!(s.instance(id).unwrap().is_unread(general.id));
        assert_eq!(s.messages(general).unwrap().divider, Some(Snowflake(102)));
    });
    app.core.mark_all_read(id, Some(Snowflake(GUILD)));
    assert!(!app.core.read(|s| s.badge(id, Some(Snowflake(GUILD))).unread));

    // Marked unread on another device, while it is on screen here.
    app.core.view(|v| v.set_at_bottom(PaneId(0), true));
    let ack = json!({ "channel_id": GENERAL.to_string(), "message_id": "104", "mention_count": 1, "manual": true });
    server.dispatch("MESSAGE_ACK", ack);
    app.until(|c| c.read(|s| s.messages(general).unwrap().divider == Some(Snowflake(104)))).await;
    // Nothing reads it again on its own.
    app.core.go(Location::Channel(general));
    tokio::time::sleep(Duration::from_millis(30)).await;
    app.core.read(|s| assert!(s.instance(id).unwrap().is_unread(general.id)));
}

#[tokio::test]
async fn everything_is_read_at_once_and_back() {
    let (red, blue) = (Server::start("red").await, Server::start("blue").await);
    for server in [&red, &blue] {
        server.write(GENERAL, 100, ANA, "one");
    }
    let app = App::plain().await;
    let (r, b) = (app.join(&red).await, app.join(&blue).await);
    let mention = |id| {
        let mut message = message(OTHER, id, ANA, "<@1>");
        message["mentions"] = json!([{ "id": ME.to_string(), "username": "loic" }]);
        message
    };
    red.dispatch("MESSAGE_CREATE", mention(101));
    let mentions = |c: &turbocord_core::Core, id| c.read(|s| s.badge(id, Some(Snowflake(GUILD))).mentions);
    app.until(|c| mentions(c, r) == 1).await;
    let unread = |c: &turbocord_core::Core| {
        c.read(|s| {
            [key(r, GENERAL), key(r, OTHER), key(b, GENERAL)].map(|k| s.instance(k.instance).unwrap().is_unread(k.id))
        })
    };
    let acks = |server: &Server| server.lines().iter().filter(|l| l.contains("ack")).count();
    assert_eq!(unread(&app.core), [true; 3]);

    let read_all = |hold| {
        let core = app.core.clone();
        tokio::spawn(async move { core.read_everything(hold).await })
    };
    let long = Duration::from_secs(60);
    let reading = read_all(long);
    app.until(|c| c.read(|s| !s.has_unread())).await;
    assert_eq!(unread(&app.core), [false; 3]);
    // Someone calls us meanwhile.
    red.dispatch("MESSAGE_CREATE", mention(102));
    app.until(|c| mentions(c, r) == 1).await;
    assert!(app.core.undo_read_everything());
    reading.await.unwrap().unwrap();
    assert_eq!((unread(&app.core), mentions(&app.core, r)), ([true; 3], 2));
    assert!(!app.core.undo_read_everything(), "only once");
    assert_eq!((acks(&red), acks(&blue)), (0, 0));

    // Without undoing, each server learns it in one request. One of them fails.
    blue.break_down(Some("POST"));
    assert!(read_all(Duration::from_millis(50)).await.unwrap().is_err());
    assert_eq!(unread(&app.core), [false, false, true], "what a server does not know is unread again");
    assert_eq!((acks(&red), red.count("POST /read-states/ack-bulk")), (1, 1));
    let told = red.body("POST /read-states/ack-bulk")["read_states"].clone();
    let text = |v: &serde_json::Value| v.as_str().unwrap().to_owned();
    let mut told: Vec<_> =
        told.as_array().unwrap().iter().map(|s| (text(&s["channel_id"]), text(&s["message_id"]))).collect();
    told.sort();
    assert_eq!(told, [("11".into(), "100".into()), ("12".into(), "102".into())]);

    // Closing does not forget it.
    blue.break_down(None);
    let _reading = read_all(long);
    app.until(|c| c.read(|s| !s.has_unread())).await;
    app.core.shutdown().await;
    assert_eq!(blue.count("POST /channels/11/messages/100/ack"), 2);
}

#[tokio::test]
async fn what_comes_while_everything_is_read_stays_unread() {
    let server = Server::start("home").await;
    server.write(GENERAL, 100, ANA, "one");
    let app = App::plain().await;
    let id = app.join(&server).await;
    let general = key(id, GENERAL);
    let unread = |c: &turbocord_core::Core| c.read(|s| s.instance(id).unwrap().is_unread(general.id));
    let read_all = || {
        let core = app.core.clone();
        tokio::spawn(async move { core.read_everything(Duration::from_secs(60)).await })
    };
    let _reading = read_all();
    app.until(|c| !unread(c)).await;
    // The connection is lost, and nothing else came: still read.
    let sessions = server.commands(2).len();
    server.drop_clients();
    app.until(|_| server.commands(2).len() > sessions).await;
    app.until(|c| c.read(|s| s.instance(id).unwrap().connection == Connection::Online) && !unread(c)).await;
    // Written while we were away: nobody saw it.
    server.write(GENERAL, 200, ANA, "two");
    server.drop_clients();
    app.until(|_| server.commands(2).len() > sessions + 1).await;
    app.until(|c| c.read(|s| s.channel(general).unwrap().last_message_id == Some(Snowflake(200)))).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(unread(&app.core), "a message that came after the button was pressed");
    app.core.shutdown().await;
    assert_eq!(
        (server.count("POST /channels/11/messages/100/ack"), server.count("POST /channels/11/messages/200")),
        (1, 0)
    );
}

#[tokio::test]
async fn what_is_done_by_hand_wins_over_reading_everything() {
    let server = Server::start("home").await;
    server.write(GENERAL, 100, ANA, "one");
    server.write(GENERAL, 101, ANA, "two");
    server.write(OTHER, 102, ANA, "three");
    let app = App::plain().await;
    let id = app.join(&server).await;
    let (general, other) = (key(id, GENERAL), key(id, OTHER));
    server.dispatch("MESSAGE_CREATE", message(OTHER, 102, ANA, "three"));
    let unread =
        |c: &turbocord_core::Core| [general, other].map(|k| c.read(|s| s.instance(id).unwrap().is_unread(k.id)));
    app.until(|c| unread(c) == [true; 2]).await;
    let core = app.core.clone();
    let reading = tokio::spawn(async move { core.read_everything(Duration::from_secs(60)).await });
    app.until(|c| unread(c) == [false; 2]).await;
    // Another device wants to come back to the second message.
    server.dispatch("MESSAGE_ACK", json!({ "channel_id": "11", "message_id": "100", "manual": true }));
    app.until(|c| unread(c) == [true, false]).await;
    // This one goes to the other channel, up to its end, and leaves.
    app.show(other).await;
    app.core.view(|v| v.set_at_bottom(PaneId(0), true));
    app.core.go(Location::Friends);
    assert!(app.core.undo_read_everything());
    reading.await.unwrap().unwrap();
    assert_eq!(unread(&app.core), [true, false], "seen by hand");
    app.until(|_| server.count("POST /channels/12/messages/102/ack") == 1).await;
    assert_eq!(server.count("POST /channels/11/messages/"), 0);
}

#[tokio::test]
async fn several_messages_leave_in_turn_until_one_fails() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let general = key(app.join(&server).await, GENERAL);
    app.show(general).await;
    let texts = |all: &[&str]| all.iter().map(|t| Outgoing { literal: true, ..Outgoing::text(*t) }).collect::<Vec<_>>();
    let mut places = Vec::new();
    let sent = app.core.send_in_turn(general, texts(&["one", "/shrug", "three"]), |i| {
        // The former one arrived.
        places.push((i, server.count("POST /channels/11/messages")));
        true
    });
    sent.await.unwrap();
    assert_eq!(places, [(0, 0), (1, 1), (2, 2)]);
    app.until(|_| app.texts(general) == ["one", "/shrug", "three"]).await;

    let refuse = |i: usize| {
        if i == 1 {
            server.refuse_next(403, json!({ "code": 50013, "message": "Missing Permissions" }));
        }
        true
    };
    let failed = app.core.send_in_turn(general, texts(&["four", "five", "six"]), refuse).await;
    assert_eq!(failed, Err(Unfinished { next: 2, failure: Some(SendFailure::Forbidden) }));
    assert_eq!(server.count("POST /channels/11/messages"), 5, "the last one was not tried");
    let stopped = app.core.send_in_turn(general, texts(&["seven", "eight"]), |i| i == 0).await;
    assert_eq!(stopped, Err(Unfinished { next: 1, failure: None }));
}

#[tokio::test]
async fn hiding_that_we_type_takes_effect_at_once() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let general = key(app.join(&server).await, GENERAL);
    app.show(general).await;
    app.core.update_settings(|s| s.send_typing = false);
    app.core.typing(general);
    app.core.send(general, Outgoing::text("hello")).await.unwrap();
    assert_eq!(server.count("POST /channels/11/typing"), 0);
    app.core.update_settings(|s| s.send_typing = true);
    app.core.typing(general);
    app.until(|_| server.count("POST /channels/11/typing") == 1).await;
}

#[tokio::test]
async fn components_know_whom_to_call() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let general = key(app.join(&server).await, GENERAL);
    app.show(general).await;
    let mut menu = message(GENERAL, 100, ANA, "");
    menu["application_id"] = json!("77");
    menu["flags"] = json!(1 << 15);
    menu["components"] = json!([{ "type": 17, "components": [
        { "type": 1, "components": [{ "type": 3, "custom_id": "pick", "options": [{ "label": "A", "value": "a" }] }] },
    ] }]);
    server.dispatch("MESSAGE_CREATE", menu);
    app.until(|c| c.read(|s| s.message(general, Snowflake(100)).is_some())).await;
    let missing = app.core.interact(general, Snowflake(100), "other".into(), vec![]).await;
    assert!(matches!(missing, Err(Error::NotFound)));
    let nonce = app.core.interact(general, Snowflake(100), "pick".into(), vec!["a".into()]).await.unwrap();
    let sent = server.body("POST /interactions");
    assert_eq!((&sent["application_id"], &sent["message_flags"]), (&json!("77"), &json!(1 << 15)));
    assert_eq!(sent["data"], json!({ "component_type": 3, "type": 3, "custom_id": "pick", "values": ["a"] }));
    assert_eq!((sent["guild_id"].as_str(), sent["nonce"].as_str()), (Some("10"), Some(nonce.as_str())));
}

#[tokio::test]
async fn the_account_is_shared_with_other_devices() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    let status = |c: &turbocord_core::Core| c.read(|s| s.instance(id).unwrap().account.status);
    app.until(|c| status(c).is_some()).await;
    server.dispatch("USER_SETTINGS_UPDATE", json!({ "status": "dnd" }));
    app.until(|c| status(c) == Some(turbocord_model::Status::Dnd)).await;
    app.until(|_| server.commands(3).last().is_some_and(|c| c["status"] == "dnd")).await;

    // The order of the guilds goes to the account, which then decides again.
    let folder = RailFolder { id: 5, name: Some("Work".into()), guilds: vec![Snowflake(GUILD)], ..Default::default() };
    app.core.edit_rail(id, |entries| *entries = vec![RailEntry::Folder(folder)]);
    app.until(|c| c.read(|s| s.saved.rail.iter().any(|r| !r.custom))).await;
    let folders = &server.body("PATCH /users/@me/settings")["guild_folders"];
    assert_eq!(*folders, json!([{ "id": 5, "name": "Work", "color": null, "guild_ids": ["10"] }]));
    server.dispatch("USER_SETTINGS_UPDATE", json!({ "guild_folders": [{ "id": null, "guild_ids": ["10"] }] }));
    app.until(|c| c.read(|s| matches!(s.rail()[0].items[..], [RailItem::Guild { .. }]))).await;
}

#[tokio::test]
async fn only_what_is_displayed_is_subscribed() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    app.core.view(|v| v.members = Some([0, 30]));
    app.show(key(id, GENERAL)).await;
    let last = || server.commands(37).last().map(|c| c["subscriptions"]["10"].clone()).unwrap_or_default();
    app.until(|_| last()["channels"]["11"] == json!([[0, 99]])).await;
    assert_eq!((&last()["typing"], &last()["threads"]), (&json!(true), &json!(true)));
    app.core.go(Location::Channel(key(id, OTHER)));
    app.until(|_| last()["channels"]["12"].is_array()).await;
    // Hidden: messages still arrive, the rest does not.
    app.core.view(|v| v.visible = false);
    app.until(|_| last()["typing"] == false && last()["channels"] == json!({})).await;
    app.core.view(|v| v.visible = true);
    app.core.set_typing_everywhere(true);
    app.core.go(Location::Friends);
    app.until(|_| last()["typing"] == true && last()["threads"] == false).await;
    app.core.set_typing_everywhere(false);
    app.until(|_| last()["typing"] == false).await;
}

#[tokio::test]
async fn nothing_wakes_while_nothing_happens() {
    let server = Server::start("home").await;
    let mut app = App::plain().await;
    let id = app.join(&server).await;
    app.show(key(id, GENERAL)).await;
    app.until(|_| server.count("GET /users/@me/settings") == 1).await;
    app.drain().await;
    assert_eq!(app.drain().await, (vec![], vec![]));
    let presence = json!({ "user": { "id": "77" }, "status": "idle", "guild_id": GUILD.to_string() });
    let typing = json!({ "channel_id": OTHER.to_string(), "guild_id": GUILD.to_string(), "user_id": "77" });
    for _ in 0..50 {
        server.dispatch("PRESENCE_UPDATE", presence.clone());
        server.dispatch("TYPING_START", typing.clone());
        tokio::task::yield_now().await;
    }
    assert_eq!(app.drain().await, (vec![], vec![]));
    server.dispatch("MESSAGE_CREATE", message(GENERAL, 300, ANA, "hi"));
    let (changes, _) = app.drain().await;
    assert!(changes.contains(&Change::Messages(key(id, GENERAL))));
}

#[tokio::test]
async fn a_refused_token_asks_to_log_in_again() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let login = app.core.log_in(server.endpoints()).unwrap();
    assert!(matches!(login.token("wrong").await, Err(Error::Client(turbocord_core::client::Error::Unauthorized))));
    assert!(app.core.read(|s| s.instances.is_empty()));
    let id = app.join(&server).await;
    app.core.log_out(id).await.unwrap();
    assert!(app.core.read(|s| s.instance(id).unwrap().connection == Connection::LoggedOut));
    app.core.reconnect(id).await.unwrap();
    assert!(app.core.read(|s| s.instance(id).unwrap().connection == Connection::LoggedOut), "no token left");
    assert!(matches!(app.core.pins(key(id, GENERAL)).await, Err(Error::LoggedOut)));
    assert_eq!(app.join(&server).await, id, "the same entry is used again");
    app.core.disconnect(id);
    assert!(app.core.read(|s| s.instance(id).unwrap().connection == Connection::Off));
    app.core.reconnect(id).await.unwrap();
    app.until(|c| c.read(|s| s.instance(id).unwrap().connection == Connection::Online)).await;
}

#[tokio::test]
async fn a_timed_mute_ends() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    let muted = |c: &turbocord_core::Core| c.read(|s| s.instance(id).unwrap().channel_settings(Snowflake(OTHER)).muted);
    app.core.mute(key(id, OTHER), Some(Duration::from_millis(300))).await.unwrap();
    assert!(muted(&app.core) && app.core.read(|s| s.muted_until(key(id, OTHER)).is_some()));
    let sent = server.body("PATCH /users/@me/guilds/10/settings");
    assert!(sent["channel_overrides"]["12"]["mute_config"]["end_time"].is_string());
    app.until(|c| !muted(c)).await;
    app.core.mute(key(id, OTHER), None).await.unwrap();
    assert!(muted(&app.core) && app.core.read(|s| s.muted_until(key(id, OTHER)).is_none()));

    // Set on another device, for the whole guild. One already over does not count.
    let guild_muted =
        |c: &turbocord_core::Core| c.read(|s| s.instance(id).unwrap().channel_settings(Snowflake(GENERAL)).guild_muted);
    for (delay, expected) in [(300, true), (-1000, false)] {
        let end = clock::to_iso(clock::now_ms().saturating_add_signed(delay));
        let settings = json!({ "guild_id": GUILD.to_string(), "muted": true, "suppress_roles": expected,
            "mute_config": { "end_time": end, "selected_time_window": 900 } });
        server.dispatch("USER_GUILD_SETTINGS_UPDATE", settings);
        if expected {
            app.until(guild_muted).await;
            assert!(app.core.read(|s| s.muted_until(key(id, GUILD)).is_some()));
        }
        app.until(|c| !guild_muted(c)).await;
    }
}

#[tokio::test]
async fn settings_that_arrive_late_do_not_undo_a_choice() {
    let server = Server::start("home").await;
    server.slow_settings(Duration::from_millis(300));
    let app = App::plain().await;
    let id = app.join(&server).await;
    let custom = CustomStatus { text: Some("Lunch".into()), ..Default::default() };
    app.core.set_status(id, Status::Idle, Some(custom)).await.unwrap();
    app.until(|c| c.read(|s| s.instance(id).unwrap().account.locale.is_some())).await;
    app.core.read(|s| {
        let account = &s.instance(id).unwrap().account;
        assert_eq!(account.status, Some(Status::Idle));
        assert_eq!(account.custom_status.as_ref().and_then(|c| c.text.as_deref()), Some("Lunch"));
    });
}

#[tokio::test]
async fn a_custom_status_ends() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    let status = |c: &turbocord_core::Core| {
        c.read(|s| s.instance(id).unwrap().account.custom_status.as_ref().and_then(|c| c.text.clone()))
    };
    let set = |delay: i64| CustomStatus {
        text: Some("Lunch".into()),
        expires_at: Some(clock::to_iso(clock::now_ms().saturating_add_signed(delay))),
        ..Default::default()
    };
    app.core.set_status(id, Status::Idle, Some(set(2000))).await.unwrap();
    assert_eq!(status(&app.core).as_deref(), Some("Lunch"));
    app.until(|c| status(c).is_none()).await;
    // The others are told too, and the rest stays as it was.
    app.until(|_| server.body("PATCH /users/@me/settings")["custom_status"].is_null()).await;
    assert_eq!(server.body("PATCH /users/@me/settings")["status"], "idle");
}

#[tokio::test]
async fn the_inspector_only_works_in_developer_mode() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    assert!(app.core.devtools().since(0).is_empty());
    app.core.update_settings(|s| s.developer_mode = true);
    app.show(key(id, GENERAL)).await;
    let entries = app.core.devtools().since(0);
    assert!(!entries.is_empty() && entries.iter().all(|e| e.instance == id));
    assert!(!format!("{entries:?}").contains(server.token()));
    let stats = app.core.stats();
    assert_eq!((stats.instances[0].channels, stats.instances[0].windows), (2, 1));
    assert!(stats.instances[0].network.unwrap().frames_received > 0);
    app.core.update_settings(|s| s.developer_mode = false);
    assert!(app.core.devtools().since(0).is_empty());
}

#[tokio::test]
async fn gif_keys_stay_in_the_keyring() {
    let app = App::plain().await;
    assert_eq!(app.core.gif_sources(None), [GifSource::Favourites]);
    app.core.set_gif_key(GifSource::Giphy, Some("the-key".into())).await.unwrap();
    app.core.update_settings(|s| s.gifs.folder = Some("/nowhere".into()));
    assert_eq!(app.core.gif_sources(None), [GifSource::Giphy, GifSource::Favourites, GifSource::Folder]);
    app.core.update_settings(|s| s.gifs.giphy = false);
    let found = app.core.all_gifs(None, "cat").await;
    assert_eq!(found.len(), 2);
    assert!(found[0].1.is_ok() && found[1].1.is_err(), "each source fails on its own");
    app.core.shutdown().await;
    let config = std::fs::read_to_string(app.dir.path().join("config.toml")).unwrap();
    assert!(!config.contains("the-key"));
}

/// Without a runtime of ours, as the interface would call it.
#[test]
fn works_from_any_executor() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start("home"));
    futures::executor::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut config = turbocord_core::CoreConfig::new(dir.path(), "en");
        config.secrets = Arc::new(turbocord_core::MemoryStore::default());
        let (core, mut changes) = turbocord_core::Core::start(config, Arc::new(turbocord_core::NoHooks)).await.unwrap();
        let id = core.log_in(server.endpoints()).unwrap().token(server.token()).await.unwrap();
        while !core.read(|s| s.instance(id).is_some_and(|i| i.ready)) {
            let changes = changes.recv().await.unwrap();
            assert!(!changes.notices.iter().any(|n| matches!(n, Notice::LoginExpired(_))));
        }
        core.send(key(id, GENERAL), Outgoing::text("hi")).await.unwrap();
        core.shutdown().await;
        drop(core);
        while changes.recv().await.is_some() {}
    });
}

#[tokio::test]
async fn an_archived_thread_is_found_again_after_a_new_session() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    let (old, refused) = (key(id, 77), key(id, 78));
    app.show(old).await;
    server.drop_clients();
    app.until(|c| c.read(|s| s.instance(id).unwrap().connection != Connection::Online)).await;
    app.until(|c| c.read(|s| s.instance(id).unwrap().connection == Connection::Online)).await;
    app.until(|c| c.read(|s| s.channel(old).is_some() && s.messages(old).is_some_and(|w| w.ready))).await;

    // What was refused stays so, whatever else happens.
    app.core.go(Location::Channel(refused));
    app.until(|core| core.read(|s| s.is_gone(refused))).await;
    app.core.view(|v| v.focused = false);
    app.core.view(|v| v.focused = true);
    assert!(app.core.read(|s| s.is_gone(refused)));
    assert_eq!(server.count("GET /channels/78"), 1, "asked once");
    // A new session may bring the right to see it.
    server.drop_clients();
    app.until(|_| server.count("GET /channels/78") == 2).await;
}

#[tokio::test]
async fn a_channel_deleted_on_screen_is_gone() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let general = key(app.join(&server).await, GENERAL);
    app.show(general).await;
    let deleted = json!({ "id": GENERAL.to_string(), "guild_id": GUILD.to_string(), "type": 0 });
    server.dispatch("CHANNEL_DELETE", deleted);
    app.until(|c| c.read(|s| s.is_gone(general))).await;
    assert_eq!(server.lines().iter().filter(|l| *l == "GET /channels/11").count(), 0, "{:?}", server.lines());
}

/// A keyring that waits for the user to unlock it.
struct Locked(turbocord_core::MemoryStore, std::sync::atomic::AtomicBool);

impl turbocord_core::SecretStore for Locked {
    fn get(&self, name: &str) -> Result<Option<turbocord_core::client::Token>, Error> {
        while self.1.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.0.get(name)
    }
    fn set(&self, name: &str, secret: &turbocord_core::client::Token) -> Result<(), Error> {
        self.0.set(name, secret)
    }
    fn delete(&self, name: &str) -> Result<(), Error> {
        self.0.delete(name)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changing_ones_mind_while_the_keyring_is_locked() {
    use std::sync::atomic::Ordering::Relaxed;
    let server = Server::start("home").await;
    let store = Arc::new(Locked(Default::default(), false.into()));
    let dir = tempfile::tempdir().unwrap();
    let start = || {
        let mut config = turbocord_core::CoreConfig::new(dir.path(), "fr");
        config.runtime = Some(tokio::runtime::Handle::current());
        config.secrets = store.clone();
        turbocord_core::Core::start(config, Arc::new(turbocord_core::NoHooks))
    };
    let (core, changes) = start().await.unwrap();
    let id = core.log_in(server.endpoints()).unwrap().token(server.token()).await.unwrap();
    core.shutdown().await;
    drop((core, changes));

    store.1.store(true, Relaxed);
    let (core, _changes) = start().await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    core.disconnect(id);
    store.1.store(false, Relaxed);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let state = |core: &turbocord_core::Core| {
        core.read(|s| s.instance(id).map(|i| (i.connection, i.config.connect, core.latency(id).is_some())))
    };
    assert_eq!(state(&core).map(|s| (s.0, s.1)), Some((Connection::Off, false)), "the user went offline");

    // Removed this time: no connection may be left behind.
    core.reconnect(id).await.unwrap();
    core.shutdown().await;
    store.1.store(true, Relaxed);
    let core = core.clone();
    let again = tokio::spawn({
        let core = core.clone();
        async move { core.reconnect(id).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let removed = tokio::spawn({
        let core = core.clone();
        async move { core.remove_instance(id).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    store.1.store(false, Relaxed);
    removed.await.unwrap().unwrap();
    again.await.unwrap().unwrap();
    assert!(core.read(|s| s.instance(id).is_none()));
    assert_eq!(core.rate_limits(id), [], "a connection is left");
}

#[tokio::test]
async fn opening_a_channel_reads_nothing_until_its_end_is_seen() {
    let server = Server::start("home").await;
    for n in 0..60 {
        server.write(GENERAL, (1000 + n) << 40, ANA, &format!("m{n}"));
    }
    let app = App::plain().await;
    let general = key(app.join(&server).await, GENERAL);
    app.show(general).await;
    // Laid out: the line of the new messages is on screen, the end far below.
    app.core.view(|v| v.set_at_bottom(PaneId(0), false));
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert_eq!(server.count("POST /channels/11/messages/"), 0, "{:?}", server.lines());
    app.core.view(|v| v.set_at_bottom(PaneId(0), true));
    app.until(|_| server.count("POST /channels/11/messages/") == 1).await;

    // Gone and back before the interface could look: it has to say it again.
    let moves = app.core.read(|s| s.moves(PaneId(0)));
    app.core.go(Location::Friends);
    app.core.go(Location::Channel(general));
    app.core.read(|s| assert_eq!((s.moves(PaneId(0)), s.view.at_bottom.len()), (moves + 2, 0)));
}

#[tokio::test]
async fn each_pane_lives_on_its_own_server() {
    let (red, blue) = (Server::start("red").await, Server::start("blue").await);
    red.write(GENERAL, 100, ANA, "from red");
    blue.write(GENERAL, 100, ANA, "from blue");
    let app = App::plain().await;
    let (r, b) = (app.join(&red).await, app.join(&blue).await);
    let (in_red, in_blue) = (key(r, GENERAL), key(b, GENERAL));
    app.core.view(|v| v.members = Some([0, 30]));
    app.show(in_red).await;
    let left = app.core.read(|s| s.tabs().active_pane().id);
    app.core.tabs(|t| t.open_split(left, Side::Right, Location::Channel(in_blue))).unwrap();
    let right = app.core.read(|s| s.tabs().active_pane().id);
    // Both are loaded and subscribed to; only the active one lists its members.
    app.until(|c| c.read(|s| s.messages(in_blue).is_some_and(|w| w.ready))).await;
    let last =
        |server: &Server| server.commands(37).last().map(|c| c["subscriptions"]["10"].clone()).unwrap_or_default();
    app.until(|_| last(&blue)["channels"]["11"].is_array()).await;
    app.until(|_| last(&red)["typing"] == true && last(&red)["channels"] == json!({})).await;

    // What arrives at the end of either is read, there and nowhere else.
    app.core.view(|v| v.at_bottom.extend([left, right]));
    red.dispatch("MESSAGE_CREATE", message(GENERAL, 101, ANA, "again"));
    app.until(|_| red.count("POST /channels/11/messages/101/ack") == 1).await;
    assert_eq!(blue.count("POST /channels/11/messages/101/ack"), 0);
    app.core.view(|v| v.set_at_bottom(left, false));
    red.dispatch("MESSAGE_CREATE", message(GENERAL, 102, ANA, "unseen"));
    app.until(|_| app.texts(in_red).last().is_some_and(|t| t == "unseen")).await;
    assert!(app.core.read(|s| s.instance(r).unwrap().is_unread(in_red.id)));

    // The window is small: the other pane is not looked at any more, then comes back.
    app.core.view(|v| v.set_at_bottom(left, true));
    app.until(|c| c.read(|s| !s.instance(r).unwrap().is_unread(in_red.id))).await;
    let moves = app.core.read(|s| (s.moves(left), s.moves(right)));
    app.core.view(|v| v.alone = true);
    app.until(|_| red.commands(37).last().is_some_and(|c| c["subscriptions"]["10"]["typing"] != true)).await;
    red.dispatch("MESSAGE_CREATE", message(GENERAL, 103, ANA, "hidden"));
    app.until(|c| c.read(|s| s.instance(r).unwrap().is_unread(in_red.id))).await;
    app.core.view(|v| v.alone = false);
    app.core.read(|s| {
        assert_eq!((s.moves(left), s.moves(right)), (moves.0 + 1, moves.1), "it has to be laid out again");
        assert!(!s.view.at_bottom.contains(&left) && s.view.at_bottom.contains(&right));
    });
    app.until(|_| last(&red)["typing"] == true).await;

    // An answer that comes late goes to the pane that asked.
    let mut asked = Box::pin(app.core.go_to_channel(key(b, 77)));
    assert!(futures::poll!(&mut asked).is_pending());
    app.core.tabs(|t| t.focus(left));
    asked.await.unwrap();
    app.core.read(|s| {
        assert_eq!(s.tabs().pane(right).unwrap().active().location, Location::Channel(key(b, 77)));
        assert_eq!(s.tabs().pane(left).unwrap().active().location, Location::Channel(in_red));
        assert_eq!(s.tabs().active_pane().id, left, "where one may be writing");
    });
    app.core.set_draft(in_blue, "not for others");

    // Its account gone, a pane goes too.
    app.core.remove_instance(b).await.unwrap();
    app.core.read(|s| {
        assert_eq!((s.tabs().panes().len(), s.tabs().active_pane().id), (1, left));
        assert_eq!(s.shown_channels(), [in_red]);
    });
    // The message field that was there gives its text back after that.
    app.core.set_draft(in_blue, "not for others");
    assert_eq!(app.core.read(|s| s.draft(in_blue).map(str::to_owned)), None);
}

#[tokio::test]
async fn a_place_that_is_left_is_left_in_every_pane() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    let (general, other) = (key(id, GENERAL), key(id, OTHER));
    app.show(general).await;
    let left = app.core.read(|s| s.tabs().active_pane().id);
    app.core.tabs(|t| {
        t.open_split(left, Side::Right, Location::Channel(other));
        t.open_split(left, Side::Bottom, Location::Channel(general));
    });
    let shown = || app.core.read(|s| s.shown_channels());
    assert_eq!(shown().len(), 2, "each one once");
    app.core.reveal(Location::Channel(other));
    app.core.read(|s| assert_eq!((s.tabs().active().location.channel(), s.tabs().all().count()), (Some(other), 3)));
    app.core.leave(&app.core.shown_of(general));
    assert_eq!(shown(), [other]);
    let shown_of_guild = app.core.shown_of(key(id, GUILD));
    app.core.leave(&shown_of_guild);
    assert_eq!(shown(), []);
    app.core.read(|s| assert_eq!(s.tabs().panes().len(), 3));
}

#[tokio::test]
async fn an_answer_that_fails_is_kept_where_the_channel_was_never_opened() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let general = key(app.join(&server).await, GENERAL);
    server.write(GENERAL, 1000 << 40, ANA, "before");
    server.refuse_next(403, json!({ "code": 50009, "message": "Channel verification level is too high" }));
    // As from the field of a notification.
    let failure = app.core.send(general, Outgoing::text("precious words")).await;
    assert_eq!(failure, Err(SendFailure::NotVerified));
    app.show(general).await;
    assert_eq!(app.texts(general), ["before", "precious words"]);
}

#[tokio::test]
async fn sending_leaves_the_draft_alone() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let general = key(app.join(&server).await, GENERAL);
    app.core.set_draft(general, "a long text under way");
    // What a notification or an extension does.
    app.core.send(general, Outgoing::text("ok")).await.unwrap();
    assert_eq!(app.core.read(|s| s.draft(general).map(str::to_owned)).as_deref(), Some("a long text under way"));
    let sent = server.body("POST /channels/11/messages");
    assert_eq!((sent["nonce"].is_string(), &sent["enforce_nonce"]), (true, &json!(true)));
}

#[tokio::test]
async fn the_address_of_another_server_does_not_redirect_an_account() {
    let (good, evil) = (Server::start("good").await, Server::start("evil").await);
    let app = App::plain().await;
    let id = app.join(&good).await;
    let saved = |app: &App| app.core.read(|s| s.instance(id).unwrap().config.endpoints.clone());
    let before = saved(&app);
    // The API of the first, the gateway of the second under another host.
    let mut forged = good.endpoints();
    forged.gateway = evil.endpoints().gateway;
    forged.gateway.set_host(Some("localhost")).unwrap();
    let again = app.core.log_in(forged).unwrap().token(good.token()).await.unwrap();
    assert_eq!((again, saved(&app)), (id, before));
    app.until(|c| c.read(|s| s.instance(id).unwrap().connection == Connection::Online)).await;
    assert_eq!(evil.tokens(), Vec::<String>::new());
    assert!(evil.commands(2).is_empty(), "the token went to the other server");
}

/// What a hostile or a broken server can say about a call. Real ones are in `calls`.
#[tokio::test]
async fn a_call_only_follows_its_own_server_and_session() {
    const LOUNGE: u64 = 20;
    let (red, blue) = (Server::start("red").await, Server::start("blue").await);
    let mut app = App::plain().await;
    let (r, b) = (app.join(&red).await, app.join(&blue).await);
    let lounge = |id: u64| json!({ "id": id.to_string(), "type": 2, "name": "Lounge", "guild_id": GUILD.to_string() });
    for server in [&red, &blue] {
        server.dispatch("CHANNEL_CREATE", lounge(LOUNGE));
        server.dispatch("CHANNEL_CREATE", lounge(LOUNGE + 1));
    }
    let (here, there) = (key(r, LOUNGE), key(b, LOUNGE));
    app.until(|c| c.read(|s| s.channel(here).is_some() && s.channel(there).is_some())).await;
    assert!(matches!(app.core.join_call(key(r, GENERAL)), Err(Error::Call(CallEnd::Gone))));
    assert!(matches!(app.core.join_call(key(r, 99)), Err(Error::Call(CallEnd::Gone))));
    let state = |session: &str, channel: Option<u64>| {
        let channel = channel.map(|c| c.to_string());
        json!({ "guild_id": GUILD.to_string(), "user_id": ME.to_string(), "session_id": session, "channel_id": channel })
    };
    let offer =
        |endpoint: Option<&str>| json!({ "token": "hush", "guild_id": GUILD.to_string(), "endpoint": endpoint });

    app.core.join_call(here).unwrap();
    app.until(|_| red.commands(4).len() == 1).await;
    let asked =
        json!({ "guild_id": "10", "channel_id": "20", "self_mute": false, "self_deaf": false, "self_video": false });
    assert_eq!((red.commands(4)[0].clone(), blue.commands(4).len()), (asked, 0));
    // Another server, another device, another channel, then nothing to connect to.
    blue.dispatch("VOICE_SERVER_UPDATE", offer(Some("example.org")));
    blue.dispatch("VOICE_STATE_UPDATE", state("session-of-red", None));
    red.dispatch("VOICE_STATE_UPDATE", state("another", Some(LOUNGE)));
    red.dispatch("VOICE_STATE_UPDATE", state("session-of-red", Some(LOUNGE + 1)));
    red.dispatch("VOICE_STATE_UPDATE", state("session-of-red", None));
    red.dispatch("VOICE_STATE_UPDATE", state("session-of-red", Some(LOUNGE)));
    red.dispatch("VOICE_SERVER_UPDATE", offer(None));
    red.dispatch("CHANNEL_CREATE", lounge(LOUNGE + 2));
    app.until(|c| c.read(|s| s.channel(key(r, LOUNGE + 2)).is_some())).await;
    app.drain().await;
    let call = app.core.read(|s| s.call.clone()).unwrap();
    assert_eq!((call.channel, call.status, call.since), (here, CallStatus::Joining, None));
    // The token of a call only goes to its own server.
    red.dispatch("VOICE_SERVER_UPDATE", offer(Some("voice.example.org:443")));
    app.until(|c| c.read(|s| s.call.is_none())).await;
    let (changes, notices) = app.drain().await;
    assert!(changes.contains(&Change::Call));
    assert_eq!(notices, [Notice::CallEnded { channel: here, why: CallEnd::Incompatible }]);
    app.until(|_| red.commands(4).last().is_some_and(|c| c["channel_id"].is_null())).await;

    // Muted beforehand, which the server is told. Then it does not answer.
    app.core.mute_self(true);
    app.core.join_call(there).unwrap();
    app.until(|_| blue.commands(4).len() == 1).await;
    assert_eq!(blue.commands(4)[0]["self_mute"], true);
    tokio::time::sleep(Duration::from_secs(9)).await;
    assert!(app.core.read(|s| s.call.is_some()));
    app.until(|c| c.read(|s| s.call.is_none())).await;
    assert_eq!(app.drain().await.1, [Notice::CallEnded { channel: there, why: CallEnd::NoAnswer }]);
    assert_eq!((red.commands(4).len(), blue.commands(4).len()), (2, 2));
}

#[tokio::test]
async fn nothing_is_shown_nor_watched_outside_of_a_call() {
    use turbocord_core::{
        state::{Share, VideoEnd, VideoId},
        video::{self, Settings, Source},
    };
    let app = App::plain().await;
    let person = Key::new(InstanceId(1), Snowflake(2));
    let why = |result: Result<(), Error>| match result {
        Err(Error::Video(why)) => why,
        other => panic!("{other:?}"),
    };
    let (channel, settings) = (Key::new(InstanceId(1), Snowflake(3)), Settings::default());
    let share = Share { channel, source: Source::Chooser, name: String::new(), settings, sound: None };
    assert_eq!(why(app.core.start_sharing(share)), VideoEnd::NoCall);
    assert_eq!(why(app.core.turn_camera(Some((Source::Camera(None), Settings::default())))), VideoEnd::NoCall);
    assert_eq!(why(app.core.watch(person)), VideoEnd::NoCall);
    let feed = app.core.video(VideoId { person, screen: true }, (100, 100));
    assert_eq!(why(feed.map(|_| ())), VideoEnd::NothingShared);
    // There is nothing to stop.
    app.core.stop_sharing();
    app.core.stop_watching(person);
    app.core.turn_camera(None).unwrap();
    // What this computer can show depends on it, but it always answers, and says why when it cannot.
    if let Err(error) = app.core.video_offers().await {
        assert!(matches!(why(Err(error)), VideoEnd::Failed(e) if e != video::Error::NoAnswer));
    }
    app.core.video_codecs().await.unwrap();
}
