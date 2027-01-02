//! The panes as they are used: a window without a screen, on real servers of this
//! computer.

use super::{Shell, window};
use crate::{
    bridge, cache,
    chat::{Medium, Origin, contents},
    files, http, interactions, interface, keys, look, overlay,
    popups::album::{Album, Edge, Shot, Side as End, Step, page, query},
    popups::reverse::{self, Service},
    shared::AppExt,
    shared::Shared,
    translate,
};
use gpui_kit::{
    AppContext, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px, size,
};
use std::{path::PathBuf, rc::Rc, sync::Arc, time::Duration};
use tokio::runtime::Runtime;
use turbocord_core::{
    Core, CoreConfig, InstanceId, Key, Location, LoginStep, MemoryStore, NoHooks, Outgoing, PaneId, Side, State,
    audio::synthetic::Synthetic,
    client::{Upload, UploadSource},
    video::synthetic::{self as video, Hand},
};
use turbocord_server::{Server, admin::Admin, config::Config};
use turbocord_translate::{Failure, Language, State as Pack};

mod accounts;
mod calls;
mod light;
mod live;
mod panels;
mod people;
#[path = "../../../core/tests/calls/pretend.rs"]
mod pretend;
mod words;

const PASSWORD: &str = "correct horse battery";

struct App<'a> {
    /// The first channel of a guild on each server.
    channels: [Key; 2],
    core: Core,
    shell: Entity<Shell>,
    cx: &'a mut VisualTestContext,
    /// Draws what our screen and our camera see.
    hand: Hand,
    dir: tempfile::TempDir,
    _servers: [Admin; 2],
    // Last: what is above still uses it when it goes.
    _runtime: Runtime,
}

/// A server with someone who owns a guild, and the account of that person.
fn join(runtime: &Runtime, core: &Core, dir: PathBuf) -> (Admin, Key) {
    let _inside = runtime.enter();
    let config = Config { data_dir: dir, bind: Some(([127, 0, 0, 1], 0).into()), ..Default::default() };
    let server = Server::bind(config).unwrap();
    let (admin, address) = (server.admin(), server.address().to_string());
    runtime.spawn(server.run(std::future::pending()));
    let owner = admin.add_user("alice", PASSWORD, true).unwrap();
    let guild = admin.create_guild(owner, "Home").unwrap();
    let id: InstanceId = runtime.block_on(async {
        let endpoints = core.discover(&address).await.unwrap();
        let LoginStep::Done(id) = core.log_in(endpoints).unwrap().password("alice", PASSWORD).await.unwrap() else {
            panic!("no second factor was asked for");
        };
        id
    });
    let guild = Key::new(id, guild);
    until(|| core.read(|s| s.guild(guild).is_some()));
    let Location::Channel(channel) = core.read(|s| s.entrance(guild)) else { panic!("a guild without a channel") };
    (admin, channel)
}

#[track_caller]
fn until(mut done: impl FnMut() -> bool) {
    for _ in 0..2000 {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("it never happened");
}

impl<'a> App<'a> {
    /// The window, on the friends.
    fn open(cx: &'a mut TestAppContext) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let mut config = CoreConfig::new(dir.path().join("data"), "en-US");
        config.runtime = Some(runtime.handle().clone());
        config.secrets = Arc::new(MemoryStore::default());
        // Never the sound card of whoever runs the tests.
        config.backends = Arc::new(|| Box::new(Synthetic::voice(140.0).0));
        // Nor their screen.
        let (computer, hand) = video::Synthetic::new();
        config.video = Arc::new(computer);
        let (core, changes) = runtime.block_on(Core::start(config, Arc::new(NoHooks))).unwrap();
        let (one, first) = join(&runtime, &core, dir.path().join("one"));
        let (two, second) = join(&runtime, &core, dir.path().join("two"));
        // The network answers from threads that the executor of the test does not know.
        cx.executor().allow_parking();
        cx.update(|cx| {
            let hub = cx.new(|_| bridge::Hub);
            cx.set_global(Shared { core: core.clone(), hub, data_dir: dir.path().into(), window: None });
            look::init(turbocord_theme::Library::load(&dir.path().join("themes")), cx);
            keys::init(cx);
            interactions::init(cx);
            let downloads = http::Downloads::new(&core, cache::Cache::new(dir.path().join("pictures"))).unwrap();
            turbocord_ui::Media::init(Arc::new(downloads.clone()), 1 << 20, look::animate(cx), cx);
            files::init(downloads, cx);
            translate::init(cx);
            crate::speech::init(cx);
            crate::notes::init(cx);
            crate::dialogs::switcher::twice::init(cx);
            bridge::pump(changes, cx);
            window::show(cx, |_| ());
        });
        cx.run_until_parked();
        let window = cx.update(|cx| cx.shared().window.clone().unwrap());
        let shell = window.shell.upgrade().unwrap();
        let cx = VisualTestContext::from_window(window.handle, cx).into_mut();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let channels = [first, second];
        Self { channels, core, shell, cx, hand, dir, _servers: [one, two], _runtime: runtime }
    }

    /// The conversation of each server in a pane, the one of the second being active.
    fn side_by_side(cx: &'a mut TestAppContext) -> (Self, [PaneId; 2]) {
        let mut app = Self::open(cx);
        let [first, second] = app.channels;
        app.core.go(Location::Channel(first));
        let left = app.pane();
        app.core.tabs(|t| t.open_split(left, Side::Right, Location::Channel(second)));
        let right = app.pane();
        app.until(|s| [first, second].iter().all(|c| s.messages(*c).is_some_and(|w| w.ready)));
        app.settle();
        (app, [left, right])
    }

    /// Keys one after the other, without a pause, named as outside of macOS.
    fn press(&mut self, keys: &str) {
        let own = |key: &str| match key.strip_prefix("ctrl-").filter(|k| !k.ends_with("tab")) {
            Some(key) => format!("cmd-{key}"),
            None => key.replace("alt-shift-", "cmd-alt-"),
        };
        let keys: Vec<_> =
            keys.split(' ').map(|k| if cfg!(target_os = "macos") { own(k) } else { k.to_owned() }).collect();
        self.cx.simulate_keystrokes(&keys.join(" "));
    }

    fn pane(&self) -> PaneId {
        self.core.read(|s| s.tabs().active_pane().id)
    }

    /// Draws what is pending.
    fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    #[track_caller]
    fn until(&mut self, done: impl Fn(&State) -> bool) {
        until(|| {
            self.cx.run_until_parked();
            self.core.read(&done)
        });
    }

    /// The text and the number of files of a message field.
    fn field(&mut self, pane: PaneId) -> (String, usize) {
        let shell = self.shell.clone();
        self.cx.update(|_, cx| {
            let composer = shell.read(cx).pane(pane).unwrap().read(cx).composer().clone();
            composer.read(cx).content(cx)
        })
    }

    /// Pastes in the active pane.
    fn write(&mut self, text: &str) {
        let (shell, pane) = (self.shell.clone(), self.pane());
        self.cx.update(|window, cx| {
            let composer = shell.read(cx).pane(pane).unwrap().read(cx).composer().clone();
            composer.update(cx, |composer, cx| composer.insert(text, window, cx));
        });
        self.settle();
    }

    fn texts(&self, channel: Key) -> Vec<String> {
        self.core.read(|s| {
            let sent = s.messages(channel).into_iter().flat_map(|w| w.iter().map(|i| i.message.content.clone()));
            sent.filter(|t| !t.is_empty()).collect()
        })
    }

    /// Somewhere among the messages of a pane.
    fn middle(&mut self, pane: PaneId) -> Point<Pixels> {
        let shell = self.shell.clone();
        self.cx.update(|_, cx| {
            let pane = shell.read(cx).pane(pane).unwrap().read(cx);
            pane.messages().read(cx).viewport().center()
        })
    }

    /// The first tab of a pane: above its messages, past the two arrows.
    fn tab(&mut self, pane: PaneId) -> Point<Pixels> {
        let shell = self.shell.clone();
        self.cx.update(|_, cx| {
            let view = shell.read(cx).pane(pane).unwrap().read(cx);
            let left = view.messages().read(cx).viewport().origin.x;
            point(left + px(100.0), px(turbocord_ui::tabs::tab_height(cx) / 2.0))
        })
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.cx.simulate_mouse_move(from, None, Modifiers::none());
        self.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        for step in [from + point(px(10.0), px(0.0)), to - point(px(3.0), px(0.0)), to] {
            self.cx.simulate_mouse_move(step, MouseButton::Left, Modifiers::none());
            self.settle();
        }
    }

    fn drop(&mut self, at: Point<Pixels>) {
        self.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        self.settle();
    }
}

#[gpui_kit::test]
fn what_is_typed_goes_to_the_pane_just_reached(cx: &mut TestAppContext) {
    let (mut app, [left, right]) = App::side_by_side(cx);
    let [first, second] = app.channels;
    app.press("r i g h t");
    assert_eq!((app.field(left).0.as_str(), app.field(right).0.as_str()), ("", "right"));
    // Without a pause, as one types: nothing was drawn in between.
    app.press("alt-shift-left l e f t enter alt-shift-right enter");
    app.until(|s| {
        let sent =
            |c: Key| s.messages(c).is_some_and(|w| w.iter().any(|i| !i.is_pending() && !i.message.content.is_empty()));
        sent(first) && sent(second)
    });
    assert_eq!((app.texts(first), app.texts(second)), (vec!["left".into()], vec!["right".into()]));
    // The same goes for a tab, and for a pane that opens.
    app.press("a ctrl-t ctrl-shift-tab b ctrl-\\ c");
    let last = app.pane();
    assert_eq!((app.field(right).0.as_str(), app.field(last).0.as_str()), ("ab", "c"));
    assert!(app.core.read(|s| s.draft(first).is_none()));
}

#[gpui_kit::test]
fn a_long_text_leaves_in_order_and_comes_back_when_stopped(cx: &mut TestAppContext) {
    let (mut app, [left, right]) = App::side_by_side(cx);
    let [first, second] = app.channels;
    let words = |count: usize| (0..count).map(|n| format!("word{n:04} ")).collect::<String>();
    // 4,500 characters, then too many for ten messages.
    app.write(&words(500));
    app.press("enter");
    app.until(|s| s.messages(second).is_some_and(|w| w.iter().filter(|i| !i.is_pending()).count() >= 3));
    app.settle();
    let sent = app.texts(second);
    assert_eq!(sent.join(" "), words(500).trim());
    assert!(sent.len() == 3 && sent.iter().all(|t| t.chars().count() <= 2000), "{}", sent.len());
    assert_eq!((app.field(right).0.as_str(), app.texts(first).len()), ("", 0));

    let desk = {
        let shell = app.shell.clone();
        app.cx.update(|_, cx| shell.read(cx).pane(left).unwrap().read(cx).composer().read(cx).desk().clone())
    };
    app.press("alt-shift-left");
    app.write(&words(2000));
    app.press("enter");
    app.until(|_| desk.leaving(first).is_some_and(|l| l.place > 1));
    // Nothing gets between them, and what is written meanwhile stays after the rest.
    app.press("m o r e enter");
    desk.stop_leaving(first);
    app.until(|_| desk.leaving(first).is_none());
    app.settle();
    let sent = app.texts(first).join(" ");
    // The key pressed for nothing is a new line in these tests only.
    assert_eq!(format!("{sent} {}", app.field(left).0.trim()), format!("{}\nmore", words(2000).trim()));

    // Turned off, or too long: Enter does nothing.
    app.press("alt-shift-right");
    app.core.update_settings(|s| s.features.split_long = false);
    app.write(&words(500));
    app.press("enter");
    assert_eq!(app.field(right).0.trim(), words(500).trim());
    app.core.update_settings(|s| s.features.split_long = true);
    app.write(&words(2000));
    app.press("enter");
    assert_eq!((app.field(right).0.split_whitespace().count(), app.texts(second).len()), (2500, 3));
}

#[gpui_kit::test]
fn a_picture_of_the_screen_is_pasted(cx: &mut TestAppContext) {
    use gpui_kit::{ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths, Image, ImageFormat};
    let (mut app, [left, right]) = App::side_by_side(cx);
    let [first, _] = app.channels;
    let paste = |app: &mut App, format, entries: &[ClipboardEntry]| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(30, 20).write_to(&mut bytes, format).unwrap();
        let of = if format == image::ImageFormat::Bmp { ImageFormat::Bmp } else { ImageFormat::Png };
        let picture = ClipboardEntry::Image(Image::from_bytes(of, bytes.into_inner()));
        let entries = entries.iter().cloned().chain([picture]).collect();
        app.cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem { entries }));
        app.press("ctrl-v");
        app.settle();
    };
    paste(&mut app, image::ImageFormat::Png, &[]);
    assert_eq!(app.field(right).1, 1);
    // As Windows gives it, which has to be changed first.
    paste(&mut app, image::ImageFormat::Bmp, &[]);
    assert_eq!(app.field(right).1, 2);
    app.press("enter");
    let sent = |s: &State| {
        let messages = s.messages(app.channels[1]);
        messages.is_some_and(|w| w.iter().any(|i| !i.is_pending() && i.message.attachments.len() == 2))
    };
    until(|| {
        app.cx.run_until_parked();
        app.core.read(sent)
    });
    // A file with its picture is one thing, and a text is not a picture.
    let file = app.dir.path().join("photo.png");
    std::fs::write(&file, "photo").unwrap();
    let file = ClipboardEntry::ExternalPaths(ExternalPaths(vec![file].into()));
    paste(&mut app, image::ImageFormat::Bmp, &[file]);
    assert_eq!(app.field(right).1, 1);
    app.press("alt-shift-left");
    paste(&mut app, image::ImageFormat::Bmp, &[ClipboardEntry::String(ClipboardString::new("words".into()))]);
    assert_eq!(app.field(left), ("words".into(), 0));
    assert_eq!(app.core.read(|s| s.shown_channel()), Some(first));
}

#[gpui_kit::test]
fn files_go_where_they_were_asked_for(cx: &mut TestAppContext) {
    let (mut app, [left, right]) = App::side_by_side(cx);
    let [first, second] = app.channels;
    let file = app.dir.path().join("notes.txt");
    std::fs::write(&file, "notes").unwrap();
    let choose = |app: &mut App| {
        let file = file.clone();
        app.cx.simulate_path_prompt_response(move |_| Some(vec![file]));
        app.settle();
    };
    // Nothing keeps the window from going on while the system asks.
    app.press("ctrl-shift-u alt-shift-left");
    choose(&mut app);
    assert_eq!((app.field(left).1, app.field(right).1), (0, 1));
    // Another conversation came there: the file waits for its own.
    app.press("alt-shift-right ctrl-shift-u");
    app.core.go(Location::Channel(first));
    app.settle();
    choose(&mut app);
    assert_eq!((app.field(left).1, app.field(right).1), (0, 0));
    // It joins the one that was put aside, wherever the conversation comes back.
    app.press("alt-shift-left");
    app.core.go(Location::Channel(second));
    app.settle();
    assert_eq!((app.field(left).1, app.field(right).1), (2, 0));
}

#[gpui_kit::test]
fn an_account_goes_with_what_was_written_for_it(cx: &mut TestAppContext) {
    let (mut app, [left, _]) = App::side_by_side(cx);
    let [first, second] = app.channels;
    app.press("s e c r e t alt-shift-left k e p t alt-shift-right");
    assert_eq!(app.core.read(|s| s.draft(second).map(str::to_owned)).as_deref(), Some("secret"));
    app._runtime.block_on(app.core.remove_instance(second.instance)).unwrap();
    app.settle();
    assert_eq!((app.pane(), app.core.read(|s| s.tabs().panes().len())), (left, 1));
    assert_eq!(app.core.read(|s| s.draft(first).map(str::to_owned)).as_deref(), Some("kept"));
    let saved = app.core.read(|s| serde_json::to_string(&s.saved)).unwrap();
    assert!(saved.contains("kept") && !saved.contains("secret"), "{saved}");
    // The keyboard is where it can be used.
    app.press("!");
    assert_eq!(app.field(left).0, "kept!");
}

#[gpui_kit::test]
fn a_draft_changes_hands_and_panes_leave_nothing(cx: &mut TestAppContext) {
    let (mut app, [left, right]) = App::side_by_side(cx);
    app.press("d r a f t");
    let mut gone = Vec::new();
    for _ in 0..100 {
        // The same conversation twice: what is written stays where it is.
        app.press("ctrl-\\");
        let copy = app.pane();
        assert_eq!((app.field(right).0.as_str(), app.field(copy).0.as_str()), ("draft", ""));
        gone.push(app.shell.read_with(app.cx, |s, _| s.pane(copy).unwrap().downgrade()));
        app.press("ctrl-shift-w");
        app.core.tabs(|t| t.focus(right));
    }
    app.settle();
    assert!(gone.iter().all(|pane| pane.upgrade().is_none()), "closed panes are still in memory");
    // Its pane closes: the draft goes to the other one that shows the conversation.
    app.press("ctrl-\\");
    let copy = app.pane();
    app.core.tabs(|t| t.close_pane(right));
    app.settle();
    assert_eq!((app.field(copy).0.as_str(), app.field(left).0.as_str()), ("draft", ""));
}

#[gpui_kit::test]
fn a_tab_is_dropped_given_up_or_put_back(cx: &mut TestAppContext) {
    let (mut app, [left, right]) = App::side_by_side(cx);
    let from = app.tab(right);
    let middle = app.middle(left);
    // Given up, then dropped on its own pane, where it is alone.
    app.drag(from, middle);
    app.press("escape");
    app.drop(middle);
    assert_eq!(app.core.read(|s| s.tabs().panes().len()), 2);
    let own = app.middle(right);
    app.drag(from, own);
    app.drop(own);
    assert_eq!(app.core.read(|s| s.tabs().panes().len()), 2);
    // Its account leaves while it is held: there is nothing to drop any more.
    app.drag(from, middle);
    app._runtime.block_on(app.core.remove_instance(app.channels[1].instance)).unwrap();
    app.settle();
    app.drop(middle);
    assert_eq!(app.core.read(|s| (s.tabs().panes().len(), s.tabs().all().count())), (1, 1));
}

#[gpui_kit::test]
fn a_tab_joins_another_pane(cx: &mut TestAppContext) {
    let (mut app, [left, right]) = App::side_by_side(cx);
    app.press("m i n e");
    let (from, middle) = (app.tab(right), app.middle(left));
    app.drag(from, middle);
    app.drop(middle);
    assert_eq!(app.core.read(|s| (s.tabs().panes().len(), s.tabs().list().len())), (1, 2));
    assert_eq!((app.pane(), app.field(left).0.as_str()), (left, "mine"), "with what was being written");
}

#[gpui_kit::test]
fn a_key_pressed_twice_searches_everything(cx: &mut TestAppContext) {
    let (mut app, [_, right]) = App::side_by_side(cx);
    let second = app.channels[1];
    app.core.tabs(|t| t.focus(right));
    let twice = |app: &mut App, held: Modifiers| {
        for held in [held, Modifiers::none(), held, Modifiers::none()] {
            app.cx.simulate_modifiers_change(held);
        }
        app.settle();
        app.cx.update(|_, cx| overlay::is_open(cx))
    };
    assert!(!twice(&mut app, Modifiers::control()), "another key");
    // Two capital letters.
    for letter in ["shift-a", "shift-b"] {
        app.cx.simulate_modifiers_change(Modifiers::shift());
        app.press(letter);
        app.cx.simulate_modifiers_change(Modifiers::none());
    }
    app.settle();
    assert!(!app.cx.update(|_, cx| overlay::is_open(cx)));
    assert!(twice(&mut app, Modifiers::shift()));
    app.press("escape");
    app.settle();
    assert!(!app.cx.update(|_, cx| overlay::is_open(cx)));

    // Another key, then a page of the settings by its name.
    app.core.update_settings(|s| s.search_key = turbocord_core::TwiceKey::Control);
    assert!(!twice(&mut app, Modifiers::shift()) && twice(&mut app, Modifiers::control()));
    crate::testing::frames(app.cx);
    app.cx.simulate_input("keyboard");
    // Around every kind, and back to all of them.
    app.press("shift-tab tab");
    app.settle();
    app.press("enter");
    app.settle();
    assert!(app.shell.read_with(app.cx, |shell, _| shell.page.is_some()));
    app.press("escape");
    app.settle();
    assert_eq!(app.core.read(|s| s.tabs().active().location.clone()), Location::Channel(second));
    app.core.update_settings(|s| s.search_key = turbocord_core::TwiceKey::Off);
    assert!(!twice(&mut app, Modifiers::control()) && !twice(&mut app, Modifiers::shift()));
}

#[gpui_kit::test]
fn a_hidden_pane_takes_no_draft(cx: &mut TestAppContext) {
    let (mut app, [left, right]) = App::side_by_side(cx);
    let [first, second] = app.channels;
    app.core.tabs(|t| t.navigate(Location::Channel(first)));
    app.settle();
    app.press("d r a f t");
    app.cx.simulate_resize(size(px(500.0), px(600.0)));
    app.settle();
    assert!(app.core.read(|s| s.view.alone));
    // Gone and back: the other pane, which is not on screen, shows the same channel.
    app.core.go(Location::Channel(second));
    app.settle();
    app.core.go(Location::Channel(first));
    app.settle();
    assert_eq!(app.field(right).0, "draft");
    app.cx.simulate_resize(size(px(1280.0), px(800.0)));
    app.settle();
    assert_eq!((app.core.read(|s| s.view.alone), app.field(left).0.as_str()), (false, ""));
}

#[gpui_kit::test]
fn a_long_text_that_did_not_leave_is_a_draft_after_quitting(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    let [channel, _] = app.channels;
    app.core.go(Location::Channel(channel));
    app.until(|s| s.messages(channel).is_some_and(|w| w.ready));
    app.settle();
    let desk = {
        let (shell, pane) = (app.shell.clone(), app.pane());
        app.cx.update(|_, cx| shell.read(cx).pane(pane).unwrap().read(cx).composer().read(cx).desk().clone())
    };
    let words = (0..2000).map(|n| format!("word{n:04} ")).collect::<String>();
    app.write(&words);
    app.press("enter");
    app.until(|_| desk.leaving(channel).is_some_and(|l| l.place > 1));
    app.press("m o r e");
    // Not `quit`, which frees the context of the window that `app` still holds.
    let cx: &mut TestAppContext = app.cx;
    cx.update(|cx| cx.shutdown());
    let draft = app.core.read(|s| s.draft(channel).map(str::to_owned)).unwrap_or_default();
    assert!(draft.ends_with("word1999\nmore"), "{draft}");
    // The one on its way too: it may well have been waiting for its turn.
    let sent = app.core.read(|s| {
        let sent = s.messages(channel).unwrap().iter().filter(|i| !i.is_pending());
        sent.map(|i| i.message.content.clone()).collect::<String>()
    });
    assert!(sent.contains("word0000"));
    let lost: Vec<_> = words.split_whitespace().filter(|w| !sent.contains(w) && !draft.contains(w)).collect();
    assert!(lost.is_empty(), "{lost:?}");
}

#[gpui_kit::test]
fn a_translation_is_only_about_the_text_it_replaced(cx: &mut TestAppContext) {
    let (mut app, [_, right]) = App::side_by_side(cx);
    let second = app.channels[1];
    app.write("sent");
    app.press("enter");
    app.until(|s| s.messages(second).is_some_and(|w| w.iter().any(|i| !i.is_pending() && i.message.content == "sent")));
    let sent =
        app.core.read(|s| s.messages(second).unwrap().iter().find(|i| i.message.content == "sent").unwrap().message.id);
    let composer = {
        let shell = app.shell.clone();
        app.cx.update(|_, cx| shell.read(cx).pane(right).unwrap().read(cx).composer().clone())
    };
    let translate = |app: &mut App| {
        app.cx.update(|window, cx| {
            let answer = Ok("hallo".into());
            composer.update(cx, |c, cx| c.translated(second, Language::ENGLISH, "bonjour".into(), answer, window, cx));
        });
    };
    let undo = |app: &mut App| app.cx.update(|window, cx| composer.update(cx, |c, cx| c.undo_translation(window, cx)));
    app.write("bonjour");
    translate(&mut app);
    assert_eq!(app.field(right).0, "hallo");
    undo(&mut app);
    assert_eq!(app.field(right).0, "bonjour");
    translate(&mut app);
    // The one of the draft must not come over a message being edited.
    app.cx.update(|window, cx| composer.update(cx, |c, cx| c.edit(second, sent, window, cx)));
    undo(&mut app);
    assert_eq!(app.field(right).0, "sent");
    // Nor the other way round.
    translate(&mut app);
    app.cx.update(|window, cx| composer.update(cx, |c, cx| c.reply(second, sent, window, cx)));
    undo(&mut app);
    assert_eq!(app.field(right).0, "hallo");
}

#[gpui_kit::test]
fn a_damaged_pack_is_offered_again(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    // The right sizes, with nothing in them.
    let folder = app.dir.path().join("translator");
    std::fs::create_dir(&folder).unwrap();
    for file in include_str!("../../../translate/packs.tsv").lines().filter(|l| l.starts_with("fr\t")) {
        let [_, _, _, _, size, hash, _] = file.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let file = std::fs::File::create(folder.join(format!("{hash}.gz"))).unwrap();
        file.set_len(size.parse().unwrap()).unwrap();
    }
    app.core.update_settings(|s| s.features.translator = true);
    app.settle();
    let translations = app.cx.update(|_, cx| translate::shared(cx).unwrap());
    let french = Language::from_code("fr").unwrap();
    let state = |app: &mut App| translations.read_with(app.cx, |t, _| t.state(french));
    assert_eq!(state(&mut app), Pack::Installed);
    let answer = translations.read_with(app.cx, |t, _| t.draft("Bonjour tout le monde".into(), Language::ENGLISH));
    let answer = futures::executor::block_on(answer.unwrap());
    assert_eq!(answer, Err(Failure::Damaged));
    translations.update(app.cx, |t, cx| t.failed(&Failure::Damaged, cx));
    assert!(matches!(state(&mut app), Pack::Begun(_)));
}

/// A picture of one colour, as a file.
fn picture(name: &str) -> Upload {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(300, 200).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let source = UploadSource::Memory(png.into_inner().into());
    Upload { filename: name.into(), description: None, voice: None, source }
}

#[gpui_kit::test]
fn the_gallery_goes_through_the_conversation(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    let [channel, elsewhere] = app.channels;
    app.core.go(Location::Channel(channel));
    app.until(|s| s.messages(channel).is_some_and(|w| w.ready));
    let send = |files: &[&str]| {
        let files = files.iter().map(|f| picture(f)).collect();
        app._runtime.block_on(app.core.send(channel, Outgoing { files, ..Outgoing::text("look") })).unwrap()
    };
    let first = send(&["one.png"]);
    send(&[]);
    let last = send(&["two.png", "SPOILER_three.png"]);
    let names = |shots: &[Shot]| shots.iter().map(|s| (s.medium.name.to_string(), s.hidden)).collect::<Vec<_>>();
    let opened = |message| {
        app.core.read(|s| {
            let (instance, item) = (s.instance(channel.instance).unwrap(), s.message(channel, message).unwrap());
            contents(instance, &item.message, &s.settings.chat).0.pictures()
        })
    };
    let by = app.core.read(|s| Rc::new(s.instance(channel.instance).unwrap().me.clone()));
    let origin = Origin { channel, message: last, by: by.clone() };
    let mut album = app.core.read(|s| Album::around(s, &origin, opened(last), 0));
    let all: Vec<_> = (0..album.len()).filter_map(|i| album.get(i).cloned()).collect();
    assert_eq!(names(&all), [("one.png".into(), false), ("two.png".into(), false), ("three.png".into(), true)]);
    assert_eq!((album.index(), album.place()), (1, (2, 3, false)));
    assert_eq!(album.current().unwrap().sent.as_ref().unwrap().author, "alice");
    // What is sent meanwhile is one step further.
    send(&["four.png"]);
    album.step(End::Newer);
    assert_eq!(album.step(End::Newer), Step::Nothing);
    app.core.read(|s| album.catch_up(s, channel));
    assert_eq!(album.step(End::Newer), Step::Done);
    assert_eq!(album.current().unwrap().medium.name, "four.png");

    // From a message that is not in memory, the server is asked on both sides.
    let away = Origin { channel: elsewhere, message: last, by };
    let album = app.core.read(|s| Album::around(s, &away, opened(last), 0));
    assert!(album.has(End::Older) && album.has(End::Newer));
    let ask = |side, from| {
        let (place, query) = app.core.read(|s| (s.guild_of(channel).unwrap(), query(s, channel, side, from)));
        let found = app._runtime.block_on(app.core.search(place, query)).unwrap();
        app.core.read(|s| page(s, channel, side, from, found))
    };
    let (older, edge) = ask(End::Older, last);
    assert_eq!((names(&older), edge), (vec![("one.png".into(), false)], Edge::End));
    let (newer, _) = ask(End::Newer, first);
    assert_eq!(newer.iter().map(|s| s.medium.name.as_ref()).collect::<Vec<_>>(), ["two.png", "three.png", "four.png"]);
}

#[gpui_kit::test]
fn a_private_picture_is_searched_after_asking_once(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    let [channel, _] = app.channels;
    // A group where nobody is yet.
    let private = app._runtime.block_on(app.core.private_channel(channel.instance, Vec::new())).unwrap();
    // An address needs no name to be looked up.
    let picture = url::Url::parse("https://1.1.1.1/a.png").unwrap();
    let search = |app: &mut App, service, place| {
        app.cx.update(|window, cx| reverse::search(service, picture.clone(), Some(place), window, cx));
        app.settle();
        app.cx.update(|_, cx| overlay::is_open(cx))
    };
    let opened = |app: &mut App, host: &str| {
        until(|| {
            app.cx.run_until_parked();
            app.cx.opened_url().is_some_and(|url| url.contains(host))
        });
    };
    assert!(!search(&mut app, Service::Yandex, channel));
    opened(&mut app, "yandex.com");
    assert!(search(&mut app, Service::TinEye, private), "it asks");
    app.cx.update(overlay::close);
    app.settle();
    assert!(app.cx.opened_url().unwrap().contains("yandex.com"), "nothing left without an answer");
    assert!(search(&mut app, Service::TinEye, private), "giving up is not agreeing");
    app.cx.update(|_, cx| interface::update(cx, |i| i.private_search_told = true));
    app.cx.update(overlay::close);
    assert!(!search(&mut app, Service::TinEye, private));
    opened(&mut app, "tineye.com");
    assert_eq!(app.cx.update(|_, cx| Service::all(cx)[0]), Service::TinEye, "the last one comes first");
}

#[gpui_kit::test]
fn only_a_public_picture_can_be_searched(cx: &mut TestAppContext) {
    let mut app = App::open(cx);
    let address = |app: &mut App, url: &str| {
        let medium = Medium::alone(url.into(), "a", "a");
        app.cx.update(|_, cx| reverse::address(&medium, cx).is_some())
    };
    assert!(address(&mut app, "https://cdn.discordapp.com/attachments/1/2/a.png?ex=3"));
    let own = app.core.read(|s| s.instance(app.channels[0].instance).unwrap().config.endpoints.cdn.to_string());
    assert!(!address(&mut app, &format!("{own}attachments/1/2/a.png")), "{own}");
    app.core.update_settings(|s| s.features.reverse_search = false);
    assert!(!address(&mut app, "https://cdn.discordapp.com/attachments/1/2/a.png?ex=3"));
}
