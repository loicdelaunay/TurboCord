//! Eight bytes that keep the path open and measure it. The marks come from unofficial
//! documentation; other clients send eight bytes of their own, to be sent back as they are.

use crate::take;

pub const SIZE: usize = 8;
const REQUEST: u32 = 0x1337_CAFE;
const RESPONSE: u32 = 0x1337_F00D;

pub fn request(sequence: u32) -> [u8; SIZE] {
    (u64::from(REQUEST) << 32 | u64::from(sequence)).to_be_bytes()
}

/// What a server answers to a ping of a client it knows.
pub fn answer(datagram: &[u8]) -> Option<[u8; SIZE]> {
    let mut ping: [u8; SIZE] = datagram.try_into().ok()?;
    if take(&ping, 0) == Some(REQUEST.to_be_bytes()) {
        ping[..4].copy_from_slice(&RESPONSE.to_be_bytes());
    }
    Some(ping)
}

/// The number of our ping that this answers.
pub fn read_answer(datagram: &[u8]) -> Option<u32> {
    let known = datagram.len() == SIZE && take(datagram, 0) == Some(RESPONSE.to_be_bytes());
    known.then(|| take(datagram, 4).map(u32::from_be_bytes))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pings_come_back_with_their_number() {
        assert_eq!(request(9), [0x13, 0x37, 0xCA, 0xFE, 0, 0, 0, 9]);
        let answered = answer(&request(9)).unwrap();
        assert_eq!(answered, [0x13, 0x37, 0xF0, 0x0D, 0, 0, 0, 9]);
        assert_eq!(read_answer(&answered), Some(9));
        assert_eq!(read_answer(&request(9)), None);
        // The one of discord.js: a counter, then zeros.
        assert_eq!(answer(&[1, 0, 0, 0, 0, 0, 0, 0]), Some([1, 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(answer(&[0; 9]), None);
    }
}
