//! X11 answers with the state of all the keys at once. Only the bits of the chosen one are looked
//! at, and the answer is dropped on the spot.

use super::{super::talk::*, Trouble};
use x11rb::{
    connection::Connection,
    protocol::{
        xinput::{self, ConnectionExt as _},
        xproto::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

pub struct Reader {
    display: RustConnection,
    root: u32,
    what: What,
}

enum What {
    /// The places of the keyboard that bear that name: Enter is there twice.
    Keys(Vec<u8>),
    /// Of the pointer, with the device it belongs to.
    Button { pointer: u16, number: usize },
}

impl Reader {
    pub fn new(key: &TalkKey) -> Result<Self, Trouble> {
        Self::on(None, key)
    }

    /// `None` is the display of the session.
    fn on(display: Option<&str>, key: &TalkKey) -> Result<Self, Trouble> {
        let connect = || -> Result<_, Box<dyn std::error::Error>> {
            let (display, screen) = x11rb::connect(display)?;
            let root = display.setup().roots[screen].root;
            let what = match key {
                TalkKey::Mouse(button) => {
                    display.xinput_xi_query_version(2, 0)?.reply()?;
                    let pointers = display.xinput_xi_query_device(xinput::Device::ALL_MASTER)?.reply()?.infos;
                    let pointer = pointers.iter().find(|device| device.type_ == xinput::DeviceType::MASTER_POINTER);
                    let pointer = pointer.ok_or("no pointer")?.deviceid;
                    let number = match button {
                        Button::Middle => 2,
                        // 4 to 7 are the wheel.
                        Button::Back => 8,
                        Button::Forward => 9,
                    };
                    What::Button { pointer, number }
                }
                _ => {
                    let (first, last) = (display.setup().min_keycode, display.setup().max_keycode);
                    let layout = display.get_keyboard_mapping(first, last - first + 1)?.reply()?;
                    let symbols = usize::from(layout.keysyms_per_keycode).max(1);
                    What::Keys(places(key, first, layout.keysyms.chunks(symbols)))
                }
            };
            Ok(Self { display, root, what })
        };
        let reader = connect().map_err(|error| {
            tracing::debug!(%error, "X11 does not tell the state of keys");
            Trouble::Desktop
        })?;
        if matches!(&reader.what, What::Keys(places) if places.is_empty()) {
            return Err(Trouble::UnknownKey);
        }
        Ok(reader)
    }

    /// `None` once the display is gone.
    pub fn is_held(&mut self) -> Option<bool> {
        match &self.what {
            What::Keys(places) => {
                let keys = self.display.query_keymap().ok()?.reply().ok()?.keys;
                Some(places.iter().any(|place| keys[usize::from(place / 8)] >> (place % 8) & 1 == 1))
            }
            What::Button { pointer, number } => {
                let buttons = self.display.xinput_xi_query_pointer(self.root, *pointer).ok()?.reply().ok()?.buttons;
                Some(buttons.get(number / 32).is_some_and(|mask| mask >> (number % 32) & 1 == 1))
            }
        }
    }
}

/// The places of a key, from the symbols on each place starting at `first`.
fn places<'a>(key: &TalkKey, first: u8, layout: impl Iterator<Item = &'a [u32]>) -> Vec<u8> {
    let wanted = symbols(key);
    let found: Vec<u8> = (first..=u8::MAX)
        .zip(layout)
        .filter(|(_, there)| there.iter().any(|symbol| *symbol != 0 && wanted.contains(symbol)))
        .map(|(place, _)| place)
        .collect();
    match key {
        // Where the letters are not Latin, GPUI names keys as on an American keyboard.
        TalkKey::Key(name) if found.is_empty() => american(name).into_iter().collect(),
        _ => found,
    }
}

fn american(name: &str) -> Option<u8> {
    const ROWS: [(u8, &str); 4] = [(10, "1234567890"), (24, "qwertyuiop"), (38, "asdfghjkl"), (52, "zxcvbnm")];
    ROWS.iter().find_map(|(first, row)| Some(first + row.find(name).filter(|_| name.len() == 1)? as u8))
}

/// The symbols of X11 (keysyms) behind a name of GPUI.
fn symbols(key: &TalkKey) -> Vec<u32> {
    let name = match key {
        TalkKey::Modifier(modifier) => {
            return match modifier {
                Modifier::Shift => vec![0xffe1, 0xffe2],
                Modifier::Control => vec![0xffe3, 0xffe4],
                Modifier::Alt => vec![0xffe9, 0xffea],
                Modifier::Platform => vec![0xffeb, 0xffec],
            };
        }
        TalkKey::Mouse(_) => return Vec::new(),
        TalkKey::Key(name) => name.as_str(),
    };
    let mut letters = name.chars();
    if let (Some(letter), None) = (letters.next(), letters.next()) {
        let of = |letter: char| match letter as u32 {
            code @ (0x20..=0x7e | 0xa0..=0xff) => code,
            code => 0x0100_0000 | code,
        };
        let mut all = vec![of(letter)];
        // On the numeric pad, only some of them.
        all.extend(letter.to_digit(10).map(|digit| 0xffb0 + digit));
        return all;
    }
    let number = name.strip_prefix('f').and_then(|number| number.parse::<u32>().ok());
    if let Some(number @ 1..=35) = number {
        return vec![0xffbd + number];
    }
    // The second one is that of the numeric pad.
    match name {
        "space" => vec![0x20, 0xff80],
        "backspace" => vec![0xff08],
        "tab" => vec![0xff09, 0xff89],
        "enter" => vec![0xff0d, 0xff8d],
        "pause" => vec![0xff13],
        "scroll_lock" => vec![0xff14],
        "escape" => vec![0xff1b],
        "home" => vec![0xff50, 0xff95],
        "left" => vec![0xff51, 0xff96],
        "up" => vec![0xff52, 0xff97],
        "right" => vec![0xff53, 0xff98],
        "down" => vec![0xff54, 0xff99],
        "pageup" => vec![0xff55, 0xff9a],
        "pagedown" => vec![0xff56, 0xff9b],
        "end" => vec![0xff57, 0xff9c],
        "begin" => vec![0xff58, 0xff9d],
        "print" => vec![0xff61],
        "insert" => vec![0xff63, 0xff9e],
        "menu" => vec![0xff67],
        "delete" => vec![0xffff, 0xff9f],
        "multiply" => vec![0xffaa],
        "add" => vec![0xffab],
        "separator" => vec![0xffac],
        "subtract" => vec![0xffad],
        "decimal" => vec![0xffae],
        "divide" => vec![0xffaf],
        "back" => vec![0x1008_ff26],
        "forward" => vec![0x1008_ff27],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> TalkKey {
        TalkKey::parse(name).unwrap()
    }

    #[test]
    fn keys_are_found_where_the_layout_puts_them() {
        // Four places from 8 on: a French "&1", Enter, that of the numeric pad, nothing.
        let layout: [&[u32]; 4] = [&[0x26, 0x31], &[0xff0d, 0], &[0xff8d, 0], &[0, 0]];
        let places = |name: &str| places(&key(name), 8, layout.iter().copied());
        assert_eq!(places("&"), [8]);
        assert_eq!(places("1"), [8]);
        assert_eq!(places("enter"), [9, 10]);
        // A Russian keyboard: "a" is there, under another letter.
        assert_eq!(places("a"), [38]);
        assert_eq!(places("m"), [58]);
        assert!(places("f8").is_empty());
        assert!(places("é").is_empty());
    }

    /// Presses keys and buttons on a screen of our own.
    #[test]
    fn a_real_server_tells_what_is_held() {
        use std::{
            io::{BufRead, BufReader},
            process::{Command, Stdio},
        };
        use x11rb::protocol::xtest::ConnectionExt as _;
        let mut command = Command::new("Xvfb");
        command.args(["-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "64x64x24"]);
        let Ok(mut server) = command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
            return eprintln!("skipped: no Xvfb");
        };
        let mut number = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut number).unwrap();
        let display = format!(":{}", number.trim());
        // 74 is F8 on every PC keyboard; 38 is the place of "a" on an American one.
        let cases = [("f8", 2u8, 74u8, 38u8), ("a", 2, 38, 74), ("mouse-back", 4, 8, 9), ("mouse-middle", 4, 2, 8)];
        let ended = std::panic::catch_unwind(|| {
            let (hand, _) = x11rb::connect(Some(&display)).unwrap();
            let fake = |event: u8, detail: u8| {
                hand.xtest_fake_input(event, detail, 0, x11rb::NONE, 0, 0, 0).unwrap().check().unwrap();
            };
            for (name, press, ours, other) in cases {
                let mut reader = Reader::on(Some(&display), &key(name)).unwrap();
                assert_eq!(reader.is_held(), Some(false), "{name}");
                fake(press, other);
                assert_eq!(reader.is_held(), Some(false), "{name}: another one");
                fake(press, ours);
                assert_eq!(reader.is_held(), Some(true), "{name}");
                fake(press + 1, other);
                assert_eq!(reader.is_held(), Some(true), "{name}");
                fake(press + 1, ours);
                assert_eq!(reader.is_held(), Some(false), "{name}: let go");
            }
            assert!(matches!(Reader::on(Some(&display), &key("xf86nothing")), Err(Trouble::UnknownKey)));
        });
        let _ = server.kill();
        let _ = server.wait();
        ended.unwrap();
        assert!(matches!(Reader::on(Some(&display), &key("a")), Err(Trouble::Desktop)));
    }

    #[test]
    fn names_have_symbols() {
        assert_eq!(symbols(&key("f1")), [0xffbe]);
        assert_eq!(symbols(&key("f13")), [0xffca]);
        assert_eq!(symbols(&key("f")), [0x66]);
        assert_eq!(symbols(&key("é")), [0xe9]);
        assert_eq!(symbols(&key("ş")), [0x0100_015f]);
        assert_eq!(symbols(&key("0")), [0x30, 0xffb0]);
        assert!(symbols(&key("xf86audioplay")).is_empty());
    }
}
