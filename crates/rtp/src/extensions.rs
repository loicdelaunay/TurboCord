use crate::take;

/// Marks the profile where an element has one byte of identifier and length.
const ONE_BYTE: u16 = 0xBEDE;

/// Identifiers used over UDP (U). They are not the ones of WebRTC.
mod id {
    pub const AUDIO_LEVEL: u8 = 1;
    pub const SEND_TIME: u8 = 3;
    pub const ORIENTATION: u8 = 4;
    pub const TRANSPORT_SEQUENCE: u8 = 5;
    pub const PLAYOUT_DELAY: u8 = 6;
    pub const CONTENT_TYPE: u8 = 7;
    pub const SPEAKING: u8 = 9;
    pub const RID: u8 = 11;
    pub const REPAIRED_RID: u8 = 12;
}

/// What accompanies a packet, for those we understand: the others are dropped when read. A relay
/// writes this again from what it accepts, never the bytes it was given.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Extensions {
    pub audio_level: Option<AudioLevel>,
    /// When it left, in 1/2¹⁸ of a second, on 24 bits.
    pub send_time: Option<u32>,
    /// Of a camera: quarter turns in the last two bits, then a mirror.
    pub orientation: Option<u8>,
    /// Counts the packets of a connection, whatever their SSRC, for [`crate::rtcp::Feedback`].
    pub transport_sequence: Option<u16>,
    /// Expected by Discord on each packet of video.
    pub playout_delay: Option<PlayoutDelay>,
    /// 1 for a screen.
    pub content_type: Option<u8>,
    /// The flags of the gateway's Speaking operation: 1 voice, 2 sound of a screen, 4 priority.
    pub speaking: Option<u8>,
    /// The quality of a video, `100` or `50`.
    pub rid: Option<Rid>,
    /// The same, of the video that a packet of repairs belongs to.
    pub repaired_rid: Option<Rid>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AudioLevel {
    pub voice: bool,
    /// Decibels below the loudest sound, 127 for silence.
    pub quiet: u8,
}

/// Bounds of the delay that a receiver may add, in hundredths of a second, 4095 at most.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PlayoutDelay {
    pub min: u16,
    pub max: u16,
}

/// The name of a quality: 1 to 16 letters or digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rid {
    bytes: [u8; 16],
    length: u8,
}

impl Rid {
    pub fn new(name: &str) -> Option<Self> {
        Self::read(name.as_bytes())
    }

    fn read(name: &[u8]) -> Option<Self> {
        let mut bytes = [0; 16];
        bytes.get_mut(..name.len())?.copy_from_slice(name);
        let valid = !name.is_empty() && name.iter().all(u8::is_ascii_alphanumeric);
        valid.then_some(Self { bytes, length: name.len() as u8 })
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.length.into()]
    }

    pub fn as_str(&self) -> &str {
        str::from_utf8(self.as_bytes()).unwrap_or_default()
    }
}

impl std::fmt::Debug for Rid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_str().fmt(f)
    }
}

impl Extensions {
    /// Reads the elements of a block whose preamble says `profile`. Anything odd is skipped.
    pub(crate) fn read(profile: u16, mut block: &[u8]) -> Self {
        let mut found = Self::default();
        // The other profile gives two bytes to the identifier and the length.
        let wide = profile & 0xFFF0 == 0x1000;
        if profile != ONE_BYTE && !wide {
            return found;
        }
        while let Some((&first, rest)) = block.split_first() {
            // Padding.
            if first == 0 {
                block = rest;
                continue;
            }
            let (id, length, rest) = if wide {
                let Some((&length, rest)) = rest.split_first() else { break };
                (first, usize::from(length), rest)
            } else {
                (first >> 4, usize::from(first & 15) + 1, rest)
            };
            // 15 is reserved, and ends the block.
            if !wide && id == 15 {
                break;
            }
            let Some((data, rest)) = rest.split_at_checked(length) else { break };
            found.set(id, data);
            block = rest;
        }
        found
    }

    fn set(&mut self, id: u8, data: &[u8]) {
        match (id, data) {
            (id::AUDIO_LEVEL, [b]) => self.audio_level = Some(AudioLevel { voice: b & 0x80 != 0, quiet: b & 0x7F }),
            (id::SEND_TIME, [a, b, c]) => self.send_time = Some(u32::from_be_bytes([0, *a, *b, *c])),
            (id::ORIENTATION, [b]) => self.orientation = Some(*b),
            (id::TRANSPORT_SEQUENCE, _) if data.len() == 2 => {
                self.transport_sequence = take(data, 0).map(u16::from_be_bytes);
            }
            (id::PLAYOUT_DELAY, [a, b, c]) => {
                let both = u32::from_be_bytes([0, *a, *b, *c]);
                self.playout_delay = Some(PlayoutDelay { min: (both >> 12) as u16, max: (both & 0xFFF) as u16 });
            }
            (id::CONTENT_TYPE, [b]) => self.content_type = Some(*b),
            // Priority, voice and sound of a screen, against voice, sound of a screen and priority.
            (id::SPEAKING, [b]) => self.speaking = Some((b >> 1 & 3) | (b & 1) << 2),
            (id::RID, _) => self.rid = Rid::read(data),
            (id::REPAIRED_RID, _) => self.repaired_rid = Rid::read(data),
            _ => {}
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Writes the preamble and the elements.
    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        out.extend(ONE_BYTE.to_be_bytes());
        out.extend([0; 2]);
        let start = out.len();
        let mut put = |id: u8, data: &[u8]| {
            out.push(id << 4 | (data.len() as u8).wrapping_sub(1) & 15);
            out.extend(data);
        };
        if let Some(level) = self.audio_level {
            put(id::AUDIO_LEVEL, &[u8::from(level.voice) << 7 | level.quiet.min(127)]);
        }
        if let Some(time) = self.send_time {
            put(id::SEND_TIME, &time.to_be_bytes()[1..]);
        }
        if let Some(turns) = self.orientation {
            put(id::ORIENTATION, &[turns]);
        }
        if let Some(sequence) = self.transport_sequence {
            put(id::TRANSPORT_SEQUENCE, &sequence.to_be_bytes());
        }
        if let Some(delay) = self.playout_delay {
            let both = u32::from(delay.min.min(0xFFF)) << 12 | u32::from(delay.max.min(0xFFF));
            put(id::PLAYOUT_DELAY, &both.to_be_bytes()[1..]);
        }
        if let Some(kind) = self.content_type {
            put(id::CONTENT_TYPE, &[kind]);
        }
        if let Some(flags) = self.speaking {
            put(id::SPEAKING, &[(flags & 3) << 1 | flags >> 2 & 1]);
        }
        if let Some(rid) = &self.rid {
            put(id::RID, rid.as_bytes());
        }
        if let Some(rid) = &self.repaired_rid {
            put(id::REPAIRED_RID, rid.as_bytes());
        }
        // In words of four bytes: never more than a handful.
        let words = (out.len() - start).div_ceil(4);
        out.resize(start + words * 4, 0);
        out[start - 2..start].copy_from_slice(&(words as u16).to_be_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_of_both_profiles_are_read() {
        // The example of RFC 8285, section 4.2, with identifiers of ours.
        let block = [0x10, 0xAA, 0x31, 0xBB, 0xCC, 0, 0, 0x93, 1, 2, 3, 4];
        let found = Extensions::read(ONE_BYTE, &block);
        assert_eq!(
            found,
            Extensions { audio_level: Some(AudioLevel { voice: true, quiet: 42 }), ..Default::default() }
        );
        let wide = [5, 2, 1, 2, 0, 0, 11, 2, b'5', b'0', 200, 0, 1, 1, 0x7F];
        let found = Extensions::read(0x1000, &wide);
        assert_eq!(found.transport_sequence, Some(0x102));
        assert_eq!(found.rid.unwrap().as_str(), "50");
        assert_eq!(found.audio_level, Some(AudioLevel { voice: false, quiet: 127 }));
        assert!(Extensions::read(0x1234, &block).is_empty());
    }

    #[test]
    fn damaged_elements_do_not_hide_the_ones_before() {
        for end in [&[0x5F, 1][..], &[0xF0, 0x10, 0x01], &[0x51]] {
            let block = [&[0x10, 0x05], end].concat();
            let found = Extensions::read(ONE_BYTE, &block);
            assert_eq!(found.audio_level, Some(AudioLevel { voice: false, quiet: 5 }), "{end:?}");
            assert_eq!(found.transport_sequence, None);
        }
    }

    #[test]
    fn speaking_flags_are_turned_as_documented() {
        // `VOICE | PRIORITY` (0x05) becomes 0x03.
        let mut out = Vec::new();
        Extensions { speaking: Some(5), ..Default::default() }.write(&mut out);
        assert_eq!(out, [0xBE, 0xDE, 0, 1, 0x90, 0x03, 0, 0]);
        for flags in 0..8 {
            let mut out = Vec::new();
            Extensions { speaking: Some(flags), ..Default::default() }.write(&mut out);
            assert_eq!(Extensions::read(ONE_BYTE, &out[4..]).speaking, Some(flags));
        }
    }

    #[test]
    fn names_of_qualities_are_short_and_plain() {
        assert_eq!(Rid::new("100").unwrap().as_str(), "100");
        for bad in ["", "a b", "é", "12345678901234567"] {
            assert_eq!(Rid::new(bad), None, "{bad}");
        }
    }
}
