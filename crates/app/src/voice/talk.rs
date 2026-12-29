//! The key held to talk: what it is, and when it counts as held. Nothing here knows of a window or
//! of a system.

use crate::i18n::{Lang, sound as t};
use gpui_kit::{Modifiers, MouseButton, NavigationDirection};
use std::fmt;

/// A key or a button of the mouse, whatever else is held with it.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum TalkKey {
    /// As GPUI names it, in lower case.
    Key(String),
    Modifier(Modifier),
    /// Neither the left button nor the right one: nothing could be done without talking.
    Mouse(Button),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Modifier {
    Control,
    Alt,
    Shift,
    /// Windows, Command or Super.
    Platform,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Button {
    Middle,
    Back,
    Forward,
}

/// As written in the settings.
const NAMED: [(&str, TalkKey); 7] = [
    ("control", TalkKey::Modifier(Modifier::Control)),
    ("alt", TalkKey::Modifier(Modifier::Alt)),
    ("shift", TalkKey::Modifier(Modifier::Shift)),
    ("platform", TalkKey::Modifier(Modifier::Platform)),
    ("mouse-middle", TalkKey::Mouse(Button::Middle)),
    ("mouse-back", TalkKey::Mouse(Button::Back)),
    ("mouse-forward", TalkKey::Mouse(Button::Forward)),
];

impl fmt::Display for TalkKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key(name) => f.write_str(name),
            _ => f.write_str(NAMED.iter().find(|(_, key)| key == self).map_or("", |(name, _)| name)),
        }
    }
}

impl TalkKey {
    /// `None` for what cannot be a key: the file of the settings can hold anything.
    pub fn parse(text: &str) -> Option<Self> {
        if let Some((_, key)) = NAMED.iter().find(|(name, _)| *name == text) {
            return Some(key.clone());
        }
        let name = text.to_lowercase();
        let sound = (1..=32).contains(&name.len()) && !name.chars().any(|c| c.is_whitespace() || c.is_control());
        // Alone, the system never tells of it like of the others.
        (sound && name != "function").then_some(Self::Key(name))
    }

    pub fn of_button(button: MouseButton) -> Option<Self> {
        Some(Self::Mouse(match button {
            MouseButton::Left | MouseButton::Right => return None,
            MouseButton::Middle => Button::Middle,
            MouseButton::Navigate(NavigationDirection::Back) => Button::Back,
            MouseButton::Navigate(NavigationDirection::Forward) => Button::Forward,
        }))
    }

    /// Whether pressing it in a text field writes something.
    pub fn writes(&self) -> bool {
        matches!(self, Self::Key(name) if name.chars().count() == 1 || name == "space")
    }

    /// What is printed on it.
    pub fn label(&self, lang: Lang) -> String {
        match self {
            Self::Key(name) => match name.as_str() {
                "space" => t::SPACE.get(lang).into(),
                "home" => t::HOME.get(lang).into(),
                "end" => t::END.get(lang).into(),
                "insert" => t::INSERT.get(lang).into(),
                "menu" => t::MENU.get(lang).into(),
                "escape" => crate::settings::key_name("esc", lang),
                name => crate::settings::key_name(name, lang).replace('_', " "),
            },
            Self::Modifier(Modifier::Control) => crate::settings::key_name("control", lang),
            Self::Modifier(Modifier::Alt) => crate::settings::key_name("alt", lang),
            Self::Modifier(Modifier::Shift) => crate::settings::key_name("shift", lang),
            Self::Modifier(Modifier::Platform) if cfg!(target_os = "macos") => "⌘".into(),
            Self::Modifier(Modifier::Platform) if cfg!(windows) => "Windows".into(),
            Self::Modifier(Modifier::Platform) => "Super".into(),
            Self::Mouse(Button::Middle) => t::MOUSE_MIDDLE.get(lang).into(),
            Self::Mouse(Button::Back) => t::MOUSE_BACK.get(lang).into(),
            Self::Mouse(Button::Forward) => t::MOUSE_FORWARD.get(lang).into(),
        }
    }
}

impl Modifier {
    fn is_held(self, among: Modifiers) -> bool {
        match self {
            Self::Control => among.control,
            Self::Alt => among.alt,
            Self::Shift => among.shift,
            Self::Platform => among.platform,
        }
    }
}

/// Whether the key is held, from what the window and the system say. In doubt, it is not: a
/// microphone that closes too early is heard at once, one that stays open is not.
#[derive(Default)]
pub struct Talk {
    /// `None` when the microphone does not wait for a key.
    key: Option<TalkKey>,
    /// Held in the window.
    here: bool,
    /// Held wherever the keyboard is, as the system says.
    everywhere: bool,
    /// Shift and the others changed since: letting the key go may give it another name.
    renamed: bool,
}

impl Talk {
    pub fn key(&self) -> Option<&TalkKey> {
        self.key.as_ref()
    }

    /// Another key, or none any more: whatever was held is let go.
    pub fn choose(&mut self, key: Option<TalkKey>) {
        if self.key != key {
            *self = Self { key, ..Self::default() };
        }
    }

    pub fn is_held(&self) -> bool {
        self.here || self.everywhere
    }

    /// Again and again while it is held, on most systems.
    pub fn down(&mut self, key: &TalkKey) {
        if self.key.as_ref() == Some(key) {
            self.here = true;
            self.renamed = false;
        }
    }

    pub fn up(&mut self, key: &TalkKey) {
        // "1" pressed, then Shift, then let go: it comes up as "!".
        let renamed = self.renamed && matches!((&self.key, key), (Some(TalkKey::Key(_)), TalkKey::Key(_)));
        if renamed || self.key.as_ref() == Some(key) {
            self.here = false;
        }
    }

    pub fn modifiers(&mut self, now: Modifiers) {
        match &self.key {
            Some(TalkKey::Modifier(modifier)) => self.here = modifier.is_held(now),
            // macOS never says that a key is let go while Command is held.
            Some(TalkKey::Key(_)) if now.platform => self.here = false,
            _ => self.renamed = true,
        }
    }

    /// The window lost the keyboard, or is gone: it will not hear about the key any more.
    pub fn leave(&mut self) {
        self.here = false;
    }

    /// What the system says of the key itself.
    pub fn read(&mut self, held: bool) {
        self.everywhere = held;
        if !held {
            self.here = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> TalkKey {
        TalkKey::parse(name).unwrap()
    }

    fn waiting_for(name: &str) -> Talk {
        let mut talk = Talk::default();
        talk.choose(Some(key(name)));
        talk
    }

    #[test]
    fn a_key_held_is_repeated_and_let_go_once() {
        let mut talk = waiting_for("v");
        assert!(!talk.is_held());
        for _ in 0..50 {
            talk.down(&key("v"));
            assert!(talk.is_held());
        }
        talk.up(&key("v"));
        assert!(!talk.is_held());
        // Some systems tell it twice.
        talk.up(&key("v"));
        assert!(!talk.is_held());
    }

    #[test]
    fn another_key_changes_nothing() {
        let mut talk = waiting_for("v");
        talk.down(&key("b"));
        assert!(!talk.is_held());
        talk.down(&key("v"));
        talk.down(&key("b"));
        talk.up(&key("b"));
        assert!(talk.is_held(), "the other one was let go");
        talk.up(&key("v"));
        assert!(!talk.is_held());
        for button in ["mouse-back", "mouse-middle"] {
            talk.down(&key(button));
            assert!(!talk.is_held());
        }
    }

    #[test]
    fn losing_the_keyboard_lets_go() {
        for name in ["v", "shift", "mouse-back"] {
            let mut talk = waiting_for(name);
            talk.down(&key(name));
            assert!(talk.is_held());
            talk.leave();
            assert!(!talk.is_held(), "{name}");
        }
    }

    #[test]
    fn a_key_changed_while_held_lets_go() {
        let mut talk = waiting_for("v");
        talk.down(&key("v"));
        talk.read(true);
        // The same settings, saved again.
        talk.choose(Some(key("v")));
        assert!(talk.is_held());
        talk.choose(Some(key("b")));
        assert!(!talk.is_held());
        // It is let go, but the former one.
        talk.up(&key("v"));
        talk.down(&key("b"));
        assert!(talk.is_held());
        talk.choose(None);
        assert!(!talk.is_held());
        talk.down(&key("b"));
        assert!(!talk.is_held(), "nothing waits for a key any more");
    }

    #[test]
    fn a_key_that_comes_up_under_another_name_is_let_go() {
        let mut talk = waiting_for("1");
        let shift = Modifiers { shift: true, ..Modifiers::default() };
        talk.down(&key("1"));
        talk.modifiers(shift);
        assert!(talk.is_held());
        talk.up(&key("!"));
        assert!(!talk.is_held());
        // A button of the mouse has one name.
        talk.choose(Some(key("mouse-back")));
        talk.down(&key("mouse-back"));
        talk.modifiers(shift);
        talk.up(&key("a"));
        assert!(talk.is_held());
    }

    #[test]
    fn a_key_whose_end_may_never_be_told_is_let_go() {
        let command = Modifiers { platform: true, ..Modifiers::default() };
        let mut talk = waiting_for("v");
        talk.down(&key("v"));
        talk.modifiers(command);
        assert!(!talk.is_held());
        // Held all along: it is repeated.
        talk.modifiers(Modifiers::default());
        talk.down(&key("v"));
        assert!(talk.is_held());
        for name in ["platform", "mouse-back"] {
            let mut talk = waiting_for(name);
            talk.modifiers(command);
            talk.down(&key(name));
            talk.modifiers(command);
            assert!(talk.is_held(), "{name}");
        }
    }

    #[test]
    fn a_modifier_is_a_key_like_another() {
        let mut talk = waiting_for("control");
        let with = |control, shift| Modifiers { control, shift, ..Modifiers::default() };
        talk.modifiers(with(false, true));
        assert!(!talk.is_held());
        talk.modifiers(with(true, true));
        talk.modifiers(with(true, false));
        talk.up(&key("a"));
        assert!(talk.is_held());
        talk.modifiers(with(false, false));
        assert!(!talk.is_held());
    }

    #[test]
    fn the_system_goes_on_when_the_window_does_not() {
        let mut talk = waiting_for("v");
        talk.down(&key("v"));
        talk.read(true);
        talk.leave();
        assert!(talk.is_held(), "still held, over another window");
        talk.read(false);
        assert!(!talk.is_held());
        // The window missed the end of it; the system did not.
        talk.down(&key("v"));
        talk.read(false);
        assert!(!talk.is_held());
    }

    #[test]
    fn keys_are_written_in_the_settings() {
        for (text, _) in &NAMED {
            assert_eq!(key(text).to_string(), *text);
        }
        for text in ["v", "é", "f13", "space", "scroll_lock", "!"] {
            assert_eq!(key(text), TalkKey::Key(text.into()));
            assert_eq!(key(text).to_string(), text);
        }
        assert_eq!(key("V"), key("v"));
        for text in ["", " ", "a b", "\n", "function", &"x".repeat(33)] {
            assert_eq!(TalkKey::parse(text), None, "{text:?}");
        }
        for button in [MouseButton::Left, MouseButton::Right] {
            assert_eq!(TalkKey::of_button(button), None);
        }
    }

    #[test]
    fn every_key_has_a_name_to_show() {
        for lang in [Lang::English, Lang::French] {
            for (text, _) in &NAMED {
                assert!(!key(text).label(lang).is_empty());
            }
        }
        assert_eq!(key("v").label(Lang::English), "V");
        assert_eq!(key("space").label(Lang::French), "Espace");
        assert_eq!(key("scroll_lock").label(Lang::English), "SCROLL LOCK");
        assert!(key("v").writes() && key("space").writes() && !key("f8").writes() && !key("shift").writes());
    }
}
