//! Windows tells the state of one key, without any hook. It says nothing while a program with more
//! rights than ours is in front.
#![allow(unsafe_code)]

use super::{super::talk::*, Trouble};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

pub struct Reader(i32);

impl Reader {
    pub fn new(key: &TalkKey) -> Result<Self, Trouble> {
        code(key).map(|code| Self(code.into())).ok_or(Trouble::UnknownKey)
    }

    pub fn is_held(&mut self) -> Option<bool> {
        // SAFETY: takes a number and gives one. The highest bit is the state now.
        Some(unsafe { GetAsyncKeyState(self.0) } < 0)
    }
}

/// The virtual key behind a name of GPUI.
fn code(key: &TalkKey) -> Option<u16> {
    let name = match key {
        TalkKey::Modifier(Modifier::Control) => return Some(VK_CONTROL),
        TalkKey::Modifier(Modifier::Alt) => return Some(VK_MENU),
        TalkKey::Modifier(Modifier::Shift) => return Some(VK_SHIFT),
        // There is none for both sides.
        TalkKey::Modifier(Modifier::Platform) => return Some(VK_LWIN),
        TalkKey::Mouse(Button::Middle) => return Some(VK_MBUTTON),
        TalkKey::Mouse(Button::Back) => return Some(VK_XBUTTON1),
        TalkKey::Mouse(Button::Forward) => return Some(VK_XBUTTON2),
        TalkKey::Key(name) => name.as_str(),
    };
    let mut units = name.encode_utf16();
    if let (Some(unit), None) = (units.next(), units.next()) {
        // SAFETY: takes a character and gives a number, -1 when the layout does not hold it.
        let found = unsafe { VkKeyScanW(unit) };
        return (found != -1).then_some(found as u16 & 0xff);
    }
    if let Some(number @ 1..=24) = name.strip_prefix('f').and_then(|number| number.parse::<u16>().ok()) {
        return Some(VK_F1 + number - 1);
    }
    Some(match name {
        "space" => VK_SPACE,
        "backspace" => VK_BACK,
        "tab" => VK_TAB,
        "enter" => VK_RETURN,
        "escape" => VK_ESCAPE,
        "home" => VK_HOME,
        "end" => VK_END,
        "left" => VK_LEFT,
        "up" => VK_UP,
        "right" => VK_RIGHT,
        "down" => VK_DOWN,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        "insert" => VK_INSERT,
        "delete" => VK_DELETE,
        "menu" => VK_APPS,
        "back" => VK_BROWSER_BACK,
        "forward" => VK_BROWSER_FORWARD,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_a_code() {
        let of = |name: &str| code(&TalkKey::parse(name).unwrap());
        assert_eq!(of("f13"), Some(VK_F13));
        assert_eq!(of("enter"), Some(VK_RETURN));
        assert_eq!(of("mouse-back"), Some(VK_XBUTTON1));
        assert!(of("a").is_some_and(|code| code != 0));
        assert_eq!(of("nothing"), None);
    }
}
