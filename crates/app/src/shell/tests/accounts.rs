//! Logging in to what looks like official Discord, on a server of this computer.

use super::{App, PASSWORD, TestAppContext, until};
use crate::{accounts::Accounts, shell::user_panel};
use std::io::{Read, Write};
use turbocord_core::client::{Rest, RestOptions, auth};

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

    // What we play is an affair of Discord, and of the whole account.
    let id = app.core.read(|s| s.instances.last().unwrap().id());
    let shown = |app: &App| app.core.read(|s| (user_panel::shows_game(s, id), user_panel::shows_game(s, instance)));
    assert_eq!(shown(&app), (Some(true), None));
    for wanted in [false, true] {
        app.cx.update(|_, cx| user_panel::show_game(id, wanted, cx));
        until(|| {
            app.cx.run_until_parked();
            shown(&app).0 == Some(wanted)
        });
    }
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

/// Without a browser of the system, the captcha is explained; the phone is beside it.
#[gpui_kit::test]
fn a_captcha_is_never_a_dead_end(cx: &mut TestAppContext) {
    let app = App::open(cx);
    app.core.update_settings(|s| s.official_warning_accepted = true);
    let discord = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let instance = app.channels[0].instance;
    let mut endpoints = app.core.read(|s| s.instance(instance).unwrap().config.endpoints.clone());
    endpoints.quirks.official = true;
    endpoints.api = format!("http://{}/api/v9", discord.local_addr().unwrap()).parse().unwrap();
    endpoints.remote_auth = Some("ws://127.0.0.1:9/".parse().unwrap());
    std::thread::spawn(move || {
        for socket in discord.incoming() {
            let mut socket = socket.unwrap();
            let _ = socket.read(&mut [0; 4096]);
            let body = r#"{"captcha_key":["captcha-required"],"captcha_service":"hcaptcha"}"#;
            let _ = write!(
                socket,
                "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let page = app.cx.update(|window, cx| Accounts::open_on(endpoints, window, cx));
    page.update_in(app.cx, |page, window, cx| page.fill("bob", PASSWORD, window, cx));
    page.update_in(app.cx, |page, window, cx| page.submit(window, cx));
    until(|| {
        app.cx.run_until_parked();
        app.cx.update(|_, cx| page.read(cx).complaint()).is_some()
    });
    let complaint = app.cx.update(|_, cx| page.read(cx).complaint());
    assert_eq!(complaint.as_deref(), Some(crate::i18n::accounts::CAPTCHA_QR.en));
    assert_eq!(app.cx.update(|_, cx| page.read(cx).seen(cx)).0, "login");
}

#[gpui_kit::test]
fn the_session_of_the_page_of_discord_is_adopted(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app._servers[0].add_user("bob", PASSWORD, false).unwrap();
    let instance = app.channels[0].instance;
    let endpoints = app.core.read(|s| s.instance(instance).unwrap().config.endpoints.clone());
    let rest = Rest::new(endpoints.clone(), None, RestOptions::default()).unwrap();
    let login = app._runtime.block_on(auth::login(&rest, "bob", PASSWORD)).unwrap();
    let auth::Login::Token(token) = login else { panic!("no second factor was asked for") };

    let page = app.cx.update(|window, cx| Accounts::open_on(endpoints, window, cx));
    // Something else than a session: said on the page to log in, and no account appears.
    page.update_in(app.cx, |page, window, cx| page.adopt_from_page(&"x".repeat(70), window, cx));
    until(|| {
        app.cx.run_until_parked();
        app.cx.update(|_, cx| page.read(cx).complaint()).is_some()
    });
    assert_eq!(app.core.read(|s| s.instances.len()), 2);

    page.update_in(app.cx, |page, window, cx| page.adopt_from_page(token.expose(), window, cx));
    app.until(|s| s.instances.len() == 3);
    let shell = app.shell.clone();
    until(|| {
        app.cx.run_until_parked();
        app.cx.update(|_, cx| shell.read(cx).page.is_none())
    });
}
