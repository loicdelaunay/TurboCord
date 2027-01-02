//! A key pressed twice in a row opens the search: Shift, unless told otherwise. Nothing else may be
//! pressed meanwhile, so that capital letters never do.

use crate::{overlay, shared::AppExt, voice};
use gpui_kit::*;
use std::time::{Duration, Instant};
use turbocord_core::TwiceKey;

/// How long the key may be held, and how soon it has to come again.
const HELD: Duration = Duration::from_millis(300);
const AGAIN: Duration = Duration::from_millis(400);

#[derive(Default)]
struct Twice {
    /// Since when the key is held, alone.
    down: Option<Instant>,
    /// When it was let go for the first time.
    once: Option<Instant>,
}

impl Global for Twice {}

fn only(key: TwiceKey) -> Option<Modifiers> {
    match key {
        TwiceKey::Shift => Some(Modifiers::shift()),
        TwiceKey::Control => Some(Modifiers::control()),
        TwiceKey::Alt => Some(Modifiers::alt()),
        TwiceKey::Off => None,
    }
}

impl Twice {
    /// Returns whether it is the second time.
    fn change(&mut self, held: Modifiers, key: Modifiers, now: Instant) -> bool {
        if held == key {
            self.once = self.once.filter(|once| now.duration_since(*once) < AGAIN);
            self.down = Some(now);
            return false;
        }
        let short = self.down.take().is_some_and(|down| now.duration_since(down) < HELD);
        if held != Modifiers::none() || !short {
            self.once = None;
            return false;
        }
        match self.once.take() {
            Some(_) => true,
            None => {
                self.once = Some(now);
                false
            }
        }
    }

    fn forget(&mut self) {
        *self = Self::default();
    }
}

/// Anything else that is pressed starts again from nothing. Once, for the whole application.
pub fn init(cx: &mut App) {
    cx.set_global(Twice::default());
    cx.intercept_keystrokes(|event, _, cx| {
        // GPUI also tells a modifier that was pressed alone as a key, once it is let go.
        if !["shift", "control", "alt"].contains(&event.keystroke.key.as_str()) {
            cx.default_global::<Twice>().forget();
        }
    })
    .detach();
}

/// Listens on the window.
pub fn listen(root: Div) -> Div {
    root.capture_any_mouse_down(|_, _, cx| cx.default_global::<Twice>().forget()).on_modifiers_changed(
        |event, window, cx| {
            let chosen = cx.core().read(|s| s.settings.search_key);
            let Some(key) = only(chosen) else { return };
            let now = cx.background_executor().now();
            let twice = cx.default_global::<Twice>().change(event.modifiers, key, now);
            // The page that chooses the key held to talk wants it for itself, and a key that is held to
            // talk is not for searching.
            let taken = voice::keys(cx).is_some_and(|keys| keys.read(cx).is_choosing() || keys.read(cx).takes(chosen));
            if twice && !taken && !overlay::is_open(cx) {
                super::open(window, cx);
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{AGAIN, HELD, Twice};
    use gpui_kit::Modifiers;
    use std::time::{Duration, Instant};

    #[test]
    fn only_two_short_presses_count() {
        let (shift, none) = (Modifiers::shift(), Modifiers::none());
        let start = Instant::now();
        let mut twice = Twice::default();
        // When each change comes, in milliseconds.
        let press = |twice: &mut Twice, changes: &[(u64, Modifiers)]| {
            changes.iter().fold(false, |_, (at, held)| twice.change(*held, shift, start + Duration::from_millis(*at)))
        };
        assert!(press(&mut twice, &[(0, shift), (80, none), (200, shift), (280, none)]));
        assert!(!press(&mut twice, &[(400, shift), (480, none)]), "a third one starts again");
        twice.forget();
        let slow = 80 + AGAIN.as_millis() as u64;
        assert!(!press(&mut twice, &[(0, shift), (80, none), (slow, shift), (slow + 50, none)]), "too late");
        twice.forget();
        let long = HELD.as_millis() as u64;
        assert!(!press(&mut twice, &[(0, shift), (long, none), (long + 50, shift), (long + 90, none)]), "held");
        twice.forget();
        let both = Modifiers { control: true, ..shift };
        assert!(!press(&mut twice, &[(0, shift), (50, both), (90, none), (150, shift), (200, none)]), "a shortcut");
        twice.forget();
        // A capital letter in between.
        assert!(!press(&mut twice, &[(0, shift), (80, none), (150, shift)]));
        twice.forget();
        assert!(!press(&mut twice, &[(200, none)]));
    }
}
