//! Voice messages, what goes on in a voice channel, the soundboard and stages, in the window.

use super::{pretend::Pretend, *};
use crate::{
    i18n::{Translate, live},
    manage,
    popups::soundboard,
    settings, testing,
};
use serde_json::json;
use turbocord_core::{
    Snowflake,
    client::ChannelEdit,
    state::{CallStatus, Part},
};
use turbocord_model::{ChannelKind, Message, MessageFlags};

impl App<'_> {
    fn drawn(&mut self, what: &str) -> bool {
        self.settle();
        self.cx.debug_bounds(String::leak(what.to_owned())).is_some()
    }

    pub(super) fn press_on(&mut self, what: &str) {
        self.settle();
        let place = self.cx.debug_bounds(String::leak(what.to_owned()));
        let at = place.unwrap_or_else(|| panic!("{what} is not drawn")).center();
        self.cx.simulate_click(at, Modifiers::none());
        self.settle();
    }

    pub(super) fn record(&mut self) {
        let (shell, pane) = (self.shell.clone(), self.pane());
        self.cx.update(|window, cx| {
            let composer = shell.read(cx).pane(pane).unwrap().read(cx).composer().clone();
            composer.update(cx, |composer, cx| composer.record(window, cx));
        });
        // Long enough to be sent, however slow the computer is.
        until(|| {
            self.cx.executor().advance_clock(Duration::from_millis(100));
            self.settle();
            self.cx.update(|_, cx| {
                let composer = shell.read(cx).pane(pane).unwrap().read(cx).composer().clone();
                composer.read(cx).recorded(cx) > Duration::from_millis(1100)
            })
        });
    }

    pub(super) fn voice_channel(&mut self, guild: Key, name: &str) -> Key {
        let edit = ChannelEdit { name: Some(name.into()), kind: Some(ChannelKind::Voice), ..Default::default() };
        let made = guild.with(self._runtime.block_on(self.core.create_channel(guild, edit)).unwrap().id);
        self.until(|s| s.channel(made).is_some());
        made
    }

    pub(super) fn joins(&mut self, channel: Key) {
        self.core.go(Location::Channel(channel));
        self.core.join_call(channel).unwrap();
        self.until(|s| s.call.as_ref().is_some_and(|c| c.channel == channel && c.status == CallStatus::Connected));
        self.settle();
    }

    /// The account of the first server, seen through what pretends to be Discord.
    fn official(&mut self, stage: Option<Key>) -> (Pretend, Key) {
        let first = self.channels[0];
        let (port, guild) = self.core.read(|s| {
            let port = s.instance(first.instance).unwrap().config.endpoints.api.port().unwrap();
            (port, s.guild_of(first).unwrap().id)
        });
        let core = self.core.clone();
        let (pretend, id) = self._runtime.block_on(async {
            let pretend = Pretend::start(port, 0).await;
            pretend.sounds(&guild.to_string(), json!([{ "sound_id": "500", "name": "Horn", "volume": 1.0 }]));
            if let Some(stage) = stage {
                pretend.stage(&stage.id.to_string());
            }
            let found = core.discover(&format!("127.0.0.1:{}", pretend.port)).await.unwrap();
            let session = core.log_in(found).unwrap();
            let LoginStep::Done(id) = session.password("alice", PASSWORD).await.unwrap() else { panic!() };
            (pretend, id)
        });
        let guild = Key::new(id, guild);
        self.until(|s| s.guild(guild).is_some());
        (pretend, guild)
    }
}

#[gpui_kit::test]
fn a_voice_message_is_recorded_kept_and_sent(cx: &mut TestAppContext) {
    let (mut app, [left, _]) = App::side_by_side(cx);
    let [first, second] = app.channels;
    app.press("alt-shift-left");
    app.record();
    assert!(app.drawn("recording"));
    // What is typed does not go under it, and Escape gives it up.
    app.press("escape");
    assert!(!app.drawn("recording"));
    assert!(app.texts(first).is_empty());

    // Going elsewhere stops it, and it waits there.
    app.record();
    app.core.go(Location::Channel(second));
    app.settle();
    assert!(!app.drawn("recording"));
    app.core.go(Location::Channel(first));
    assert!(app.drawn("recording"));
    app.press("enter");
    app.until(|s| {
        let sent = |message: &Message| {
            message.flags.contains(MessageFlags::IS_VOICE_MESSAGE)
                && message.attachments.iter().any(|file| file.duration_secs.is_some_and(|d| d > 0.9))
        };
        s.messages(first).is_some_and(|w| w.iter().any(|i| !i.is_pending() && sent(&i.message)))
    });
    assert!(!app.drawn("recording"));
    app.press("t e x t");
    assert_eq!(app.field(left).0, "text");
}

#[gpui_kit::test]
fn a_channel_says_what_goes_on(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    let first = app.channels[0];
    app.core.go(Location::Channel(first));
    let guild = app.core.read(|s| s.guild_of(first).unwrap());
    let lounge = app.voice_channel(guild, "Lounge");
    let note = format!("note-{}-0", lounge.id);
    assert!(!app.drawn(&note));
    app.joins(lounge);
    assert!(app.drawn("channel-status") && !app.drawn(&note));
    // This server has no soundboard, and nobody hears of it.
    std::thread::sleep(Duration::from_millis(200));
    assert!(!app.drawn("panel-soundboard"));
    assert!(app.cx.update(|_, cx| overlay::said(cx)).is_none());

    app.press_on("channel-status");
    testing::frames(app.cx);
    app.press("c h e s s enter");
    app.until(|s| s.voice_status(lounge) == Some("chess"));
    assert!(app.drawn(&note));
    // An empty one takes it away.
    app.press_on("channel-status");
    testing::frames(app.cx);
    app.press("ctrl-a backspace enter");
    app.until(|s| s.voice_status(lounge).is_none());
    assert!(!app.drawn(&note) && app.drawn("channel-status"));
}

#[gpui_kit::test]
fn a_sound_is_found_and_played(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    let guild = app.core.read(|s| s.guild_of(app.channels[0]).unwrap());
    let lounge = app.voice_channel(guild, "Lounge").id;
    let (pretend, guild) = app.official(None);
    let lounge = guild.with(lounge);
    app.joins(lounge);
    app.until(|s| s.sound(lounge.with(Snowflake(500))).is_some());
    app.press_on("panel-soundboard");
    assert!(app.drawn("sound-500") && app.drawn("sound-1") && !app.drawn("no-soundboard"));
    app.press("h o r n");
    assert!(app.drawn("sound-500") && app.drawn("sound-5") && !app.drawn("sound-1"));
    app.press_on("sound-500");
    let asked = format!("POST /channels/{}/send-soundboard-sound {{\"sound_id\":\"500\"", lounge.id);
    app.until(|_| pretend.seen(&asked) == 1);

    // Nobody plays anything without hearing it.
    app.core.deafen_self(true);
    assert!(app.drawn("no-soundboard"));
    app.press_on("sound-500");
    assert_eq!(pretend.seen("POST /channels/"), 1);
    // It closes, and the settings of the voice have its volume.
    app.press("escape");
    assert!(!app.drawn("sound-500"));
    app.cx.update(|window, cx| {
        settings::open(settings::Page::default(), window, cx);
        _ = soundboard::volume(cx);
    });
}

#[gpui_kit::test]
fn a_sound_is_added_to_a_server(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    let first = app.channels[0];
    let ours = app.core.read(|s| s.guild_of(first).unwrap());
    let (pretend, guild) = app.official(None);
    let show = |app: &mut App, guild| {
        app.cx.update(|window, cx| manage::guild::open(guild, Some(manage::guild::Page::Sounds), window, cx));
        app.drawn("add-sound")
    };
    // No such page where there is no soundboard.
    assert!(!show(&mut app, ours));
    app.press("escape");
    app.core.load_sounds(guild.instance);
    app.until(|s| s.instance(guild.instance).is_some_and(|i| i.has_soundboard()));
    assert!(show(&mut app, guild));
    let file = app.dir.path().join("A tone.mp3");
    std::fs::write(&file, include_bytes!("../../../../audio/tests/data/tone.mp3")).unwrap();
    app.press_on("add-sound");
    app.cx.simulate_path_prompt_response(move |_| Some(vec![file]));
    app.settle();
    testing::frames(app.cx);
    // The name of the file is there, selected.
    app.press("end ! enter");
    let named = |name: &'static str| {
        move |s: &State| s.guild(guild).is_some_and(|g| g.info.soundboard_sounds.iter().any(|sound| sound.name == name))
    };
    app.until(named("A tone!"));
    let asked = format!("POST /guilds/{}/soundboard-sounds ", guild.id);
    assert_eq!(pretend.seen(&asked), 1);
    // What is not a sound is refused before leaving.
    let text = app.dir.path().join("notes.txt");
    std::fs::write(&text, "notes").unwrap();
    app.press_on("add-sound");
    app.cx.simulate_path_prompt_response(move |_| Some(vec![text]));
    app.settle();
    let said = app.cx.update(|_, cx| (overlay::said(cx), cx.t(live::NOT_A_SOUND)));
    assert_eq!((said.0, pretend.seen(&asked)), (Some(said.1), 1));
}

#[gpui_kit::test]
fn a_stage_shows_who_speaks_apart(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    let guild = app.core.read(|s| s.guild_of(app.channels[0]).unwrap());
    let hall = app.voice_channel(guild, "Hall");
    let (pretend, guild) = app.official(Some(hall));
    let hall = guild.with(hall.id);
    let me = app.core.read(|s| s.instance(guild.instance).unwrap().me.id);
    app.joins(hall);
    app.until(|s| s.stage(hall).is_some_and(|stage| stage.part == Some(Part::Audience)));
    let listener = format!("listener-{me}");
    for drawn in ["stage-head", "audience", "own-place", &listener] {
        assert!(app.drawn(drawn), "{drawn} is not drawn");
    }
    assert!(!app.drawn(&format!("person-{me}")) && !app.drawn("channel-status"));
    app._runtime.block_on(app.core.speak_on_stage(hall, true)).unwrap();
    app.until(|s| s.stage(hall).is_some_and(|stage| stage.part == Some(Part::Speaker)));
    assert!(app.drawn(&format!("person-{me}")) && !app.drawn(&listener));
    app._runtime.block_on(app.core.set_stage_topic(hall, "News".into())).unwrap();
    app.until(|s| s.stage(hall).is_some_and(|stage| stage.topic.as_deref() == Some("News")));
    assert!(app.drawn(&format!("note-{}-0", hall.id)));
    assert_eq!(pretend.seen("POST /stage-instances"), 1);
}
