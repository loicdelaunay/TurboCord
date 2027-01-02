//! What a call needs around the window: the key held to talk, and a computer that stays awake.
//!
//! Neither knows of the channels. The core holds the call; this follows [`Change::Call`] and the
//! settings, and does nothing at all when there is neither a call nor a key to choose.

mod awake;
#[cfg(all(test, target_os = "linux"))]
mod bus_tests;
pub mod everywhere;
pub mod talk;
#[cfg(test)]
mod tests;

use crate::{
    bridge::Batch,
    i18n::{Translate, sound as t},
    shared::AppExt,
};
use awake::Awake;
use everywhere::{Told, Trouble, Watcher};
use futures::StreamExt;
use gpui_kit::{prelude::*, *};
use talk::{Modifier, Talk, TalkKey};
use turbocord_core::{Change, TwiceKey, audio::Activation};

/// The key to talk, for the whole application.
pub struct Keys {
    talk: Talk,
    /// As last said to the core.
    told: bool,
    /// The next key pressed becomes the one to talk.
    choosing: bool,
    /// How many pages of the settings are open, where the key can be tried: a new one opens before
    /// the former one goes.
    tried: usize,
    /// The window is on screen, and these pages with it.
    seen: bool,
    /// What the system follows for us, and which key.
    watcher: Option<(TalkKey, Watcher, Task<()>)>,
    pub outside: Outside,
}

/// The key to talk while another program is in front.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Outside {
    /// Not wanted now.
    #[default]
    Idle,
    /// Asked of the system.
    Asking,
    /// With the name of the key, when the desktop chose another one.
    Following(Option<String>),
    Failed(Trouble),
}

struct Voice {
    keys: Entity<Keys>,
    awake: Option<Awake>,
}

impl Global for Voice {}

/// Absent in the tests that do not need it.
pub fn keys(cx: &App) -> Option<Entity<Keys>> {
    cx.try_global::<Voice>().map(|voice| voice.keys.clone())
}

pub fn init(cx: &mut App) {
    let keys = cx.new(|_| Keys {
        talk: Talk::default(),
        told: false,
        choosing: false,
        tried: 0,
        seen: true,
        watcher: None,
        outside: Outside::Idle,
    });
    keys.update(cx, Keys::refresh);
    cx.set_global(Voice { keys: keys.clone(), awake: None });
    let hub = cx.hub();
    let following = keys.clone();
    cx.subscribe(&hub, move |_, batch: &Batch, cx| {
        if batch.has(Change::Call) {
            crate::calls::video::follow_call(cx);
            stay_awake(cx);
        }
        if batch.has(Change::Call) || batch.has(Change::Settings) {
            following.update(cx, Keys::refresh);
        }
    })
    .detach();
    // Before the shortcuts: a key that also is one still talks.
    let pressed = keys.clone();
    cx.intercept_keystrokes(move |event, _, cx| {
        if pressed.update(cx, |keys, cx| keys.key_down(&event.keystroke, cx)) {
            cx.stop_propagation();
        }
    })
    .detach();
    let left = keys.clone();
    cx.on_window_closed(move |cx, _| left.update(cx, Keys::leave)).detach();
    cx.on_system_sleep(move |cx| {
        keys.update(cx, Keys::leave);
        crate::calls::video::asleep(cx);
    })
    .detach();
}

fn stay_awake(cx: &mut App) {
    let calling = cx.core().read(|s| s.call.is_some());
    if calling != cx.global::<Voice>().awake.is_some() {
        let awake = calling.then(|| Awake::keep(cx.t(t::AWAKE).to_string(), cx.core().runtime()));
        cx.global_mut::<Voice>().awake = awake;
    }
}

/// Has the root of the window hear the keys and the buttons before anything else.
pub fn listen(root: Div, window: &mut Window, cx: &mut App) -> Div {
    let Some(keys) = keys(cx) else { return root };
    let (leaving, seen) = (keys.clone(), keys.clone());
    window.use_keyed_state("talk-key", cx, |window, cx: &mut Context<Subscription>| {
        // The former window may have been closed while hidden.
        let visible = window.is_visible();
        seen.update(cx, |keys, _| keys.seen = visible);
        let activation = cx.observe_window_activation(window, move |_, window, cx| {
            leaving.update(cx, if window.is_window_active() { Keys::back } else { Keys::leave });
        });
        let visibility = cx.observe_window_visibility(window, move |_, visibility, _, cx| {
            seen.update(cx, |keys, cx| keys.see(visibility.is_visible(), cx));
        });
        Subscription::join(activation, visibility)
    });
    let (up, modifiers) = (keys.clone(), keys.clone());
    // Wherever the pointer is: a button can be let go out of the window.
    let buttons = move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
        let (down, up) = (keys.clone(), keys);
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
            // The same button would also go back to the former channel.
            if phase == DispatchPhase::Capture && down.update(cx, |keys, cx| keys.button(event.button, true, cx)) {
                cx.stop_propagation();
            }
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && up.update(cx, |keys, cx| keys.button(event.button, false, cx)) {
                cx.stop_propagation();
            }
        });
    };
    root.capture_key_up(move |event, _, cx| up.update(cx, |keys, cx| keys.key_up(&event.keystroke, cx)))
        .on_modifiers_changed(move |event, _, cx| {
            modifiers.update(cx, |keys, cx| keys.modifiers(event.modifiers, cx));
        })
        .child(canvas(|_, _, _| (), buttons).absolute().size_0())
}

impl Keys {
    pub fn is_held(&self) -> bool {
        self.talk.is_held()
    }

    /// A key is to be held.
    #[cfg(test)]
    pub fn waits(&self) -> bool {
        self.talk.key().is_some()
    }

    /// Whether this key is the one held to talk, which is pressed all the time.
    pub fn takes(&self, key: TwiceKey) -> bool {
        let modifier = match key {
            TwiceKey::Shift => Modifier::Shift,
            TwiceKey::Control => Modifier::Control,
            TwiceKey::Alt => Modifier::Alt,
            TwiceKey::Off => return false,
        };
        self.talk.key() == Some(&TalkKey::Modifier(modifier))
    }

    pub fn is_choosing(&self) -> bool {
        self.choosing
    }

    /// Waits for the next key, or gives up.
    pub fn choose(&mut self, choosing: bool, cx: &mut Context<Self>) {
        if self.choosing != choosing {
            self.choosing = choosing;
            self.talk.leave();
            self.refresh(cx);
            cx.notify();
        }
    }

    /// The page that shows the key opens or closes.
    pub fn try_out(&mut self, tried: bool, cx: &mut Context<Self>) {
        self.tried = if tried { self.tried + 1 } else { self.tried.saturating_sub(1) };
        if self.tried == 0 {
            self.choosing = false;
        }
        self.refresh(cx);
    }

    /// The window appears, or is hidden: nobody tries the key there.
    fn see(&mut self, seen: bool, cx: &mut Context<Self>) {
        self.seen = seen;
        self.refresh(cx);
    }

    /// Follows the settings and the call.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let (key, outside, listening) = cx.core().read(|s| {
            let voice = &s.settings.voice;
            let held = matches!(voice.sound.activation, Activation::PushToTalk { .. });
            let key = voice.talk_key.as_deref().filter(|_| held).and_then(TalkKey::parse);
            // Muted, there is nothing to follow.
            let listening = s.call.is_some() && !s.saved.muted && !s.saved.deafened;
            (key, voice.talk_everywhere, listening)
        });
        // While another one is being chosen, pressing the former one says nothing.
        self.talk.choose(key.clone().filter(|_| !self.choosing));
        let wanted = key.filter(|_| outside && !self.choosing && (listening || (self.tried > 0 && self.seen)));
        if self.watcher.as_ref().map(|(key, ..)| key) != wanted.as_ref() {
            self.watch(wanted, cx);
        }
        self.tell(cx);
    }

    fn watch(&mut self, key: Option<TalkKey>, cx: &mut Context<Self>) {
        self.watcher = None;
        self.talk.read(false);
        self.outside = if key.is_some() { Outside::Asking } else { Outside::Idle };
        if let Some(key) = key {
            let about = cx.t(t::PUSH_TO_TALK).to_string();
            let (watcher, mut told) = everywhere::watch(key.clone(), about, cx.core().runtime());
            let hearing = cx.spawn(async move |this, cx| {
                while let Some(told) = told.next().await {
                    if this.update(cx, |this, cx| this.heard(told, cx)).is_err() {
                        return;
                    }
                }
            });
            self.watcher = Some((key, watcher, hearing));
        }
        cx.notify();
    }

    fn heard(&mut self, told: Told, cx: &mut Context<Self>) {
        match told {
            Told::Held(held) => self.talk.read(held),
            Told::Following(name) => self.outside = Outside::Following(name),
            Told::Failed(trouble) => {
                self.talk.read(false);
                self.outside = Outside::Failed(trouble);
            }
        }
        self.tell(cx);
        cx.notify();
    }

    /// The core opens the microphone, or closes it after the delay of the settings.
    fn tell(&mut self, cx: &mut Context<Self>) {
        let held = self.talk.is_held();
        if std::mem::replace(&mut self.told, held) != held {
            cx.core().push_to_talk(held);
            cx.notify();
        }
    }

    /// The window lost the keyboard, or is gone: nothing would say that the key is let go.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.talk.leave();
        self.choose(false, cx);
        self.tell(cx);
    }

    /// The window is in front again, perhaps after the settings of the system.
    fn back(&mut self, cx: &mut Context<Self>) {
        if self.outside == Outside::Failed(Trouble::Permission) {
            self.watcher = None;
            self.refresh(cx);
        }
    }

    /// Returns whether nobody else must hear of it.
    fn key_down(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self.choosing {
            // A modifier alone is announced under its name, once let go.
            match TalkKey::parse(&key.key) {
                Some(TalkKey::Key(name)) if name == "escape" => self.choose(false, cx),
                Some(key) => self.chosen(&key, cx),
                None => {}
            }
            return true;
        }
        // With Command, macOS would never say that it is let go.
        if self.talk.key().is_some()
            && !key.modifiers.platform
            && let Some(key @ TalkKey::Key(_)) = TalkKey::parse(&key.key)
        {
            self.talk.down(&key);
            self.tell(cx);
        }
        false
    }

    fn key_up(&mut self, key: &Keystroke, cx: &mut Context<Self>) {
        if self.talk.is_held()
            && let Some(key) = TalkKey::parse(&key.key)
        {
            self.talk.up(&key);
            self.tell(cx);
        }
    }

    fn modifiers(&mut self, now: Modifiers, cx: &mut Context<Self>) {
        self.talk.modifiers(now);
        self.tell(cx);
    }

    fn button(&mut self, button: MouseButton, down: bool, cx: &mut Context<Self>) -> bool {
        let Some(key) = TalkKey::of_button(button) else { return false };
        if self.choosing {
            if down {
                self.chosen(&key, cx);
            }
            return true;
        }
        if self.talk.key() != Some(&key) {
            return false;
        }
        if down {
            self.talk.down(&key)
        } else {
            self.talk.up(&key)
        }
        self.tell(cx);
        true
    }

    fn chosen(&mut self, key: &TalkKey, cx: &mut Context<Self>) {
        let name = key.to_string();
        cx.core().update_settings(|s| s.voice.talk_key = Some(name));
        self.choose(false, cx);
    }
}
