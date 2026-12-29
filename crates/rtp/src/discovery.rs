//! How a client learns the address the server sees it at: 74 bytes each way.

use crate::take;
use std::{
    fmt::{self, Write},
    net::IpAddr,
    str::FromStr,
};

pub const SIZE: usize = 74;
const LENGTH: u16 = 70;
/// Where the address ends and our own proof starts. The longest address takes 45 bytes.
const PROOF: usize = 56;

/// A random value given by our server in its answer, and repeated by the client over the
/// WebSocket: only someone who receives at that address knows it. Ours only: Discord leaves
/// these bytes at zero.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Proof(pub [u8; 16]);

impl fmt::Display for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// Not 32 hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("not a proof")]
pub struct NotAProof;

impl FromStr for Proof {
    type Err = NotAProof;

    fn from_str(s: &str) -> Result<Self, NotAProof> {
        let digits: &[u8; 32] = s.as_bytes().try_into().map_err(|_| NotAProof)?;
        let mut proof = [0; 16];
        for (byte, pair) in proof.iter_mut().zip(digits.as_chunks::<2>().0) {
            let digit = |c: u8| char::from(c).to_digit(16).ok_or(NotAProof);
            *byte = (digit(pair[0])? << 4 | digit(pair[1])?) as u8;
        }
        Ok(Self(proof))
    }
}

/// The question, from a client that was given `ssrc`. `prove` asks for a [`Proof`] with the
/// answer, where a zero is expected: for our server only.
pub fn request(ssrc: u32, prove: bool) -> [u8; SIZE] {
    let mut out = packet(1, ssrc);
    out[PROOF] = prove.into();
    out
}

/// The SSRC of whoever asks, and whether they want a proof. Without asking they get none: some
/// clients only trim the zeros at the end of the address, and would take it for a part of it.
pub fn read_request(datagram: &[u8]) -> Option<(u32, bool)> {
    Some((read(1, datagram)?, datagram.get(PROOF) == Some(&1)))
}

fn packet(kind: u16, ssrc: u32) -> [u8; SIZE] {
    let mut out = [0; SIZE];
    out[..2].copy_from_slice(&kind.to_be_bytes());
    out[2..4].copy_from_slice(&LENGTH.to_be_bytes());
    out[4..8].copy_from_slice(&ssrc.to_be_bytes());
    out
}

fn read(kind: u16, datagram: &[u8]) -> Option<u32> {
    let known = datagram.len() == SIZE && take(datagram, 0) == Some(kind.to_be_bytes());
    (known && take(datagram, 2) == Some(LENGTH.to_be_bytes())).then(|| take(datagram, 4).map(u32::from_be_bytes))?
}

/// The answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Response {
    pub ssrc: u32,
    /// The client, as the server sees it.
    pub address: IpAddr,
    pub port: u16,
    pub proof: Option<Proof>,
}

impl Response {
    pub fn to_bytes(&self) -> [u8; SIZE] {
        let mut out = packet(2, self.ssrc);
        // A socket for both families shows IPv4 as `::ffff:1.2.3.4`.
        let mut text = String::with_capacity(45);
        let _ = write!(text, "{}", self.address.to_canonical());
        for (to, from) in out[8..PROOF - 1].iter_mut().zip(text.bytes()) {
            *to = from;
        }
        if let Some(proof) = self.proof {
            out[PROOF..PROOF + 16].copy_from_slice(&proof.0);
        }
        out[SIZE - 2..].copy_from_slice(&self.port.to_be_bytes());
        out
    }

    pub fn read(datagram: &[u8]) -> Option<Self> {
        let ssrc = read(2, datagram)?;
        let text = datagram[8..SIZE - 2].split(|b| *b == 0).next()?;
        let address = std::str::from_utf8(text).ok()?.parse().ok()?;
        let proof = take(datagram, PROOF).filter(|p| *p != [0; 16]).map(Proof);
        Some(Self { ssrc, address, port: u16::from_be_bytes(take(datagram, SIZE - 2)?), proof })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_the_documented_one() {
        let mut expected = [0; 74];
        expected[..8].copy_from_slice(&[0, 1, 0, 70, 0, 0, 0x32, 0x47]);
        assert_eq!(request(12871, false), expected);
        assert_eq!(read_request(&expected), Some((12871, false)));
        assert_eq!(read_request(&request(12871, true)), Some((12871, true)));
        assert_eq!(read_request(&expected[..73]), None);
        assert_eq!(Response::read(&expected), None);
    }

    #[test]
    fn answers_carry_the_address_and_the_proof() {
        let long = "2001:db8:1111:2222:3333:4444:5555:6666";
        for (address, proof) in [("203.0.113.7", None), (long, Some(Proof([7; 16]))), ("::1", None)] {
            let response = Response { ssrc: 5, address: address.parse().unwrap(), port: 50_000, proof };
            assert_eq!(Response::read(&response.to_bytes()), Some(response));
        }
        let mapped = Response { ssrc: 5, address: "::ffff:203.0.113.7".parse().unwrap(), port: 1, proof: None };
        assert_eq!(&mapped.to_bytes()[8..20], b"203.0.113.7\0");
        // What Discord sends has no proof, and may not be an address at all.
        let mut odd = mapped.to_bytes();
        odd[8] = b'x';
        assert_eq!(Response::read(&odd), None);
    }

    #[test]
    fn a_proof_is_written_in_hexadecimal() {
        let proof = Proof([0xAB, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 0xFF]);
        assert_eq!(proof.to_string(), "ab0102030405060708090a0b0c0d0eff");
        assert_eq!(proof.to_string().parse(), Ok(proof));
        for bad in ["", "ab", "+b0102030405060708090a0b0c0d0eff", "éé0102030405060708090a0b0c0d0f"] {
            assert_eq!(bad.parse::<Proof>(), Err(NotAProof));
        }
    }
}
