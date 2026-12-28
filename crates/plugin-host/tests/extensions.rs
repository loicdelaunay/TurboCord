//! The extensions of this repository, compiled to WebAssembly and run for real.

mod common;
use common::*;
use turbocord_plugin_host::*;

fn typing(user: User, channel: u64, guild: u64) -> Typing {
    Typing { user, channel: key(channel), guild: Some(key(guild)) }
}

fn avatars(bench: &Bench, target: Target) -> Vec<u64> {
    bench.host.decorations(target).iter().flat_map(|d| d.avatars.iter().map(|k| k.id.0)).collect()
}

#[test]
fn typing_everywhere_decorates_channels_and_guilds() {
    let bench = Bench::with(extension("typing-everywhere"));
    assert!(bench.host.wants(&Permission::Typing) && !bench.host.wants(&Permission::MessagesRead));
    let (channel, guild) = (Target::Channel(key(10)), Target::Guild(key(1)));

    bench.dispatch(Event::TypingStart(typing(user(50, "Alice"), 10, 1)));
    assert_eq!((avatars(&bench, channel), avatars(&bench, guild)), (vec![50], vec![50]));
    let shown = bench.host.decorations(channel);
    assert_eq!(shown[0].tooltip.as_deref(), Some("Alice is typing…"));
    assert_eq!((shown[0].color, &shown[0].badge), (Color::Primary, &None));
    let actions = bench.take_actions();
    assert!(actions.iter().any(|a| matches!(a, Action::Decorated(t) if t.contains(&channel) && t.contains(&guild))));

    // Announced again: nothing to redraw.
    bench.dispatch(Event::TypingStart(typing(user(50, "Alice"), 10, 1)));
    assert!(bench.take_actions().is_empty());

    for id in 51..55 {
        bench.dispatch(Event::TypingStart(typing(user(id, "Someone"), 11, 1)));
    }
    assert_eq!(avatars(&bench, Target::Channel(key(11))), [51, 52, 53]);
    assert_eq!(bench.host.decorations(Target::Channel(key(11)))[0].badge.as_ref().unwrap().text, "+1");
    assert_eq!(bench.host.decorations(guild)[0].badge.as_ref().unwrap().text, "+2");

    // Same identifiers on another instance are other places.
    let mut elsewhere = key(10);
    elsewhere.instance.0 = 2;
    assert!(bench.host.decorations(Target::Channel(elsewhere)).is_empty());

    bench.dispatch(Event::TypingStop(typing(user(50, "Alice"), 10, 1)));
    assert!(bench.host.decorations(channel).is_empty());
    assert_eq!(avatars(&bench, guild), [51, 52, 53]);
}

#[test]
fn typing_everywhere_follows_its_settings_and_the_language() {
    let bench = Bench::with(extension("typing-everywhere"));
    let (channel, guild) = (Target::Channel(key(10)), Target::Guild(key(1)));
    let me = User { me: true, ..user(40, "Me") };
    bench.dispatch(Event::TypingStart(typing(me, 10, 1)));
    assert!(bench.host.decorations(channel).is_empty());

    bench.host.set_setting("typing-everywhere", "hide-own", Value::Bool(false)).unwrap();
    bench.host.settle();
    assert_eq!((avatars(&bench, channel), avatars(&bench, guild)), (vec![40], vec![40]));

    bench.host.set_setting("typing-everywhere", "guild-badges", Value::Bool(false)).unwrap();
    bench.host.set_language("fr");
    bench.host.settle();
    assert!(bench.host.decorations(guild).is_empty());
    assert_eq!(bench.host.decorations(channel)[0].tooltip.as_deref(), Some("Me écrit…"));

    let refused = bench.host.set_setting("typing-everywhere", "max-avatars", Value::Number(50));
    assert!(matches!(refused, Err(Error::InvalidSetting)));

    // Settings and state survive a restart; what was on screen does not.
    let dir = bench.dir.clone();
    drop(bench);
    let bench = Bench::reopen(dir);
    let info = bench.info("typing-everywhere");
    assert!(info.enabled && info.settings["hide-own"] == Value::Bool(false));
    assert!(bench.host.decorations(channel).is_empty());
}

#[test]
fn typing_expires_when_no_stop_is_announced() {
    let bench = Bench::with(extension("typing-everywhere"));
    bench.dispatch(Event::TypingStart(typing(user(50, "Alice"), 10, 1)));
    wait_until("the end of typing", || bench.host.decorations(Target::Channel(key(10))).is_empty());
    // The decoration goes during the call, which is only counted at its end.
    bench.host.settle();
    let calls = bench.info("typing-everywhere").stats.calls;
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert_eq!(bench.info("typing-everywhere").stats.calls, calls, "a timer is still armed");
}

#[test]
fn deleted_messages_are_kept_and_marked() {
    let bench = Bench::with(extension("deleted-messages"));
    assert!(bench.keeps(message(100, "oops"), 5_000));
    let shown = bench.host.decorations(Target::Message(key(100)));
    assert_eq!(shown[0].color, Color::Error);
    assert_eq!(shown[0].badge, Some(Label { text: "Deleted at".into(), time: Some(5_000) }));

    let me = User { me: true, ..user(40, "Me") };
    let bot = User { bot: true, ..user(41, "Bot") };
    for author in [me, bot.clone()] {
        assert_eq!(bench.host.decide_delete(Message { author, ..message(101, "x") }, 5_000), DeleteDecision::Remove);
    }
    bench.host.set_setting("deleted-messages", "ignore-bots", Value::Bool(false)).unwrap();
    assert!(bench.keeps(Message { author: bot, ..message(102, "x") }, 5_000));

    // Everything goes with the plugin.
    bench.take_actions();
    bench.host.set_enabled("deleted-messages", false).unwrap();
    bench.host.settle();
    let mut forgotten: Vec<_> = bench
        .take_actions()
        .into_iter()
        .filter_map(|a| if let Action::ForgetMessage { message, .. } = a { Some(message.id.0) } else { None })
        .collect();
    forgotten.sort();
    assert_eq!(forgotten, [100, 102]);
    assert!(bench.host.decorations(Target::Message(key(100))).is_empty());
    assert_eq!(bench.host.decide_delete(message(103, "x"), 5_000), DeleteDecision::Remove);
}

#[test]
fn deleted_messages_are_capped() {
    let bench = Bench::with(extension("deleted-messages"));
    bench.host.set_setting("deleted-messages", "max-messages", Value::Number(10)).unwrap();
    for id in 0..12 {
        assert!(bench.keeps(message(id, "x"), 5_000));
    }
    bench.host.settle();
    let forgotten = bench.take_actions().into_iter().filter(|a| matches!(a, Action::ForgetMessage { .. })).count();
    assert_eq!(forgotten, 2);
    assert!(bench.host.decorations(Target::Message(key(1))).is_empty());
    assert!(!bench.host.decorations(Target::Message(key(2))).is_empty());
}

#[test]
fn edits_leave_their_history() {
    let bench = Bench::with(extension("deleted-messages"));
    let edit = |previous: &str, now: &str, edited_at| Event::MessageUpdate {
        message: message(100, now),
        previous: Some(previous.into()),
        edited_at,
    };
    let target = Target::Message(key(100));
    bench.dispatch(edit("same", "same", 1));
    assert!(bench.host.decorations(target).is_empty(), "a link preview is not an edit");
    bench.dispatch(edit("one", "two", 2_000));
    bench.dispatch(edit("two", "three", 3_000));
    let shown = bench.host.decorations(target);
    let lines: Vec<_> = shown[0].lines.iter().map(|l| (l.text.as_str(), l.time)).collect();
    assert_eq!(lines, [("one", Some(2_000)), ("two", Some(3_000))]);
    assert_eq!((shown[0].color, &shown[0].badge), (Color::Neutral, &None));

    // The history follows the message once deleted.
    assert!(bench.keeps(message(100, "three"), 5_000));
    let shown = bench.host.decorations(target);
    assert_eq!((shown[0].color, shown[0].lines.len()), (Color::Error, 2));

    bench.host.set_setting("deleted-messages", "edit-history", Value::Bool(false)).unwrap();
    bench.host.settle();
    assert!(bench.host.decorations(target)[0].lines.is_empty());
}

#[test]
fn template_answers_its_command() {
    let bench = Bench::with(extension("template"));
    bench.host.invoke("my-plugin", "hello", "Bob", key(10), None).unwrap();
    bench.host.settle();
    let actions = bench.take_actions();
    assert!(
        actions.iter().any(
            |a| matches!(a, Action::LocalMessage { channel, text } if *channel == key(10) && text == "Hello Bob (1)")
        ),
        "{actions:?}"
    );
    assert!(matches!(bench.host.invoke("my-plugin", "other", "", key(10), None), Err(Error::InvalidCommand)));
}
