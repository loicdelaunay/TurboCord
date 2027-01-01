//! Logging in to what looks like official Discord, on a server of this computer.

use super::{App, PASSWORD, TestAppContext, until};
use crate::accounts::Accounts;

#[gpui_kit::test]
fn discord_hears_nothing_before_the_warning(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app._servers[0].add_user("bob", PASSWORD, false).unwrap();
    let instance = app.channels[0].instance;
    let mut endpoints = app.core.read(|s| s.instance(instance).unwrap().config.endpoints.clone());
    endpoints.quirks.official = true;
    // Nobody answers there: the password has to do without the phone.
    endpoints.remote_auth = Some("ws://127.0.0.1:9/".parse().unwrap());

    let page = app.cx.update(|window, cx| Accounts::open_on(endpoints, window, cx));
    app.settle();
    let seen = |app: &mut App| app.cx.update(|_, cx| page.read(cx).seen(cx));
    let login = |scan, name: &str| ("login", false, scan, name.to_owned());
    assert_eq!(seen(&mut app), login("off", ""));

    // An empty form asks for nothing, not even to read the warning.
    page.update_in(app.cx, |page, window, cx| page.submit(window, cx));
    assert_eq!(seen(&mut app), login("off", ""));

    page.update_in(app.cx, |page, window, cx| page.fill("bob", PASSWORD, window, cx));
    page.update_in(app.cx, |page, window, cx| page.submit(window, cx));
    app.settle();
    assert_eq!(seen(&mut app), ("warning", false, "off", "bob".into()));

    // Thinking again loses nothing of what was typed, and sends none of it.
    page.update_in(app.cx, |page, window, cx| page.back(window, cx));
    app.settle();
    assert_eq!(seen(&mut app), login("off", "bob"));
    assert_eq!(app.core.read(|s| s.instances.len()), 2);

    page.update_in(app.cx, |page, window, cx| page.submit(window, cx));
    page.update_in(app.cx, |page, window, cx| page.accept(window, cx));
    // The login goes on by itself, whatever becomes of the code to scan.
    app.until(|s| s.instances.len() == 3);
    let shell = app.shell.clone();
    until(|| {
        app.cx.run_until_parked();
        app.cx.update(|_, cx| shell.read(cx).page.is_none())
    });
    assert!(app.core.read(|s| s.settings.official_warning_accepted));
}

#[gpui_kit::test]
fn the_code_to_scan_fails_apart(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.update_settings(|s| s.official_warning_accepted = true);
    let instance = app.channels[0].instance;
    let mut endpoints = app.core.read(|s| s.instance(instance).unwrap().config.endpoints.clone());
    // A server of one's own has no code to scan, and no warning.
    let own = app.cx.update(|window, cx| Accounts::open_on(endpoints.clone(), window, cx));
    app.settle();
    assert_eq!(app.cx.update(|_, cx| own.read(cx).seen(cx)).2, "off");

    endpoints.quirks.official = true;
    endpoints.remote_auth = Some("ws://127.0.0.1:9/".parse().unwrap());
    let page = app.cx.update(|window, cx| Accounts::open_on(endpoints, window, cx));
    until(|| {
        app.cx.run_until_parked();
        app.cx.update(|_, cx| page.read(cx).seen(cx)).2 == "ended"
    });
    assert_eq!(app.cx.update(|_, cx| page.read(cx).seen(cx)), ("login", false, "ended", String::new()));
}
