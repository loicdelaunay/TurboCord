use crate::{Extensions, take};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Header {
    /// On video, the last packet of a picture.
    pub marker: bool,
    /// On 7 bits.
    pub payload_type: u8,
    pub sequence: u16,
    pub timestamp: u32,
    pub ssrc: u32,
}

/// An RTP packet, before it is sealed or once it is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Packet<'a> {
    pub header: Header,
    pub extensions: Extensions,
    /// Empty in packets that only measure the network.
    pub payload: &'a [u8],
}

impl Header {
    /// Readable before the seal is checked, for the relay to know whose packet it is. Nothing in
    /// it can be trusted until then.
    pub fn read(packet: &[u8]) -> Option<Self> {
        let [first, second, ..] = *packet else { return None };
        (first >> 6 == 2).then_some(())?;
        Some(Self {
            marker: second & 0x80 != 0,
            payload_type: second & 0x7F,
            sequence: u16::from_be_bytes(take(packet, 2)?),
            timestamp: u32::from_be_bytes(take(packet, 4)?),
            ssrc: u32::from_be_bytes(take(packet, 8)?),
        })
    }
}

/// How many bytes stay in clear: header, contributing sources, extension preamble.
pub(crate) fn clear_length(packet: &[u8]) -> Option<usize> {
    let first = usize::from(*packet.first()?);
    let length = 12 + 4 * (first & 15) + if first & 0x10 != 0 { 4 } else { 0 };
    (first >> 6 == 2 && packet.len() >= length).then_some(length)
}

impl<'a> Packet<'a> {
    /// Reads an opened packet. Contributing sources are skipped, padding is removed.
    pub fn read(packet: &'a [u8]) -> Option<Self> {
        let header = Header::read(packet)?;
        let clear = clear_length(packet)?;
        let (preamble, mut payload) = packet.split_at_checked(clear)?;
        let mut extensions = Extensions::default();
        if packet[0] & 0x10 != 0 {
            let words = u16::from_be_bytes(take(preamble, clear - 2)?);
            let (block, rest) = payload.split_at_checked(usize::from(words) * 4)?;
            extensions = Extensions::read(u16::from_be_bytes(take(preamble, clear - 4)?), block);
            payload = rest;
        }
        if packet[0] & 0x20 != 0 {
            // The last byte counts them all, itself included.
            let padding = usize::from(*payload.last()?);
            (padding != 0).then_some(())?;
            payload = &payload[..payload.len().checked_sub(padding)?];
        }
        Some(Self { header, extensions, payload })
    }

    /// Adds the packet at the end of `out`, to be sealed.
    pub fn write(&self, out: &mut Vec<u8>) {
        let h = &self.header;
        let extended = !self.extensions.is_empty();
        out.push(0x80 | u8::from(extended) << 4);
        out.push(u8::from(h.marker) << 7 | h.payload_type & 0x7F);
        out.extend(h.sequence.to_be_bytes());
        out.extend(h.timestamp.to_be_bytes());
        out.extend(h.ssrc.to_be_bytes());
        if extended {
            self.extensions.write(out);
        }
        out.extend(self.payload);
    }
}

/// The payload of a packet sent again: the sequence number it had, then what it carried.
pub fn read_repair(payload: &[u8]) -> Option<(u16, &[u8])> {
    let (sequence, original) = payload.split_first_chunk()?;
    Some((u16::from_be_bytes(*sequence), original))
}

pub fn write_repair(sequence: u16, original: &[u8]) -> Vec<u8> {
    [&sequence.to_be_bytes(), original].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioLevel, OPUS, PlayoutDelay, Rid};

    #[test]
    fn a_plain_packet_of_sound() {
        // The table of the official documentation: 0x80, 0x78, then big endian numbers.
        let bytes = [0x80, 0x78, 0, 1, 0, 0, 3, 0xC0, 0, 0, 0, 1, 0xF8, 0xFF, 0xFE];
        let header = Header { marker: false, payload_type: OPUS, sequence: 1, timestamp: 960, ssrc: 1 };
        let packet = Packet { header, payload: &crate::SILENCE, ..Default::default() };
        assert_eq!(Packet::read(&bytes), Some(packet));
        let mut out = Vec::new();
        packet.write(&mut out);
        assert_eq!(out, bytes);
    }

    #[test]
    fn everything_optional_is_read() {
        let mut bytes = vec![0xB2, 0xE7, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3];
        bytes.extend([9; 8]); // two contributing sources
        bytes.extend([0xBE, 0xDE, 0, 1, 0x51, 0x12, 0x34, 0]);
        bytes.extend([1, 2, 3, 0, 0, 3]); // three bytes of padding
        let packet = Packet::read(&bytes).unwrap();
        assert!(packet.header.marker);
        assert_eq!((packet.header.payload_type, packet.header.ssrc), (0x67, 3));
        assert_eq!(packet.extensions.transport_sequence, Some(0x1234));
        assert_eq!(packet.payload, [1, 2, 3]);
        for length in 0..28 {
            assert_eq!(Packet::read(&bytes[..length]), None, "{length}");
        }
        // Padding of more than there is, or of nothing.
        for last in [0, 7, 255] {
            *bytes.last_mut().unwrap() = last;
            assert_eq!(Packet::read(&bytes), None);
        }
        assert_eq!(Packet::read(&[0x40; 40]), None);
    }

    #[test]
    fn extensions_survive_a_round_trip() {
        let packet = Packet {
            header: Header { marker: true, payload_type: 103, sequence: 65535, timestamp: u32::MAX, ssrc: 7 },
            extensions: Extensions {
                audio_level: Some(AudioLevel { voice: true, quiet: 30 }),
                send_time: Some(0xAB_CDEF),
                orientation: Some(2),
                transport_sequence: Some(65535),
                playout_delay: Some(PlayoutDelay { min: 0, max: 4095 }),
                content_type: Some(1),
                speaking: Some(5),
                rid: Rid::new("100"),
                repaired_rid: Rid::new("abcdefghijklmnop"),
            },
            payload: &[5; 9],
        };
        let mut out = vec![0xEE];
        packet.write(&mut out);
        assert_eq!(Packet::read(&out[1..]), Some(packet));
    }

    #[test]
    fn repairs_keep_the_first_number() {
        assert_eq!(write_repair(0x102, &[7]), [1, 2, 7]);
        assert_eq!(read_repair(&[1, 2, 7]), Some((0x102, &[7][..])));
        assert_eq!(read_repair(&[1]), None);
    }
}
