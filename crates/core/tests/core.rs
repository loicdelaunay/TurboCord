mod common;

use common::*;
use parking_lot::Mutex;
use serde_json::json;
use std::{sync::Arc, time::Duration};
use turbocord_core::{
    Change, DeleteDecision, Error, Hooks, InstanceId, Key, Location, Notice, Outgoing, Snowflake,
    client::Upload,
    gif::GifSource,
    state::{Connection, Delivery, SendFailure},
};
use turbocord_model::{Event, Message};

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
        assert_eq!(s.draft(general), None);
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
    assert!(plugin.0.lock().iter().any(|e| e == "READY"));
}

#[tokio::test]
async fn reading_is_told_once_and_echoes_are_ignored() {
    let server = Server::start("home").await;
    server.write(GENERAL, 100, ANA, "one");
    let app = App::plain().await;
    let id = app.join(&server).await;
    let general = key(id, GENERAL);
    app.show(general).await;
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
