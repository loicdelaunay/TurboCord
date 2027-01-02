//! Ignoring someone, answering strangers and super reactions, as the server is asked.

#[expect(dead_code, reason = "shared with the other tests")]
mod common;

use common::*;
use serde_json::{Value, json};
use turbocord_core::{Error, Key, Location, Snowflake, client, state::Badge};
use turbocord_model::{Emoji, Reaction};

fn fire() -> Emoji {
    Emoji { name: Some("🔥".into()), ..Default::default() }
}

fn reactions(app: &App, channel: Key) -> Vec<Reaction> {
    app.core.read(|s| s.message(channel, Snowflake(100)).unwrap().message.reactions.clone())
}

#[tokio::test]
async fn super_reactions_show_at_once_and_go_when_refused() {
    let server = Server::start("home").await;
    server.write(GENERAL, 100, ANA, "look");
    let app = App::plain().await;
    let channel = key(app.join(&server).await, GENERAL);
    app.show(channel).await;
    let route = "/channels/11/messages/100/reactions/%F0%9F%94%A5";

    // This server never spoke of them: it is not asked.
    let refused = app.core.toggle_super_reaction(channel, Snowflake(100), fire()).await;
    assert!(matches!(refused, Err(Error::Client(client::Error::Unsupported))), "{refused:?}");
    assert_eq!(server.count("PUT"), 0);

    let event = |kind: u8| {
        json!({ "user_id": ANA.to_string(), "channel_id": GENERAL.to_string(), "message_id": "100",
            "emoji": { "name": "🔥" }, "type": kind, "burst_colors": ["#f0ca59"] })
    };
    server.dispatch("MESSAGE_REACTION_ADD", event(1));
    app.until(|_| !reactions(&app, channel).is_empty()).await;
    app.core.toggle_super_reaction(channel, Snowflake(100), fire()).await.unwrap();
    assert_eq!(server.count(&format!("PUT {route}/@me?type=1")), 1);
    let given = &reactions(&app, channel)[0];
    assert_eq!((given.counts().burst, given.me_burst, given.me), (2, true, false));

    // None is left this week, for instance.
    app.core.toggle_super_reaction(channel, Snowflake(100), fire()).await.unwrap();
    assert_eq!(server.count(&format!("DELETE {route}/1/@me")), 1);
    server.break_down(Some("PUT /channels/11/messages/100/reactions"));
    assert!(app.core.toggle_super_reaction(channel, Snowflake(100), fire()).await.is_err());
    let left = &reactions(&app, channel)[0];
    assert_eq!((left.counts().burst, left.me_burst), (1, false));
}

fn request(id: u64, user: u64) -> Value {
    json!({ "id": id.to_string(), "type": 1, "is_message_request": true, "last_message_id": "100",
        "recipients": [{ "id": user.to_string(), "username": "stranger" }] })
}

#[tokio::test]
async fn a_stranger_is_accepted_or_not() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    server.dispatch("CHANNEL_CREATE", request(500, 50));
    server.dispatch("CHANNEL_CREATE", request(501, 51));
    app.until(|core| core.read(|s| s.message_requests(None).len() == 2)).await;
    assert!(app.core.read(|s| s.conversations(None).is_empty()));

    app.core.go(Location::requests());
    assert!(app.core.read(|s| s.shows_private_channels()));
    app.core.accept_request(key(id, 500)).await.unwrap();
    assert_eq!(server.body("PUT /channels/500/recipients/@me"), json!({ "consent_status": 2 }));
    app.core.refuse_request(key(id, 501)).await.unwrap();
    assert_eq!(server.count("DELETE /channels/501/recipients/@me"), 1);
    app.core.read(|s| {
        assert_eq!(s.conversations(None).iter().map(|c| c.key).collect::<Vec<_>>(), [key(id, 500)]);
        assert!(s.message_requests(None).is_empty() && s.channel(key(id, 501)).is_none());
        assert_eq!(s.channel(key(id, 500)).unwrap().recipient_ids, [Snowflake(50)]);
    });
}

#[tokio::test]
async fn ignoring_someone_shows_at_once() {
    let server = Server::start("home").await;
    let app = App::plain().await;
    let id = app.join(&server).await;
    let ana = key(id, ANA);
    let ignored = || app.core.read(|s| s.instance(id).unwrap().is_ignored(ana.id));
    app.core.ignore(ana, true).await.unwrap();
    assert!(ignored());
    assert_eq!(server.count("PUT /users/@me/relationships/2/ignore"), 1);
    assert_eq!(app.core.read(|s| s.badge(id, None)), Badge::default());
    app.core.ignore(ana, false).await.unwrap();
    assert!(!ignored());
    assert!(app.core.read(|s| s.instance(id).unwrap().relationships.is_empty()), "nothing is left between us");
    server.break_down(Some("PUT /users/@me/relationships"));
    assert!(app.core.ignore(ana, true).await.is_err() && !ignored());
}
