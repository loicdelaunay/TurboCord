//! Ignoring someone on a server of this computer, and the page of those who wrote without knowing us.

use super::{App, Key, Location, Outgoing, TestAppContext};
use crate::menus;

#[gpui_kit::test]
fn someone_ignored_is_folded_and_the_menu_says_how_to_stop(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    let channel = app.channels[0];
    app.core.go(Location::Channel(channel));
    // There is no desktop here to show one on.
    app.core.update_settings(|s| s.notifications.enabled = false);
    let bob = app.guest("bob");
    let (guild, person) = (app.guild(), channel.with(bob.user));
    let sent = bob.core.send(Key::new(bob.id, channel.id), Outgoing::text("hello"));
    app._runtime.block_on(sent).unwrap();
    app.until(|s| s.messages(channel).is_some_and(|w| w.iter().any(|i| i.message.content == "hello")));
    app.settle();
    let id = app.core.read(|s| s.messages(channel).unwrap().iter().last().unwrap().message.id);
    let folded = format!("folded-{id}");
    assert!(app.bounds(&folded).is_none());
    let labels = |app: &mut App| app.cx.update(|_, cx| menus::user::labels(guild, bob.user, cx));
    let has = |labels: &[String], wanted: &str| labels.iter().any(|l| l == wanted);
    let before = labels(&mut app);
    assert!(has(&before, "Ignore") && has(&before, "Block"), "{before:?}");

    app._runtime.block_on(app.core.ignore(person, true)).unwrap();
    app.settle();
    assert!(app.bounds(&folded).is_some());
    let now = labels(&mut app);
    assert!(has(&now, "Stop ignoring") && !has(&now, "Ignore"), "{now:?}");

    app._runtime.block_on(app.core.ignore(person, false)).unwrap();
    app.settle();
    assert!(app.bounds(&folded).is_none());
}

#[gpui_kit::test]
fn a_page_lists_the_strangers_even_when_there_is_none(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::requests());
    app.settle();
    assert!(app.core.read(|s| s.shows_private_channels() && s.message_requests(None).is_empty()));
    assert!(app.bounds("request-bar").is_none());
}
