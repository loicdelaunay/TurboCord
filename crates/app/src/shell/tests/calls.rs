//! Calls in the window, on a real server, with people whose voices are invented.

use super::*;
use crate::{calls, errors, i18n::Translate, menus, settings, voice};
use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke};
use std::{cell::RefCell, collections::BTreeMap};
use turbocord_core::{
    Snowflake,
    audio::{Activation, synthetic::Ear},
    client::{ChannelEdit, MemberEdit},
    state::{CallStatus, Connection, Share, VideoId},
    video::{Source, SourceId},
};
use turbocord_model::{ChannelKind, Overwrite, OverwriteKind, Permissions};

/// Someone else, with an application of their own.
pub(super) struct Guest {
    pub(super) core: Core,
    pub(super) id: InstanceId,
    ear: Ear,
    /// Draws what their screen and their camera see.
    hand: Hand,
    pub(super) user: Snowflake,
}

impl App<'_> {
    pub(super) fn guild(&self) -> Key {
        self.core.read(|s| s.guild_of(self.channels[0]).unwrap())
    }

    fn make(&mut self, name: &str, edit: ChannelEdit) -> Key {
        let guild = self.guild();
        let edit = ChannelEdit { name: Some(name.into()), kind: Some(ChannelKind::Voice), ..edit };
        let made = guild.with(self._runtime.block_on(self.core.create_channel(guild, edit)).unwrap().id);
        self.until(|s| s.channel(made).is_some());
        self.settle();
        made
    }

    /// A member of the guild, silent until told otherwise.
    pub(super) fn guest(&mut self, name: &str) -> Guest {
        let guild = self.guild().id;
        let user = self._servers[0].add_user(name, PASSWORD, false).unwrap();
        self.device(name, name, user, guild)
    }

    /// Another application of the same person, with a folder of its own.
    fn device(&self, name: &str, folder: &str, user: Snowflake, guild: Snowflake) -> Guest {
        let code = self._servers[0].invite(1, 60, Some(guild)).unwrap();
        let address = self.core.read(|s| s.instances[0].config.endpoints.api.to_string());
        let (devices, ear) = Synthetic::voice(180.0);
        ear.hush(true);
        let devices = parking_lot::Mutex::new(Some(devices));
        let mut config = CoreConfig::new(self.dir.path().join(folder), "en-US");
        config.runtime = Some(self._runtime.handle().clone());
        config.secrets = Arc::new(MemoryStore::default());
        config.backends = Arc::new(move || Box::new(devices.lock().take().unwrap_or_else(|| Synthetic::new(None).0)));
        let (computer, hand) = video::Synthetic::new();
        config.video = Arc::new(computer);
        let (core, id) = self._runtime.block_on(async {
            let (core, _) = Core::start(config, Arc::new(NoHooks)).await.unwrap();
            core.update_settings(|s| s.voice.sound = Synthetic::settings());
            let session = core.log_in(core.discover(&address).await.unwrap()).unwrap();
            let LoginStep::Done(id) = session.password(name, PASSWORD).await.unwrap() else { panic!() };
            core.accept_invite(id, code).await.unwrap();
            (core, id)
        });
        until(|| core.read(|s| s.guild(Key::new(id, guild)).is_some()));
        Guest { core, id, ear, hand, user }
    }

    #[track_caller]
    fn connected(&mut self, channel: Key) {
        self.until(|s| s.call.as_ref().is_some_and(|c| c.channel == channel && c.status == CallStatus::Connected));
        self.settle();
    }

    pub(super) fn bounds(&mut self, what: &str) -> Option<gpui_kit::Bounds<Pixels>> {
        self.settle();
        // The names of what can be drawn are not known beforehand.
        self.cx.debug_bounds(String::leak(what.to_owned()))
    }

    #[track_caller]
    fn place(&mut self, what: &str) -> Point<Pixels> {
        self.bounds(what).unwrap_or_else(|| panic!("{what} is not drawn")).center()
    }

    #[track_caller]
    fn click(&mut self, what: &str, modifiers: Modifiers) {
        let at = self.place(what);
        self.cx.simulate_click(at, modifiers);
        self.settle();
    }

    pub(super) fn said(&mut self) -> String {
        self.settle();
        self.cx.update(|_, cx| overlay::said(cx)).unwrap_or_default().to_string()
    }

    fn call(&self) -> Option<Key> {
        self.core.read(|s| s.call.as_ref().map(|c| c.channel))
    }
}

impl Guest {
    pub(super) fn speaks(&self) {
        self.ear.hush(false);
    }

    pub(super) fn hushes(&self) {
        self.ear.hush(true);
    }

    pub(super) fn join(&self, channel: Key) {
        let channel = Key::new(self.id, channel.id);
        until(|| self.core.read(|s| s.channel(channel).is_some()));
        self.core.join_call(channel).unwrap();
        until(|| self.core.read(|s| s.call.as_ref().is_some_and(|c| c.status == CallStatus::Connected)));
    }

    /// The conversation with `alice`, a friend, as they see it.
    fn conversation(&self, app: &App) -> Key {
        let (theirs, alice) = app.core.read(|s| (s.instances[0].id(), s.instances[0].me.id));
        app._runtime.block_on(app.core.add_friend(Key::new(theirs, self.user))).unwrap();
        app._runtime.block_on(self.core.add_friend(Key::new(self.id, alice))).unwrap();
        app._runtime.block_on(self.core.private_channel(self.id, vec![alice])).unwrap()
    }

    fn calls(&self, app: &App, channel: Key) {
        app._runtime.block_on(self.core.start_call(channel)).unwrap();
        until(|| self.core.read(|s| s.call.as_ref().is_some_and(|c| c.status == CallStatus::Connected)));
    }

    fn place(&self) -> Option<Snowflake> {
        self.core.read(|s| s.instance(self.id)?.guilds.values().find_map(|g| g.voice.get(&self.user)?.channel_id))
    }
}

fn row(channel: Key) -> String {
    format!("channel-{}", channel.id)
}

#[gpui_kit::test]
fn a_click_joins_and_another_one_moves(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let (lounge, garden) = (app.make("Lounge", Default::default()), app.make("Garden", Default::default()));
    assert!(app.bounds("call-panel").is_none(), "no call");
    // Looking is not joining.
    let command = if cfg!(target_os = "macos") { Modifiers::command() } else { Modifiers::control() };
    app.click(&row(lounge), command);
    assert_eq!((app.call(), app.core.read(|s| s.tabs().list().len())), (None, 2));

    app.click(&row(lounge), Modifiers::none());
    app.connected(lounge);
    assert_eq!(app.core.read(|s| s.tabs().active().location.channel()), Some(lounge));
    let me = app.core.read(|s| s.instance(lounge.instance).unwrap().me.id);
    for drawn in ["call-panel".to_owned(), "voice-page".to_owned(), format!("person-{me}")] {
        assert!(app.bounds(&drawn).is_some(), "{drawn} is not drawn");
    }
    // Again, where we are: only its page.
    let since = app.core.read(|s| s.call.as_ref().unwrap().since);
    app.click(&row(lounge), Modifiers::none());
    assert_eq!(app.core.read(|s| s.call.as_ref().unwrap().since), since);
    // Elsewhere, without a question.
    app.click(&row(garden), Modifiers::none());
    app.connected(garden);
    assert!(!app.cx.update(|_, cx| overlay::is_open(cx)));
    let panel = app.shell.read_with(app.cx, |shell, _| shell.call.clone());
    let since = app.core.read(|s| s.call.as_ref().unwrap().since);
    assert!(since.is_some());
    assert_eq!(panel.read_with(app.cx, |panel, cx| panel.counted_from(cx)), since);
    panel.update(app.cx, |panel, cx| panel.draw_early(cx));
    app.settle();
    assert_eq!(panel.read_with(app.cx, |panel, cx| panel.counted_from(cx)), since);
    // The panel stays with the call wherever one goes.
    app.core.go(Location::Channel(app.channels[1]));
    assert!(app.bounds("call-panel").is_some());

    app.press("ctrl-shift-m");
    assert_eq!(app.core.read(|s| (s.saved.muted, s.saved.deafened)), (true, false));
    app.press("ctrl-shift-d");
    assert_eq!(app.core.read(|s| (s.saved.muted, s.saved.deafened)), (true, true));
    // Speaking again means hearing again.
    app.press("ctrl-shift-m");
    assert_eq!(app.core.read(|s| (s.saved.muted, s.saved.deafened)), (false, false));
    app.press("ctrl-shift-d ctrl-shift-d");
    assert_eq!(app.core.read(|s| (s.saved.muted, s.saved.deafened)), (false, false));
    // Over the settings too: a microphone does not wait.
    app.cx.update(|window, cx| settings::open(settings::Page::default(), window, cx));
    app.settle();
    app.press("ctrl-shift-m");
    assert!(app.core.read(|s| s.saved.muted));

    app.core.leave_call();
    app.until(|s| s.call.is_none());
    app.press("escape");
    assert!(app.bounds("call-panel").is_none());
}

/// The messages of a voice channel, written without leaving the call.
#[gpui_kit::test]
fn a_voice_channel_is_written_in_too(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let lounge = app.make("Lounge", Default::default());
    app.click(&row(lounge), Modifiers::none());
    app.connected(lounge);
    assert!(app.bounds("voice-chat").is_none());
    let guild = app.guild();
    assert!(app.core.read(|s| s.is_talking_in(guild)));
    assert_eq!(
        app.core.read(|s| s.talking_in(guild).iter().map(|(c, who)| (*c, who.len())).collect::<Vec<_>>()),
        [(lounge, 1)]
    );

    let shell = app.shell.clone();
    app.cx.update(|window, cx| shell.update(cx, |shell, cx| shell.toggle_voice_chat(window, cx)));
    assert!(app.bounds("voice-chat").is_some() && app.bounds("voice-page").is_some());
    app.press("h e l l o enter");
    app.until(|s| {
        s.messages(lounge).is_some_and(|w| w.iter().any(|i| !i.is_pending() && i.message.content == "hello"))
    });
    assert_eq!(app.call(), Some(lounge));
    // It stays for the next voice channel, and leaves the other ones alone.
    app.core.go(Location::Channel(app.channels[0]));
    assert!(app.bounds("voice-chat").is_none());
    app.core.go(Location::Channel(lounge));
    assert!(app.bounds("voice-chat").is_some());
    app.cx.update(|window, cx| shell.update(cx, |shell, cx| shell.toggle_voice_chat(window, cx)));
    assert!(app.bounds("voice-chat").is_none() && app.bounds("voice-page").is_some());
}

#[gpui_kit::test]
fn what_prevents_a_call_is_explained(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let guest = app.guest("bob");
    let small = app.make("Small", ChannelEdit { user_limit: Some(1), ..Default::default() });
    let shut = Overwrite {
        id: app.guild().id,
        kind: OverwriteKind::Role,
        allow: Permissions::empty(),
        deny: Permissions::CONNECT,
    };
    let shut = ChannelEdit { permission_overwrites: Some(vec![shut]), ..Default::default() };
    let shut = app.make("Shut", shut);
    let theirs = |channel: Key| Key::new(guest.id, channel.id);
    until(|| guest.core.read(|s| s.channel(theirs(shut)).is_some()));
    let why = |channel| guest.core.join_call(theirs(channel)).unwrap_err();
    app.cx.update(|_, cx| {
        assert_eq!(errors::describe(&why(shut), cx.lang()), "You are not allowed to join this channel.");
    });
    // Owners go everywhere: `alice` sees a count, and comes in.
    guest.join(small);
    app.until(|s| calls::count(s, small).as_deref() == Some("1/1"));

    // The server comes back later: said, and nothing breaks.
    app._runtime.block_on(app.core.remove_instance(small.instance)).unwrap();
    app.cx.update(|_, cx| calls::join(small, cx));
    assert_eq!(app.said(), "This server is no longer in the list.");
    assert_eq!(app.call(), None);
}

#[gpui_kit::test]
fn who_talks_is_drawn_alone(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let lounge = app.make("Lounge", Default::default());
    app.core.mute_self(true);
    let guest = app.guest("bob");
    guest.join(lounge);
    app.click(&row(lounge), Modifiers::none());
    app.connected(lounge);
    let bob = guest.user;
    app.until(|s| s.call.as_ref().is_some_and(|c| c.people.contains_key(&bob)));
    app.settle();

    let seen = Rc::<RefCell<BTreeMap<&'static str, usize>>>::default();
    let shell = app.shell.clone();
    let watched = app.cx.update(|_, cx| {
        let mut all = Vec::new();
        macro_rules! watch {
            ($($name:literal: $view:expr),+ $(,)?) => { $({
                let seen = seen.clone();
                all.push(cx.observe(&$view, move |_, _| *seen.borrow_mut().entry($name).or_default() += 1));
            })+ };
        }
        let this = shell.read(cx);
        let pane = this.active(cx).read(cx);
        let (messages, composer, page) =
            (pane.messages().clone(), pane.composer().clone(), pane.voice().unwrap().clone());
        let (rail, sidebar, call, player) =
            (this.rail.clone(), this.sidebar.clone(), this.call.clone(), this.player.clone());
        let (user, banners, members, pane) =
            (this.user.clone(), this.banners.clone(), this.members.clone(), this.active(cx).clone());
        watch! {
            "shell": shell, "rail": rail, "sidebar": sidebar, "call": call, "player": player, "user": user,
            "banners": banners, "members": members, "pane": pane, "messages": messages, "composer": composer,
            "page": page,
        }
        let channels: Vec<_> = sidebar.read(cx).channel_views().map(|(_, view)| view.clone()).collect();
        for view in channels {
            watch!("channel": view);
        }
        let people: Vec<_> = sidebar.read(cx).person_views().map(|(user, view)| (user, view.clone())).collect();
        for (user, view) in people {
            if user == bob {
                watch!("bob in the sidebar": view);
            } else {
                watch!("somebody else": view);
            }
        }
        all
    });
    // Not only asked to be: what is around them is left as it was painted.
    let count = |app: &mut App| {
        app.cx.run_until_parked();
        app.cx.update(|_, cx| {
            let shell = app.shell.read(cx);
            let (sidebar, pane) = (shell.sidebar.read(cx), shell.active(cx).read(cx));
            let channels: usize = sidebar.channel_views().map(|(_, view)| view.read(cx).drawn).sum();
            let tiles = pane.voice().unwrap().read(cx).person_views();
            let mut people = BTreeMap::<bool, usize>::new();
            for (user, view) in sidebar.person_views().chain(tiles) {
                *people.entry(user == bob).or_default() += view.read(cx).drawn;
            }
            (channels, people)
        })
    };
    let (channels, people) = count(&mut app);
    let speaks = |s: &State| s.call.as_ref().is_some_and(|c| c.people.get(&bob).is_some_and(|p| p.speaking));
    // The state says it a moment before the window hears of it: both the list and the page follow.
    guest.ear.hush(false);
    app.until(speaks);
    until(|| count(&mut app).1[&true] >= people[&true] + 2);
    guest.ear.hush(true);
    app.until(|s| !speaks(s));
    until(|| count(&mut app).1[&true] >= people[&true] + 4);
    let (channels_after, people_after) = count(&mut app);
    assert_eq!((channels_after, people_after[&false]), (channels, people[&false]));
    let drawn = seen.take();
    assert!(drawn.get("bob in the sidebar").is_some_and(|n| *n >= 2), "{drawn:?}");
    assert_eq!(drawn.len(), 1, "nothing else is drawn again: {drawn:?}");
    drop(watched);
}

#[gpui_kit::test]
fn people_are_heard_silenced_and_moved(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let (lounge, garden) = (app.make("Lounge", Default::default()), app.make("Garden", Default::default()));
    let guest = app.guest("bob");
    guest.join(lounge);
    let (guild, bob) = (app.guild(), guest.user);
    app.until(|s| s.guild(guild).is_some_and(|g| g.voice.contains_key(&bob)));

    // Dropped on the other channel.
    let (from, to) = (app.place(&format!("person-{bob}")), app.place(&row(garden)));
    app.drag(from, to);
    app.drop(to);
    app.until(|s| s.guild(guild).unwrap().voice[&bob].channel_id == Some(garden.id));
    until(|| guest.place() == Some(garden.id));

    // The menu of the person. Down once, on the volume, then the arrows.
    let person = guild.with(bob);
    let at = app.place(&format!("person-{bob}"));
    app.cx.update(|window, cx| menus::user::open(guild, bob, at, window, cx));
    app.settle();
    let volume = |app: &App| app.core.read(|s| s.settings.voice.heard(person).volume);
    let entries = app.cx.update(|_, cx| menus::user::labels(guild, bob, cx));
    let place = entries.iter().position(|e| e == "User volume").unwrap();
    app.press(&vec!["down"; place + 1].join(" "));
    app.press("right");
    app.settle();
    assert_eq!(volume(&app), 1.1);
    app.press("left");
    app.settle();
    app.press("left");
    app.settle();
    assert_eq!(volume(&app), 0.9);
    app.press("enter");
    app.settle();
    assert_eq!(volume(&app), 1.0);
    app.press("down enter");
    app.settle();
    assert!(app.core.read(|s| s.settings.voice.heard(person).muted));
    app.press("enter");
    app.settle();
    assert!(!app.core.read(|s| s.settings.voice.heard(person).muted));
    app.press("escape");
    for expected in ["Mute for everybody", "Keep from hearing", "Move to", "Disconnect"] {
        assert!(entries.iter().any(|e| e == expected), "{entries:?}");
    }

    // Both ends say it.
    let edit = MemberEdit { mute: Some(true), ..Default::default() };
    app.cx.update(|_, cx| calls::silence(guild, bob, edit, cx));
    app.until(|s| s.guild(guild).unwrap().voice[&bob].mute);
    app.cx.update(|_, cx| calls::move_to(guild, bob, None, cx));
    app.until(|s| !s.guild(guild).unwrap().voice.contains_key(&bob));
    until(|| guest.core.read(|s| s.call.is_none()));
}

#[gpui_kit::test]
fn a_call_that_ends_says_why(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let lounge = app.make("Lounge", Default::default());
    app.click(&row(lounge), Modifiers::none());
    app.connected(lounge);
    app._runtime.block_on(app.core.delete_channel(lounge)).unwrap();
    app.until(|s| s.call.is_none());
    until(|| {
        app.cx.run_until_parked();
        !app.said().is_empty()
    });
    assert_eq!(app.said(), "This channel no longer exists, or you cannot see it any more.");
    assert!(app.bounds("call-panel").is_none());
}

/// The server would refuse it: nothing leads there.
#[gpui_kit::test]
fn nobody_moves_their_other_device_without_the_permission(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let lounge = app.make("Lounge", Default::default());
    let phone = app.guest("bob");
    phone.join(lounge);
    let desk = app.device("bob", "desk", phone.user, app.guild().id);
    until(|| desk.place() == Some(lounge.id));
    let movable = |guest: &Guest| {
        let lounge = Key::new(guest.id, lounge.id);
        guest.core.read(|s| calls::is_movable(s, lounge, guest.user))
    };
    assert_eq!((movable(&phone), movable(&desk)), (true, false));
    let edit = MemberEdit { channel_id: Some(None), ..Default::default() };
    let refused = desk.core.edit_member(Key::new(desk.id, app.guild().id), desk.user, edit, String::new());
    assert!(app._runtime.block_on(refused).is_err());
}

/// Wherever the keyboard goes meanwhile: the microphone would stay open.
#[gpui_kit::test]
fn a_key_let_go_is_heard_from_everywhere(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    app.cx.update(|_, cx| voice::init(cx));
    app.core.update_settings(|s| {
        s.voice.talk_key = Some("f8".into());
        s.voice.sound.activation = Activation::PushToTalk { release: 200 };
    });
    let held = |app: &mut App| app.cx.update(|_, cx| voice::keys(cx).unwrap().read(cx).is_held());
    until(|| {
        app.settle();
        app.cx.update(|_, cx| voice::keys(cx).unwrap().read(cx).waits())
    });
    let key = || Keystroke::parse("f8").unwrap();
    let down = |app: &mut App| {
        app.cx.simulate_event(KeyDownEvent { keystroke: key(), is_held: false, prefer_character_input: false });
        app.settle();
        assert!(held(app));
    };
    let up = |app: &mut App, what: &str| {
        app.cx.simulate_event(KeyUpEvent { keystroke: key() });
        app.settle();
        assert!(!held(app), "{what}");
    };
    let me = app.core.read(|s| s.instances[0].me.id);
    let guild = app.guild();
    type Goes = fn(&mut App, Key, Snowflake);
    let ways: [(&str, Goes); 6] = [
        ("nowhere", |_, _, _| ()),
        ("a menu", |app, guild, me| {
            app.cx.update(|window, cx| menus::user::open(guild, me, point(px(300.0), px(300.0)), window, cx));
        }),
        ("the settings", |app, _, _| {
            app.cx.update(|window, cx| settings::open(settings::Page::Voice, window, cx));
        }),
        ("the switcher", |app, _, _| app.press("ctrl-k")),
        ("another place", |app, _, _| app.core.go(Location::Channel(app.channels[1]))),
        ("no field", |app, _, _| app.cx.update(|window, cx| window.blur(cx))),
    ];
    for (what, go) in ways {
        // Pressed before, and let go there; then the other way round.
        down(&mut app);
        go(&mut app, guild, me);
        app.settle();
        up(&mut app, what);
        down(&mut app);
        app.press("escape");
        app.settle();
        up(&mut app, what);
        app.press("escape");
        app.core.go(Location::Channel(app.channels[0]));
        app.settle();
    }
    // Nothing tells it to a window that is gone.
    down(&mut app);
    app.cx.update(|window, _| window.remove_window());
    let gone = app.cx.cx.update(|cx| voice::keys(cx).unwrap().read(cx).is_held());
    assert!(!gone, "the window is gone");
}

#[gpui_kit::test]
fn a_test_ends_with_its_page(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    for quickly in [false, true] {
        app.cx.update(|window, cx| settings::open(settings::Page::Voice, window, cx));
        app.settle();
        app.core.test_microphone(true);
        if !quickly {
            app.until(|s| s.sound.testing);
        }
        app.press("escape");
        app.settle();
        std::thread::sleep(Duration::from_millis(300));
        app.until(|s| !s.sound.testing);
        assert!(app.core.sound_levels().is_none());
    }
    // Nor does it go on for a window that nobody sees, and it can start again.
    app.cx.update(|window, cx| settings::open(settings::Page::Voice, window, cx));
    app.settle();
    for _ in 0..2 {
        app.core.test_microphone(true);
        app.until(|s| s.sound.testing);
        app.settle();
        app.core.view(|v| v.visible = false);
        until(|| {
            app.cx.executor().advance_clock(Duration::from_millis(50));
            app.cx.run_until_parked();
            app.core.read(|s| !s.sound.testing)
        });
        app.core.view(|v| v.visible = true);
        app.settle();
    }
    // The page looks for devices on a runtime that ends before the window.
    app.press("escape");
    app.settle();
}

#[gpui_kit::test]
fn a_call_is_answered_from_wherever_one_is(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let bob = app.guest("bob");
    let theirs = bob.conversation(&app);
    let dm = Key::new(app.channels[0].instance, theirs.id);
    let ringing = |app: &mut App| app.until(|s| s.incoming().iter().any(|call| call.channel == dm));
    let (card, decline, answer) =
        (format!("incoming-{}", dm.id), format!("decline-{}", dm.id), format!("answer-{}", dm.id));
    assert!(app.bounds(&card).is_none());
    bob.calls(&app, theirs);
    ringing(&mut app);
    // Over a page too, and without taking the keyboard.
    app.cx.update(|window, cx| settings::open(settings::Page::default(), window, cx));
    let (window, shown) = (app.cx.update(|window, _| window.bounds().size), app.bounds(&card).unwrap());
    assert!(shown.left() >= px(0.0) && shown.right() <= window.width);
    // Refused there, and the other one goes on waiting.
    app.click(&decline, Modifiers::none());
    app.until(|s| s.incoming().is_empty());
    assert!(app.bounds(&card).is_none());
    until(|| bob.core.read(|s| s.private_call(theirs).is_some_and(|call| call.ringing.is_empty())));
    assert!(bob.core.read(|s| s.call.is_some()) && app.call().is_none());

    // Called again, and answered: the page gives way to the conversation, with its call above.
    app._runtime.block_on(bob.core.ring(theirs, None)).unwrap();
    ringing(&mut app);
    app.click(&answer, Modifiers::none());
    app.connected(dm);
    assert_eq!(app.core.read(|s| s.tabs().active().location.channel()), Some(dm));
    for drawn in ["call-panel".to_owned(), "call-area".to_owned(), format!("person-{}", bob.user)] {
        assert!(app.bounds(&drawn).is_some(), "{drawn} is not drawn");
    }
    assert!(app.bounds(&card).is_none());
    // There is still room for the messages and for the field.
    let area = app.bounds("call-area").unwrap();
    let pane = app.cx.update(|window, _| window.bounds().size.height);
    assert!(area.size.height < pane * 0.5, "{:?} of {pane:?}", area.size.height);
    // The menu of the other one: how loud they are, and nothing of a moderator.
    let labels = app.cx.update(|_, cx| menus::user::labels(dm, bob.user, cx));
    assert!(labels.iter().any(|l| l == "User volume") && !labels.iter().any(|l| l == "Move to"), "{labels:?}");
    assert!(!labels.iter().any(|l| l == "Call"), "already in it");

    // They leave: we stay, may ring again, then leave.
    bob.core.leave_call();
    app.until(|s| s.call.as_ref().is_some_and(|c| c.people.is_empty()));
    app.settle();
    assert_eq!(app.call(), Some(dm));
    app.core.leave_call();
    app.until(|s| s.private_call(dm).is_none());
    assert!(app.bounds("call-area").is_none() && app.bounds("call-panel").is_none());
}

#[gpui_kit::test]
fn a_missed_call_can_be_returned(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    let bob = app.guest("bob");
    let theirs = bob.conversation(&app);
    let dm = Key::new(app.channels[0].instance, theirs.id);
    bob.calls(&app, theirs);
    app.until(|s| s.incoming().iter().any(|call| call.channel == dm));
    let label =
        |app: &mut App| app.cx.update(|_, cx| cx.core().read(|s| calls::mark(s, dm, cx.lang()).map(|m| m.label)));
    assert_eq!(label(&mut app).as_deref(), Some("Calling you"));
    // With the keys, whatever is being written.
    app.core.go(Location::Channel(dm));
    app.settle();
    app.press("escape");
    app.until(|s| s.incoming().is_empty());
    assert_eq!(label(&mut app).as_deref(), Some("Call in progress"));
    let message = app.core.read(|s| s.private_call(dm).unwrap().message.unwrap());
    let button = format!("call-{message}");
    app.until(|s| s.message(dm, message).is_some());
    assert!(app.bounds(&button).is_some(), "to join it");
    bob.core.leave_call();
    app.until(|s| s.private_call(dm).is_none());
    app.until(|s| s.message(dm, message).unwrap().message.call.as_ref().unwrap().ended_timestamp.is_some());
    assert_eq!(label(&mut app), None);
    // Its button calls back.
    app.click(&button, Modifiers::none());
    app.connected(dm);
    until(|| bob.core.read(|s| s.incoming().iter().any(|call| call.channel == theirs)));
    assert_eq!(label(&mut app).as_deref(), Some("In the call"));
    app.core.leave_call();
    app.until(|s| s.call.is_none() && s.private_call(dm).is_none());
    until(|| bob.core.read(|s| s.incoming().is_empty()));
    // Then with the shortcut, which they answer with theirs.
    app.press("ctrl-'");
    app.connected(dm);
    app.core.leave_call();
    app.until(|s| s.private_call(dm).is_none());
    bob.calls(&app, theirs);
    app.until(|s| !s.incoming().is_empty());
    app.press("ctrl-enter");
    app.connected(dm);
}

impl App<'_> {
    /// Everybody's screens and cameras go on, until something happens.
    #[track_caller]
    fn drawing(&mut self, guests: &[&Guest], done: impl Fn(&mut Self) -> bool) {
        for _ in 0..1500 {
            guests.iter().map(|guest| &guest.hand).chain([&self.hand]).for_each(|hand| _ = hand.draw());
            self.settle();
            if done(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it never happened");
    }

    fn received(&mut self) -> usize {
        self.cx.update(|_, cx| calls::show::received(cx))
    }

    /// Whether the pictures of a stream are on the page of the call.
    fn sees(&mut self, user: Snowflake) -> bool {
        self.cx.update(|_, cx| {
            let pane = self.shell.read(cx).active(cx).read(cx);
            let screen = pane.voice().and_then(|page| page.read(cx).screen_of(user).cloned());
            screen.is_some_and(|screen| screen.read(cx).is_there(cx))
        })
    }
}

impl Guest {
    fn shares(&self) {
        let source = Source::Screen(SourceId("screen".into()));
        let settings = self.core.read(|s| s.settings.video.screen());
        let channel = self.core.read(|s| s.call.as_ref().unwrap().channel);
        self.core.start_sharing(Share { channel, source, name: "Screen".into(), settings, sound: None }).unwrap();
    }
}

#[gpui_kit::test]
fn a_shared_screen_is_only_received_while_it_is_seen(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let lounge = app.make("Lounge", Default::default());
    let guest = app.guest("bob");
    guest.join(lounge);
    guest.shares();
    let (bob, person) = (guest.user, lounge.with(guest.user));
    app.drawing(&[&guest], |app| app.core.read(|s| s.voice_state(lounge, bob).is_some_and(|v| v.self_stream)));
    let (offer, tile) = (format!("watch-{bob}"), format!("stream-{bob}"));
    // From outside, one sees that there is something, without a way in.
    let command = if cfg!(target_os = "macos") { Modifiers::command() } else { Modifiers::control() };
    app.click(&row(lounge), command);
    app.press("ctrl-tab");
    app.settle();
    assert!(app.bounds(&tile).is_some() && app.bounds(&offer).is_none());

    app.cx.update(|_, cx| calls::join(lounge, cx));
    app.connected(lounge);
    let small = app.bounds(&tile).unwrap().size;
    app.click(&offer, Modifiers::none());
    app.drawing(&[&guest], |app| app.sees(bob));
    assert_eq!(app.received(), 1);
    assert!(app.bounds(&tile).unwrap().size.width > small.width, "in front of the others");

    // In the whole window, then back.
    let at = app.place(&tile);
    let video = VideoId { person, screen: true };
    app.cx.update(|window, cx| calls::cinema::open(video, window, cx));
    assert!(app.bounds("cinema").unwrap().contains(&at));
    app.press("escape");
    assert!(app.bounds("cinema").is_none() && app.sees(bob));

    // Behind the settings nobody sees it: what comes then is the last of it.
    app.cx.update(|window, cx| settings::open(settings::Page::Language, window, cx));
    app.drawing(&[&guest], |app| app.received() == 0);
    assert!(app.core.read(|s| s.videos.watched.contains_key(&person)), "it is still heard");
    app.press("escape");
    app.drawing(&[&guest], |app| app.sees(bob) && app.received() == 1);
    // Nor in another tab.
    app.core.go(Location::Channel(app.channels[0]));
    app.drawing(&[&guest], |app| app.received() == 0);

    guest.core.stop_sharing();
    app.until(|s| s.videos.watched.is_empty());
    assert_eq!(app.said(), "bob stopped sharing their screen.");
    assert!(app.call().is_some());
}

#[gpui_kit::test]
fn a_small_window_follows_the_call(cx: &mut TestAppContext) {
    use calls::mini::{self, Mini};
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let small = |app: &mut App| app.cx.update(|_, cx| (mini::is_open(cx), Mini::video(cx)));
    let open = |app: &mut App, video| {
        app.cx.update(|_, cx| mini::open(video, cx));
        app.settle();
    };
    open(&mut app, None);
    assert!(!small(&mut app).0, "there is no call");

    let lounge = app.make("Lounge", Default::default());
    let guest = app.guest("bob");
    guest.join(lounge);
    guest.shares();
    app.cx.update(|_, cx| calls::join(lounge, cx));
    app.connected(lounge);
    app.click("panel-small", Modifiers::none());
    assert_eq!(small(&mut app), (true, None), "people: nothing is watched yet");
    assert_eq!(app.cx.windows().len(), 2);
    open(&mut app, None);
    assert_eq!(app.cx.windows().len(), 2, "only one");

    let video = VideoId { person: lounge.with(guest.user), screen: true };
    let shares = |s: &State| s.voice_state(lounge, guest.user).is_some_and(|v| v.self_stream);
    app.drawing(&[&guest], |app| app.core.read(shares));
    app.cx.update(|_, cx| calls::video::watch(video.person, cx));
    app.drawing(&[&guest], |app| app.core.read(|s| s.videos.watched.contains_key(&video.person)));
    app.settle();
    assert_eq!(small(&mut app).1, Some(video), "a screen comes first");
    guest.core.stop_sharing();
    app.until(|s| s.videos.watched.is_empty());
    app.settle();
    assert_eq!(small(&mut app), (true, None));

    app.core.leave_call();
    app.until(|s| s.call.is_none());
    app.settle();
    assert!(!small(&mut app).0 && app.cx.windows().len() == 1, "it ends with the call");
    let kept = app.cx.update(|_, cx| crate::interface::read(cx.core()).mini);
    assert!(kept.is_some(), "where it was");
}

#[gpui_kit::test]
fn sharing_is_chosen_and_never_forgotten(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let lounge = app.make("Lounge", Default::default());
    app.click(&row(lounge), Modifiers::none());
    app.connected(lounge);
    app.click("panel-share", Modifiers::none());
    // The previews come after the names.
    app.drawing(&[], |app| app.bounds("offer-0").is_some());
    assert!(app.core.read(|s| s.videos.screen.is_none()), "nothing is shared by choosing");
    let at = app.place("offer-0");
    app.cx.simulate_event(gpui_kit::MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    app.cx.simulate_event(gpui_kit::MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
    });
    let me = app.core.read(|s| s.instances[0].me.id);
    app.drawing(&[], |app| app.sees(me));
    app.core.read(|s| {
        let sent = s.videos.screen.as_ref().unwrap();
        assert_eq!((sent.name.as_str(), sent.formats[0].height), ("Screen 1", 720));
    });
    // Said wherever we are, with a way to stop.
    app.core.go(Location::Friends);
    app.settle();
    assert!(app.bounds("sharing").is_some());
    // What is lost is said, and the call goes on.
    app.hand.stop(turbocord_core::video::Error::Lost);
    app.until(|s| s.videos.screen.is_none());
    assert_eq!(app.said(), "Your screen: What you were sharing was closed or unplugged.");
    assert!(app.bounds("sharing").is_none() && app.call() == Some(lounge));

    app.click("panel-camera", Modifiers::none());
    app.drawing(&[], |app| app.core.read(|s| s.instances[0].guilds.values().any(|g| g.voice[&me].self_video)));
    app.click("panel-camera", Modifiers::none());
    app.until(|s| s.videos.camera.is_none());
}

impl App<'_> {
    /// Two clicks where something is drawn.
    fn double_click(&mut self, what: &str) {
        let (position, modifiers, button) = (self.place(what), Modifiers::none(), MouseButton::Left);
        self.cx.simulate_event(gpui_kit::MouseDownEvent {
            position,
            modifiers,
            button,
            click_count: 2,
            first_mouse: false,
        });
        self.cx.simulate_event(gpui_kit::MouseUpEvent { position, modifiers, button, click_count: 2 });
        self.settle();
    }

    /// Joins, and shares the only screen.
    fn shares_in(&mut self, channel: Key) {
        self.cx.update(|_, cx| calls::join(channel, cx));
        self.connected(channel);
        self.cx.update(|_, cx| calls::video::choose(cx));
        self.drawing(&[], |app| app.bounds("offer-0").is_some());
        self.double_click("offer-0");
        self.drawing(&[], |app| {
            app.core.read(|s| s.videos.screen.as_ref().is_some_and(|sent| !sent.formats.is_empty()))
        });
    }
}

/// A moderator may move us while we choose: other people would see it.
#[gpui_kit::test]
fn what_is_chosen_for_some_people_is_not_shown_to_others(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let (lounge, garden) = (app.make("Lounge", Default::default()), app.make("Garden", Default::default()));
    app.cx.update(|_, cx| calls::join(lounge, cx));
    app.connected(lounge);
    app.cx.update(|_, cx| calls::video::choose(cx));
    app.drawing(&[], |app| app.bounds("offer-0").is_some());
    let (guild, me) = (app.guild(), app.core.read(|s| s.instances[0].me.id));
    let there = MemberEdit { channel_id: Some(Some(garden.id)), ..Default::default() };
    app._runtime.block_on(app.core.edit_member(guild, me, there, String::new())).unwrap();
    app.connected(garden);
    app.double_click("offer-0");
    std::thread::sleep(Duration::from_millis(300));
    app.settle();
    assert!(app.core.read(|s| s.videos.screen.is_none()), "nobody there was chosen to see it");
    assert_eq!(app.said(), "Your screen: You are in another channel now.");
    // A new choice is about those who are there.
    app.shares_in(garden);
}

/// Moved while showing something: it stops, and the reason makes sense.
#[gpui_kit::test]
fn what_we_show_stops_when_we_are_moved(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let (lounge, garden) = (app.make("Lounge", Default::default()), app.make("Garden", Default::default()));
    app.shares_in(lounge);
    let (guild, me) = (app.guild(), app.core.read(|s| s.instances[0].me.id));
    let there = MemberEdit { channel_id: Some(Some(garden.id)), ..Default::default() };
    app._runtime.block_on(app.core.edit_member(guild, me, there, String::new())).unwrap();
    app.connected(garden);
    assert!(app.core.read(|s| s.videos.screen.is_none()));
    assert_eq!(app.said(), "Your screen: You are in another channel now.");

    // Nor does a computer that wakes up go on showing.
    app.shares_in(garden);
    app.cx.update(|_, cx| calls::video::asleep(cx));
    app.until(|s| s.videos.screen.is_none());
    assert!(app.said().starts_with("The computer went to sleep") && app.call() == Some(garden));
}

/// The camera asked for one call does not come on in the next one.
#[gpui_kit::test]
fn a_video_call_that_did_not_begin_leaves_the_camera_off(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.cx.update(|_, cx| voice::init(cx));
    let bob = app.guest("bob");
    let theirs = bob.conversation(&app);
    let dm = app._runtime.block_on(app.core.private_channel(app.channels[0].instance, vec![bob.user])).unwrap();
    app.until(|s| s.channel(dm).is_some());
    // The server is away: said, and nothing begins.
    app.core.disconnect(dm.instance);
    app.until(|s| s.instances[0].connection != Connection::Online);
    app.cx.update(|_, cx| calls::video::start_with_camera(dm, cx));
    app.settle();
    app._runtime.block_on(app.core.reconnect(dm.instance)).unwrap();
    app.until(|s| s.instances[0].connection == Connection::Online);
    // They call, and one answers as usual.
    bob.calls(&app, theirs);
    app.until(|s| !s.incoming().is_empty());
    app.click(&format!("answer-{}", dm.id), Modifiers::none());
    app.connected(dm);
    std::thread::sleep(Duration::from_millis(300));
    app.settle();
    assert!(app.core.read(|s| s.videos.camera.is_none()), "nobody asked for it in this call");
    // Asked for this one, it comes.
    app.cx.update(|_, cx| calls::video::start_with_camera(dm, cx));
    app.until(|s| s.videos.camera.is_some());
}

/// Whatever covers the panel of the call, and in a window too narrow for it.
#[gpui_kit::test]
fn that_we_share_is_said_wherever_we_look(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.core.go(Location::Channel(app.channels[0]));
    let lounge = app.make("Lounge", Default::default());
    app.shares_in(lounge);
    // In the panel of the call, or over everything where that is not seen.
    let said = |app: &mut App| ["sharing", "sharing-strip"].map(|sign| app.bounds(sign).is_some());
    assert_eq!(said(&mut app), [true, false]);
    app.cx.update(|window, cx| settings::open(settings::Page::Language, window, cx));
    assert_eq!(said(&mut app), [false, true], "in the settings");
    app.press("escape");
    assert_eq!(said(&mut app), [true, false]);
    app.cx.simulate_resize(size(px(420.0), px(700.0)));
    app.core.go(Location::Channel(app.channels[0]));
    assert_eq!(said(&mut app), [false, true], "in a narrow window");
    app.click("strip-stop", Modifiers::none());
    app.until(|s| s.videos.screen.is_none());
    assert_eq!(said(&mut app), [false, false]);
}

/// In a narrow window, a long message takes several lines instead of being cut.
#[gpui_kit::test]
fn what_is_said_fits_in_a_narrow_window(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    app.cx.simulate_resize(size(px(420.0), px(700.0)));
    app.cx.update(|_, cx| overlay::toast(cx.t(crate::i18n::video::DENIED), cx));
    let toast = app.bounds("snackbar").unwrap();
    assert!(toast.left() >= px(0.0) && toast.right() <= px(420.0), "{toast:?}");
    assert!(toast.size.height > px(60.0) && toast.bottom() <= px(700.0), "{toast:?}");
}
