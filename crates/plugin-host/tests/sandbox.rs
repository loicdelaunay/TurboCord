//! A plugin that tries everything it should not be able to do.

mod common;
use common::*;
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};
use turbocord_plugin_host::*;

#[test]
fn endless_loops_are_interrupted_and_end_up_disabling_the_plugin() {
    let bench = Bench::with(guest(ALL));
    let started = Instant::now();
    let logs = bench.run("loop");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(logs.iter().any(|l| l.contains("failure 1/3") && l.contains("interrupt")), "{logs:?}");
    assert!(bench.info("guest").enabled);
    assert_eq!(bench.run("count"), ["1"], "it started over");

    // Failures only add up when nothing worked in between.
    for _ in 0..3 {
        bench.run("panic");
    }
    let info = bench.info("guest");
    assert!(!info.enabled && matches!(info.fault, Some(Fault::Crashed(_))), "{info:?}");
    assert_eq!(info.stats.failures, 4);
    assert!(!bench.host.wants(&Permission::MessagesRead));
    assert!(matches!(bench.host.invoke("guest", "run", "count", key(1), None), Err(Error::InvalidCommand)));

    let dir = bench.dir.clone();
    drop(bench);
    let bench = Bench::reopen(dir);
    assert!(matches!(bench.info("guest").fault, Some(Fault::Crashed(_))), "remembered after a restart");
    bench.host.set_enabled("guest", true).unwrap();
    bench.host.settle();
    assert_eq!(bench.run("count"), ["1"]);
    assert_eq!(bench.info("guest").fault, None);
}

#[test]
fn memory_is_limited() {
    let bench = Bench::with(guest(ALL));
    bench.run("grow 20");
    let memory = bench.info("guest").stats.memory;
    assert!((20 << 20..32 << 20).contains(&memory), "{memory}");
    assert!(bench.run("bomb").iter().any(|l| l.contains("failure 1/3")));
    assert!(bench.run("recurse").iter().any(|l| l.contains("stack")), "stack overflow is caught too");
    bench.run("count");
    assert!(bench.info("guest").stats.memory < 4 << 20, "given back after the crash");
    assert!(bench.run("copy").iter().any(|l| l.contains("failure 1/3")), "neither does it fill the host");
}

#[test]
fn undeclared_permissions_are_refused() {
    let bench = Bench::with(guest(r#"["commands"]"#));
    let logs = bench.run("everything");
    assert_eq!(logs.len(), 10);
    for (i, line) in logs.iter().enumerate() {
        let allowed = i == 2;
        assert_eq!(line.contains("permission-denied"), !allowed, "call {i}: {line}");
    }
    let actions = bench.take_actions();
    let outputs = actions.iter().filter(|a| !matches!(a, Action::Logged | Action::Status)).count();
    assert_eq!(outputs, 1, "{actions:?}");

    let (_, cursor) = bench.host.logs(0);
    bench.dispatch(Event::MessageCreate(message(1, "hello")));
    assert!(bench.logs(cursor).is_empty(), "events need a permission too");
}

#[test]
fn messages_are_only_sent_in_reaction_to_a_command() {
    let bench = Bench::with(guest(ALL));
    let sent = |bench: &Bench| -> Vec<String> {
        let actions = bench.take_actions().into_iter();
        actions.filter_map(|a| if let Action::SendMessage { text, .. } = a { Some(text) } else { None }).collect()
    };
    let logs = bench.run("send hello");
    assert_eq!(logs[0], "Ok(())");
    assert!(logs[1].contains("activation-required"), "{logs:?}");
    assert_eq!(sent(&bench), ["hello"]);

    assert!(bench.run("elsewhere")[0].contains("activation-required"), "bound to the channel of the command");
    let (_, cursor) = bench.host.logs(0);
    // An activation is still unused, but it is for channel 10.
    let elsewhere = Message { channel: key(11), ..message(1, "hello") };
    bench.dispatch(Event::MessageCreate(elsewhere));
    let logs = bench.logs(cursor);
    assert!(logs.len() == 5 && logs.iter().all(|l| l.contains("activation-required")), "{logs:?}");
    assert!(sent(&bench).is_empty());
}

#[test]
fn http_is_limited_to_the_declared_domain_and_answers_as_an_event() {
    let bench = Bench::with(guest(ALL));
    for url in [
        "https://evil.example.com/",
        "https://api.example.com@evil.example.com/",
        "https://api.example.com.evil.com/",
        "http://api.example.com/",
        "https://user:pass@api.example.com/",
        "https://api.example.com:8443/",
        "https://127.0.0.1/",
        "file:///etc/passwd",
        "nonsense",
    ] {
        assert!(bench.run(&format!("fetch {url}"))[0].starts_with("Err"), "{url} was accepted");
    }
    assert!(!bench.take_actions().iter().any(|a| matches!(a, Action::Http { .. })));

    assert_eq!(bench.run("fetch https://API.example.com/a/../b?c#d"), ["Ok(())"]);
    let (_, cursor) = bench.host.logs(0);
    for action in bench.take_actions() {
        if let Action::Http { request, reply } = action {
            assert_eq!(request.url, "https://api.example.com/b?c#d");
            reply.send(Ok(HttpReply { status: 200, body: b"hello".to_vec() }));
        }
    }
    bench.host.settle();
    // The command is recent enough to still authorize its message.
    assert_eq!(bench.logs(cursor), [r#"Ok((200, "hello"))"#, "Ok(())"]);

    bench.run("fetch https://api.example.com/");
    let (_, cursor) = bench.host.logs(0);
    bench.take_actions();
    bench.host.settle();
    assert!(bench.logs(cursor)[0].contains("abandoned"), "a dropped request is answered");
}

#[test]
fn quotas_hold() {
    let bench = Bench::with(guest(ALL));
    assert_eq!(bench.run("fill"), [r#"("stored", 10)"#]);
    for (first, drawn) in [(0, 1000), (1000, 1000), (2000, 1000), (3000, 1000), (4000, 0), (0, 1000)] {
        assert_eq!(bench.run(&format!("decorations {first}")), [format!("(\"drawn\", {drawn})")]);
    }
    assert_eq!(bench.run("toasts"), [r#"("toasts", 30)"#]);
}

#[test]
fn crashing_gives_back_no_quota() {
    let bench = Bench::with(guest(ALL));
    assert_eq!(bench.run("toasts"), [r#"("toasts", 30)"#]);
    bench.run("panic");
    assert_eq!(bench.run("toasts"), [r#"("toasts", 0)"#]);

    let fetch = || bench.run("fetch https://api.example.com/").remove(0);
    let sent: Vec<_> = (0..8).map(|_| fetch()).collect();
    assert!(sent.iter().all(|l| l == "Ok(())"), "{sent:?}");
    // Kept by the application until they are answered.
    let mut waiting = bench.take_actions();
    bench.run("panic");
    assert!(fetch().contains("quota-exceeded"));
    let (_, cursor) = bench.host.logs(0);
    let one = waiting.iter().position(|a| matches!(a, Action::Http { .. })).unwrap();
    if let Action::Http { reply, .. } = waiting.remove(one) {
        reply.send(Ok(HttpReply { status: 200, body: b"late".to_vec() }));
    }
    bench.host.settle();
    assert!(bench.logs(cursor).is_empty(), "a late answer does not reach the new instance");
    assert_eq!(fetch(), "Ok(())");
}

#[test]
fn failing_every_other_time_is_not_a_way_out() {
    let bench = Bench::with(guest(ALL));
    for _ in 0..10 {
        assert!(bench.info("guest").enabled);
        bench.run("count");
        bench.run("panic");
    }
    let info = bench.info("guest");
    assert!(!info.enabled && matches!(info.fault, Some(Fault::Crashed(_))), "{info:?}");
}

#[test]
fn storage_survives_restarts_and_updates_but_not_removal() {
    let bench = Bench::with(guest(ALL));
    bench.run("store first");
    let dir = bench.dir.clone();
    drop(bench);
    let bench = Bench::reopen(dir);
    assert_eq!(bench.run("load"), [r#"Ok(Some("first"))"#]);

    bench.run("store second");
    let update = Package::open(guest_bytes("1.1.0", ALL), None).unwrap();
    assert!(bench.host.missing_consent(&update).is_empty());
    let info = bench.host.install(update, &BTreeSet::new(), Origin::File).unwrap();
    assert_eq!(info.manifest.version.to_string(), "1.1.0");
    assert_eq!(bench.run("load"), [r#"Ok(Some("second"))"#]);
    let folder = bench.dir.path().join("plugins/guest");
    let code =
        std::fs::read_dir(&folder).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "wasm"));
    assert_eq!(code.count(), 1, "former versions are deleted");

    bench.host.uninstall("guest").unwrap();
    assert!(!folder.exists() && bench.host.list().is_empty());
    bench.install(guest(ALL));
    assert_eq!(bench.run("load"), ["Ok(None)"]);
}

#[test]
fn updates_asking_for_more_wait_for_consent() {
    let bench = Bench::with(guest(r#"["commands"]"#));
    let update = Package::open(guest_bytes("2.0.0", r#"["commands", "typing", "http:a.example.com"]"#), None).unwrap();
    let wanted = [Permission::Typing, Permission::Http("a.example.com".into())];
    assert_eq!(bench.host.missing_consent(&update), wanted);
    let refused = bench.host.install(update.clone(), &BTreeSet::from([Permission::Typing]), Origin::File);
    assert!(matches!(refused, Err(Error::ConsentRequired(p)) if p == wanted[1..]));
    assert_eq!(bench.info("guest").manifest.version.to_string(), "1.0.0");
    assert!(!bench.host.wants(&Permission::Typing));

    let origin = Origin::Repository { repo: "someone/else".into(), public_key: None };
    let stolen = bench.host.install(update.clone(), &BTreeSet::from(wanted.clone()), origin);
    assert!(matches!(stolen, Err(Error::OtherOrigin)));

    bench.host.install(update, &BTreeSet::from(wanted), Origin::File).unwrap();
    assert!(bench.host.wants(&Permission::Typing));
}

#[test]
fn bad_files_are_refused_before_compilation() {
    let good = guest_bytes("1.0.0", ALL);
    let hash = Package::open(good.clone(), None).unwrap().sha256;
    assert!(Package::open(good.clone(), Some(&hash.to_uppercase())).is_ok());
    let mut altered = good.clone();
    *altered.last_mut().unwrap() = b' ';
    assert!(matches!(Package::open(altered, Some(&hash)), Err(PackageError::Hash)));
    assert!(matches!(Package::open(vec![0; package::MAX_PACKAGE + 1], None), Err(PackageError::TooLarge)));
    assert!(matches!(Package::open(b"MZ".to_vec(), None), Err(PackageError::NotAComponent)));
    assert!(matches!(Package::open(guest_module().to_vec(), None), Err(PackageError::NotAComponent)));
    assert!(Package::open(good[..good.len() / 2].to_vec(), None).is_err());
    assert!(Package::open([good.clone(), b"\0\x01\0".to_vec()].concat(), None).is_ok(), "other sections are ignored");
    let twice = package::embed(&good, "id = 'other'");
    assert!(matches!(Package::open(twice, None), Err(PackageError::NoManifest)));
}

#[test]
fn slow_deletion_decisions_do_not_hold_the_application() {
    let bench = Bench::with(guest(ALL));
    assert!(bench.keeps(message(1, "keep"), 0));
    let started = Instant::now();
    for id in 2..100 {
        assert_eq!(bench.host.decide_delete(message(id, "loop"), 0), DeleteDecision::Remove);
    }
    // Far less than 98 times the budget: only the first one of the burst waits.
    assert!(started.elapsed() < Duration::from_millis(1500), "{:?}", started.elapsed());
    bench.host.settle();
    // The rest of the burst never reached the plugin, which would be disabled by now.
    assert!(bench.keeps(message(200, "keep"), 0), "back to normal");
}

#[test]
fn timers_fire_once_and_authorize_nothing() {
    let bench = Bench::with(guest(ALL));
    let started = Instant::now();
    bench.run("send x");
    let (_, cursor) = bench.host.logs(0);
    bench.run("timer");
    wait_until("the timer", || !bench.logs(cursor).is_empty());
    assert!(started.elapsed() >= Duration::from_secs(1), "shorter delays are raised to one second");
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(bench.logs(cursor).len(), 1);
}

#[test]
fn settings_are_validated_and_announced() {
    let bench = Bench::with(guest(ALL));
    let (_, cursor) = bench.host.logs(0);
    assert!(bench.host.set_setting("guest", "mode", Value::Text("z".into())).is_err());
    assert!(bench.host.set_setting("guest", "absent", Value::Bool(true)).is_err());
    bench.host.set_setting("guest", "mode", Value::Text("b".into())).unwrap();
    bench.host.settle();
    assert_eq!(bench.logs(cursor), [r#"("en", Some(Value::Text("b")), None)"#]);
}

#[test]
fn development_folder_is_followed_only_in_dev_mode() {
    let bench = Bench::new();
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir(project.path().join("dist")).unwrap();
    let file = project.path().join("dist/plugin.wasm");
    let version = |bench: &Bench| bench.info("guest").manifest.version.to_string();
    std::fs::write(&file, guest_bytes("1.0.0", ALL)).unwrap();
    let package = Package::from_folder(project.path()).unwrap();
    let consent = package.manifest.permissions.clone();
    bench.host.install(package, &consent, Origin::Folder(project.path().into())).unwrap();

    std::fs::write(&file, guest_bytes("1.0.1", ALL)).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(version(&bench), "1.0.0");
    assert_eq!(bench.host.reload("guest").unwrap().manifest.version.to_string(), "1.0.1");

    bench.host.set_dev_mode(true).unwrap();
    std::fs::write(&file, guest_bytes("1.0.2", ALL)).unwrap();
    wait_until("the reload", || version(&bench) == "1.0.2");

    // A broken build is reported and the former version goes on.
    std::fs::write(&file, "broken").unwrap();
    wait_until("the report", || bench.logs(0).iter().any(|l| l.contains("not reloaded")));
    assert_eq!((version(&bench).as_str(), bench.run("count").len()), ("1.0.2", 1));

    bench.host.set_dev_mode(false).unwrap();
    std::fs::write(&file, guest_bytes("1.0.3", ALL)).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(version(&bench), "1.0.2");
}
