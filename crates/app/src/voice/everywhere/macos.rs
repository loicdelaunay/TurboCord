//! macOS tells the state of one key. Since 10.15 it wants the user to allow it first, in "Input
//! Monitoring", and says that nothing is held until then.

use super::{super::talk::*, Trouble};
use objc2_core_graphics::{
    CGEvent, CGEventSource, CGEventSourceStateID, CGMouseButton, CGPreflightListenEventAccess,
    CGRequestListenEventAccess,
};

pub enum Reader {
    /// The places of the keyboard: there are two Shift.
    Keys(Vec<u16>),
    Button(CGMouseButton),
}

const NOW: CGEventSourceStateID = CGEventSourceStateID::CombinedSessionState;

/// Shows the question of the system, once: afterwards only its settings can change the answer.
pub fn ask_permission() {
    if !CGPreflightListenEventAccess() {
        CGRequestListenEventAccess();
    }
}

impl Reader {
    pub fn new(key: &TalkKey) -> Result<Self, Trouble> {
        if !CGPreflightListenEventAccess() {
            return Err(Trouble::Permission);
        }
        let places = match key {
            TalkKey::Mouse(button) => {
                return Ok(Self::Button(CGMouseButton(match button {
                    Button::Middle => 2,
                    Button::Back => 3,
                    Button::Forward => 4,
                })));
            }
            TalkKey::Modifier(Modifier::Control) => vec![0x3b, 0x3e],
            TalkKey::Modifier(Modifier::Alt) => vec![0x3a, 0x3d],
            TalkKey::Modifier(Modifier::Shift) => vec![0x38, 0x3c],
            TalkKey::Modifier(Modifier::Platform) => vec![0x37, 0x36],
            TalkKey::Key(name) => {
                named(name).map_or_else(|| (0..128).filter(|p| types(*p, name)).collect(), |p| vec![p])
            }
        };
        if places.is_empty() { Err(Trouble::UnknownKey) } else { Ok(Self::Keys(places)) }
    }

    pub fn is_held(&mut self) -> Option<bool> {
        Some(match self {
            Self::Keys(places) => places.iter().any(|place| CGEventSource::key_state(NOW, *place)),
            Self::Button(button) => CGEventSource::button_state(NOW, *button),
        })
    }
}

/// Whether this place writes that character in the layout in use. The event is made, never sent.
fn types(place: u16, name: &str) -> bool {
    let Some(event) = CGEvent::new_keyboard_event(None, place, true) else { return false };
    let (mut length, mut text) = (0, [0u16; 4]);
    #[allow(unsafe_code)]
    // SAFETY: both pointers are to locals, and the size given is that of the second one.
    unsafe {
        CGEvent::keyboard_get_unicode_string(Some(&event), text.len() as _, &raw mut length, text.as_mut_ptr());
    }
    let length = usize::try_from(length).unwrap_or(0).min(text.len());
    String::from_utf16_lossy(&text[..length]).to_lowercase() == name
}

/// Keys that are at the same place on every keyboard of Apple.
fn named(name: &str) -> Option<u16> {
    Some(match name {
        "space" => 0x31,
        "backspace" => 0x33,
        "tab" => 0x30,
        "enter" => 0x24,
        "escape" => 0x35,
        "home" => 0x73,
        "end" => 0x77,
        "left" => 0x7b,
        "right" => 0x7c,
        "down" => 0x7d,
        "up" => 0x7e,
        "pageup" => 0x74,
        "pagedown" => 0x79,
        "insert" => 0x72,
        "delete" => 0x75,
        "f1" => 0x7a,
        "f2" => 0x78,
        "f3" => 0x63,
        "f4" => 0x76,
        "f5" => 0x60,
        "f6" => 0x61,
        "f7" => 0x62,
        "f8" => 0x64,
        "f9" => 0x65,
        "f10" => 0x6d,
        "f11" => 0x67,
        "f12" => 0x6f,
        "f13" => 0x69,
        "f14" => 0x6b,
        "f15" => 0x71,
        "f16" => 0x6a,
        "f17" => 0x40,
        "f18" => 0x4f,
        "f19" => 0x50,
        "f20" => 0x5a,
        _ => return None,
    })
}
