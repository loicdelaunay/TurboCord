use serde::{Serialize, Serializer};
use std::fmt;

/// An opaque sRGB colour.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn from_u32(rgb: u32) -> Self {
        let [_, r, g, b] = rgb.to_be_bytes();
        Self(r, g, b)
    }

    /// `0x00RRGGBB`, the form colour libraries expect a seed in.
    pub const fn to_u32(self) -> u32 {
        u32::from_be_bytes([0, self.0, self.1, self.2])
    }

    /// Reads `#RRGGBB` or `#RGB`; the `#` is optional.
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.trim();
        let hex = hex.strip_prefix('#').unwrap_or(hex);
        // `from_str_radix` alone would also accept a sign.
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(hex, 16).ok()?;
        match hex.len() {
            6 => Some(Self::from_u32(value)),
            3 => {
                let digit = |shift: u32| ((value >> shift) & 0xf) as u8 * 0x11;
                Some(Self(digit(8), digit(4), digit(0)))
            }
            _ => None,
        }
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
}

impl fmt::Debug for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_hex() {
        assert_eq!(Rgb::parse("#5865f2"), Some(Rgb(0x58, 0x65, 0xf2)));
        assert_eq!(Rgb::parse("abc"), Some(Rgb(0xaa, 0xbb, 0xcc)));
        assert_eq!(Rgb::parse("#5865F2").map(Rgb::to_u32), Some(0x5865f2));
        assert_eq!(Rgb(1, 2, 0xff).to_string(), "#0102FF");
        for bad in ["", "#", "#12345", "#1234567", "red", "+12345", "#é1é", "#+1234A"] {
            assert_eq!(Rgb::parse(bad), None, "{bad}");
        }
    }
}
