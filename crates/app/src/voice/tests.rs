//! The key to talk, through a real window without a screen.

use super::*;
use crate::testing;
// Not the one of GPUI, which its own attribute would find.
use core::prelude::v1::test;
use turbocord_core::Core;

/// A page that only listens, as at the root of the window.
struct Page(FocusHandle);

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        listen(div().track_focus(&self.0).size_full(), window, cx)
    }
}

/// The settings change without telling the window, which hears nothing of the core in tests.
fn set(core: &Core, cx: &mut VisualTestContext, key: Option<&str>, activation: Activation) {
    core.update_settings(|s| {
        s.voice.talk_key = key.map(str::to_owned);
        s.voice.sound.activation = activation;
    });
    cx.update(|_, cx| keys(cx).unwrap().update(cx, Keys::refresh));
}

fn open(cx: &mut TestAppContext) -> (&mut VisualTestContext, Core) {
    let cx = testing::window(cx);
    let core = cx.update(|_, cx| {
        init(cx);
        cx.core().clone()
    });
    cx.update(|window, cx| {
        let page = cx.new(|cx| Page(cx.focus_handle()));
        window.focus(&page.read(cx).0.clone(), cx);
        let stage = window.root::<testing::Stage>().flatten().expect("the page of the tests");
        stage.update(cx, |stage, cx| {
            stage.page = Some(page.into());
            cx.notify();
        });
        window.activate_window();
    });
    cx.run_until_parked();
    (cx, core)
}

fn held(cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|_, cx| keys(cx).unwrap().read(cx).is_held())
}

fn press(cx: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).unwrap();
    cx.simulate_event(KeyDownEvent { keystroke, is_held: false, prefer_character_input: false });
}

fn release(cx: &mut VisualTestContext, key: &'static str) {
    cx.simulate_event(KeyUpEvent { keystroke: Keystroke::parse(key).unwrap() });
}

const BY_KEY: Activation = Activation::PushToTalk { release: 200 };

#[gpui_kit::test]
fn the_window_hears_the_key(cx: &mut TestAppContext) {
    let (cx, core) = open(cx);
    set(&core, cx, Some("v"), Activation::Voice { threshold: None });
    press(cx, "v");
    assert!(!held(cx), "nothing waits for a key");
    release(cx, "v");

    set(&core, cx, Some("v"), BY_KEY);
    press(cx, "b");
    assert!(!held(cx));
    press(cx, "v");
    press(cx, "v");
    assert!(held(cx));
    release(cx, "b");
    assert!(held(cx));
    release(cx, "v");
    assert!(!held(cx));

    // Changed while held.
    press(cx, "v");
    set(&core, cx, Some("f8"), BY_KEY);
    assert!(!held(cx));
    press(cx, "f8");
    assert!(held(cx));
    set(&core, cx, None, BY_KEY);
    assert!(!held(cx));
}

#[gpui_kit::test]
fn a_window_that_loses_the_keyboard_closes_the_microphone(cx: &mut TestAppContext) {
    let (cx, core) = open(cx);
    for key in ["v", "mouse-back"] {
        set(&core, cx, Some(key), BY_KEY);
        if key == "v" {
            press(cx, key);
        } else {
            let button = MouseButton::Navigate(NavigationDirection::Back);
            cx.simulate_mouse_down(point(px(5.0), px(5.0)), button, Modifiers::default());
        }
        assert!(held(cx), "{key}");
        cx.deactivate_window();
        assert!(!held(cx), "{key}");
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
    }
    // Pasting, when "v" is the key: macOS never says that it is let go.
    set(&core, cx, Some("v"), BY_KEY);
    press(cx, "cmd-v");
    assert!(!held(cx));
    let control = Modifiers { control: true, ..Modifiers::default() };
    set(&core, cx, Some("control"), BY_KEY);
    cx.simulate_modifiers_change(control);
    assert!(held(cx));
    cx.simulate_modifiers_change(Modifiers::default());
    assert!(!held(cx));
}

#[gpui_kit::test]
fn nothing_is_followed_for_a_page_that_nobody_sees(cx: &mut TestAppContext) {
    let (cx, core) = open(cx);
    core.update_settings(|s| s.voice.talk_everywhere = true);
    set(&core, cx, Some("f8"), BY_KEY);
    let mut follows = |change: fn(&mut Keys, &mut Context<Keys>)| {
        cx.update(|_, cx| {
            keys(cx).unwrap().update(cx, |keys, cx| {
                change(keys, cx);
                keys.outside != Outside::Idle
            })
        })
    };
    assert!(!follows(|_, _| ()), "neither a call nor a page");
    assert!(follows(|keys, cx| keys.try_out(true, cx)));
    assert!(!follows(|keys, cx| keys.see(false, cx)), "hidden");
    assert!(follows(|keys, cx| keys.see(true, cx)));
    assert!(!follows(|keys, cx| keys.try_out(false, cx)));
}

#[gpui_kit::test]
fn any_key_can_be_chosen(cx: &mut TestAppContext) {
    let (cx, core) = open(cx);
    set(&core, cx, None, BY_KEY);
    let choose = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| keys(cx).unwrap().update(cx, |keys, cx| keys.choose(true, cx)));
    };
    let chosen = || core.read(|s| s.settings.voice.talk_key.clone());
    choose(cx);
    // A shortcut otherwise.
    press(cx, "ctrl-f9");
    assert_eq!(chosen().as_deref(), Some("f9"));
    release(cx, "f9");
    assert!(!held(cx), "choosing says nothing");

    choose(cx);
    press(cx, "escape");
    press(cx, "a");
    assert_eq!(chosen().as_deref(), Some("f9"), "given up");

    // A modifier alone is one once let go.
    choose(cx);
    cx.simulate_modifiers_change(Modifiers { shift: true, ..Modifiers::default() });
    assert_eq!(chosen().as_deref(), Some("f9"));
    cx.simulate_modifiers_change(Modifiers::default());
    assert_eq!(chosen().as_deref(), Some("shift"));

    choose(cx);
    let at = point(px(5.0), px(5.0));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    assert_eq!(chosen().as_deref(), Some("shift"), "the left button stays free");
    cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::default());
    assert_eq!(chosen().as_deref(), Some("mouse-middle"));

    // Looking elsewhere gives up too.
    choose(cx);
    cx.deactivate_window();
    cx.run_until_parked();
    assert!(!cx.update(|_, cx| keys(cx).unwrap().read(cx).is_choosing()));
}
