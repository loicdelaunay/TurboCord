//! What is said, in words: below voice messages, and in the notes of a call.

use super::*;
use crate::{
    notes::{
        self,
        store::{Note, What, together},
    },
    speech::{self, Trouble},
};
use std::time::Instant;
use turbocord_core::Snowflake;
use turbocord_speech::{Ask, Failure, Heard, Language};

fn heard(text: &str, code: &str) -> Result<Heard, Trouble> {
    Ok(Heard { text: text.into(), language: Language::from_code(code).unwrap() })
}

impl App<'_> {
    fn hears(&mut self, what: fn(&Ask) -> Result<Heard, Trouble>) {
        self.cx.update(|_, cx| speech::shared(cx).unwrap().update(cx, |speech, _| speech.pretend = what));
    }

    fn notes(&mut self) -> Vec<Note> {
        self.cx.update(|_, cx| notes::shared(cx).unwrap().read(cx).store().all())
    }

    fn note(&mut self, channel: Key, whom: Option<Snowflake>) {
        self.cx.update(|_, cx| notes::toggle(channel, whom, cx));
        self.settle();
    }
}

fn words(note: &Note) -> Vec<String> {
    let line = |line: &notes::store::Line| match &line.what {
        What::Said { text, .. } => format!("{}: {text}", line.name),
        What::Joined => format!("{} +", line.name),
        What::Left => format!("{} -", line.name),
    };
    let mut words: Vec<_> = note.lines.iter().map(line).collect();
    // On a slow computer, a voice stops in the middle of what it says.
    words.dedup();
    words
}

#[gpui_kit::test]
fn a_call_is_noted_with_who_comes_and_goes(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.update_settings(|s| s.features.take_notes = true);
    // Ours is not what this is about.
    app.core.mute_self(true);
    app.hears(|_| heard("Hello.", "en"));
    let guild = app.guild();
    let lounge = app.voice_channel(guild, "Lounge");
    let (bob, carol) = (app.guest("bob"), app.guest("carol"));
    bob.join(lounge);

    // Nobody is noted from outside of the call.
    app.core.go(Location::Channel(lounge));
    app.note(lounge, None);
    assert!(app.bounds("noting").is_none() && app.notes().is_empty());
    app.joins(lounge);
    assert!(app.bounds("noting").is_none());

    // The whole channel, with its button, and one person apart.
    app.press_on("note-channel");
    assert!(app.bounds("noting").is_some());
    app.note(lounge, Some(carol.user));
    let noted = |app: &mut App, user| app.cx.update(|_, cx| notes::is_noted(lounge, user, cx));
    assert!(noted(&mut app, bob.user) && noted(&mut app, carol.user));
    carol.join(lounge);
    app.until(|s| s.guild(guild).unwrap().voice.contains_key(&carol.user));
    app.settle();
    for guest in [&bob, &carol] {
        guest.speaks();
        std::thread::sleep(Duration::from_millis(2500));
        guest.hushes();
        std::thread::sleep(Duration::from_millis(1100));
        app.settle();
    }
    app._runtime.block_on(carol.core.shutdown());
    app.until(|s| !s.guild(guild).unwrap().voice.contains_key(&carol.user));
    app.settle();

    // It is said again after a while.
    app.cx.executor().advance_clock(Duration::from_secs(30 * 60 + 1));
    assert!(app.said().contains("min"), "{}", app.said());

    // What is being said when the call ends is not lost.
    bob.speaks();
    std::thread::sleep(Duration::from_millis(2000));
    app.core.leave_call();
    app.until(|s| s.call.is_none());
    let whole = ["carol +", "bob: Hello.", "carol: Hello.", "carol -", "bob: Hello."];
    let limit = Instant::now() + Duration::from_secs(20);
    while !app.notes().iter().any(|note| note.whom.is_none() && words(note) == whole) {
        let mut seen = || app.notes().into_iter().map(|note| (note.whom.clone(), note.lines)).collect::<Vec<_>>();
        assert!(Instant::now() < limit, "{:#?}", seen());
        std::thread::sleep(Duration::from_millis(20));
        app.settle();
    }
    let notes = app.notes();
    assert!(notes.len() == 2 && notes.iter().all(|note| note.ended.is_some()));
    let (one, all) = (&notes[0], &notes[1]);
    assert_eq!(all.there, ["alice", "bob"]);
    assert_eq!(words(one), ["carol +", "carol: Hello.", "carol -"]);
    assert!(app.bounds("noting").is_none());
    // Read together, what both heard is there once. Who came was seen once as well.
    let said = |line: &notes::store::Line| matches!(line.what, What::Said { .. });
    let count = |note: &Note| note.lines.iter().filter(|line| said(line)).count();
    assert_eq!(together([all, one]).iter().filter(|line| said(line)).count(), count(all));
    assert_eq!(together([all, one]).len(), all.lines.len());

    app.cx.update(|window, cx| notes::open(None, window, cx));
    app.settle();
}

#[gpui_kit::test]
fn a_voice_message_is_written_when_asked(cx: &mut TestAppContext) {
    let (mut app, _) = App::side_by_side(cx);
    let first = app.channels[0];
    app.press("alt-shift-left");
    app.record();
    app.press("enter");
    app.until(|s| {
        s.messages(first).is_some_and(|w| w.iter().any(|i| !i.is_pending() && !i.message.attachments.is_empty()))
    });
    assert!(app.bounds("transcribe").is_none(), "off until asked for");

    app.core.update_settings(|s| s.features.transcribe = true);
    assert!(app.bounds("transcribe").is_some() && app.bounds("transcript").is_none());
    // As long as what was recorded.
    app.hears(|ask| if ask.sound.len() > 16_000 { heard("Bonjour à tous", "fr") } else { heard("?", "en") });
    app.press_on("transcribe");
    until(|| app.bounds("transcript").is_some());
    assert!(app.bounds("other-language").is_some() && app.bounds("translate").is_none(), "without the translator");
    app.press_on("hide");
    assert!(app.bounds("transcript").is_none());

    // By itself: a failure is not worth a word, and one that worked is there.
    app.hears(|_| Err(Trouble::Speech(Failure::Silence)));
    app.core.update_settings(|s| s.features.transcribe_all = true);
    until(|| {
        app.settle();
        // Meanwhile, it says that it is being written.
        app.cx.update(|_, cx| speech::shared(cx).unwrap().read(cx).asked()) == 1 && app.bounds("transcribe").is_some()
    });
    assert!(app.bounds("transcript").is_none());
    app.hears(|_| heard("Salut", "fr"));
    app.press_on("transcribe");
    until(|| app.bounds("transcript").is_some());

    // Off, nothing of it remains.
    app.core.update_settings(|s| s.features.transcribe = false);
    app.settle();
    assert!(app.bounds("transcript").is_none() && app.bounds("transcribe").is_none());
    assert_eq!(app.cx.update(|_, cx| speech::shared(cx).unwrap().read(cx).asked()), 0);
}
