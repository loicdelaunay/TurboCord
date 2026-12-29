use crate::{packet::clear_length, replay::Window, take};
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use chacha20poly1305::{AeadInOut, KeyInit, Tag, XChaCha20Poly1305, XNonce};
use std::{fmt, sync::Arc};

const TAG: usize = 16;
const COUNTER: usize = 4;
/// What sealing adds at the end of a packet: the tag, then the counter.
pub const OVERHEAD: usize = TAG + COUNTER;

/// Under this many counters left, the session has to be renewed: at the pace of a video, there
/// is still a quarter of an hour to do it.
pub const RENEW_BELOW: u32 = 1 << 20;

/// First counter of a server.
const HALF: u32 = 1 << 31;

/// Ways to seal packets, as named by operations 1, 2 and 4 of the voice gateway.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Mode {
    Aes256Gcm,
    XChaCha20Poly1305,
}

impl Mode {
    /// In order of preference. Servers may lack the first one, never the second.
    pub const ALL: [Self; 2] = [Self::Aes256Gcm, Self::XChaCha20Poly1305];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Aes256Gcm => "aead_aes256_gcm_rtpsize",
            Self::XChaCha20Poly1305 => "aead_xchacha20_poly1305_rtpsize",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }

    /// The best of those offered.
    pub fn choose<S: AsRef<str>>(offered: &[S]) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| offered.iter().any(|name| name.as_ref() == mode.name()))
    }
}

/// Which side seals. Both use the same key: each one keeps to its half of the counters, since a
/// counter that serves twice would let anyone forge packets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    /// From 0.
    Client,
    /// From 2³¹.
    Server,
}

impl Side {
    const fn of(counter: u32) -> Self {
        if counter < HALF { Self::Client } else { Self::Server }
    }

    const fn first(self) -> u32 {
        match self {
            Self::Client => 0,
            Self::Server => HALF,
        }
    }
}

enum Cipher {
    Aes(LessSafeKey),
    XChaCha(XChaCha20Poly1305),
}

/// The `secret_key` of a session, ready for use. Never printed.
#[derive(Clone)]
pub struct SessionKey(Arc<Cipher>);

impl fmt::Debug for SessionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionKey([redacted])")
    }
}

impl SessionKey {
    pub fn new(mode: Mode, secret: &[u8; 32]) -> Self {
        Self(Arc::new(match mode {
            // It only fails for a key of another length.
            Mode::Aes256Gcm => match UnboundKey::new(&AES_256_GCM, secret) {
                Ok(key) => Cipher::Aes(LessSafeKey::new(key)),
                Err(_) => unreachable!("a key of 32 bytes"),
            },
            Mode::XChaCha20Poly1305 => Cipher::XChaCha(XChaCha20Poly1305::new(secret.into())),
        }))
    }

    fn nonce<const N: usize>(counter: [u8; COUNTER]) -> [u8; N] {
        let mut nonce = [0; N];
        nonce[..COUNTER].copy_from_slice(&counter);
        nonce
    }

    fn seal(&self, counter: [u8; COUNTER], clear: &[u8], body: &mut [u8]) -> Option<[u8; TAG]> {
        match &*self.0 {
            Cipher::Aes(key) => {
                let nonce = Nonce::assume_unique_for_key(Self::nonce(counter));
                key.seal_in_place_separate_tag(nonce, Aad::from(clear), body).ok()?.as_ref().try_into().ok()
            }
            Cipher::XChaCha(key) => {
                let nonce = XNonce::from(Self::nonce(counter));
                key.encrypt_inout_detached(&nonce, clear, body.into()).ok().map(Into::into)
            }
        }
    }

    /// `sealed` ends with the tag.
    fn open(&self, counter: [u8; COUNTER], clear: &[u8], sealed: &mut [u8]) -> Option<()> {
        match &*self.0 {
            Cipher::Aes(key) => {
                let nonce = Nonce::assume_unique_for_key(Self::nonce(counter));
                key.open_in_place(nonce, Aad::from(clear), sealed).ok().map(drop)
            }
            Cipher::XChaCha(key) => {
                let nonce = XNonce::from(Self::nonce(counter));
                let (body, tag) = sealed.split_last_chunk_mut::<TAG>()?;
                key.decrypt_inout_detached(&nonce, clear, body.into(), &Tag::from(*tag)).ok()
            }
        }
    }
}

/// The part that is authenticated and stays readable: 8 bytes of an RTCP packet.
fn clear_part(packet: &[u8]) -> Option<usize> {
    if matches!(packet.get(1)?, 192..=223) {
        return (packet[0] >> 6 == 2 && packet.len() >= 8).then_some(8);
    }
    clear_length(packet)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum SealError {
    #[error("not an RTP or RTCP packet")]
    Malformed,
    /// Nothing can be sent any more: the session has to be renewed.
    #[error("every counter was used")]
    Exhausted,
}

/// Seals what one side sends, RTP and RTCP alike. One per session: another one with the same key
/// and side would use the same counters again. It outlives a resumed WebSocket.
#[derive(Debug)]
pub struct Sealer {
    key: SessionKey,
    next: u32,
    left: u32,
}

impl Sealer {
    pub fn new(key: SessionKey, side: Side) -> Self {
        Self { key, next: side.first(), left: HALF }
    }

    /// Packets that can still be sealed. See [`RENEW_BELOW`].
    pub fn left(&self) -> u32 {
        self.left
    }

    /// Seals in place. The last [`OVERHEAD`] bytes of `packet` are room for the tag and the counter.
    pub fn seal(&mut self, packet: &mut [u8]) -> Result<(), SealError> {
        let length = packet.len().checked_sub(OVERHEAD).ok_or(SealError::Malformed)?;
        let (packet, end) = packet.split_at_mut(length);
        let clear = clear_part(packet).ok_or(SealError::Malformed)?;
        if self.left == 0 {
            return Err(SealError::Exhausted);
        }
        let counter = self.next.to_be_bytes();
        // Spent whatever happens next.
        self.next = self.next.wrapping_add(1);
        self.left -= 1;
        let (clear, body) = packet.split_at_mut(clear);
        let tag = self.key.seal(counter, clear, body).ok_or(SealError::Malformed)?;
        end[..TAG].copy_from_slice(&tag);
        end[TAG..].copy_from_slice(&counter);
        Ok(())
    }

    /// Adds a sealed packet at the end of `out`: what `write` adds there. On error `out` is as before.
    ///
    /// ```
    /// # use turbocord_rtp::*;
    /// let mut sealer = Sealer::new(SessionKey::new(Mode::Aes256Gcm, &[7; 32]), Side::Client);
    /// let packet = Packet { payload: &SILENCE, ..Default::default() };
    /// let mut out = Vec::new();
    /// sealer.append(&mut out, |out| packet.write(out)).unwrap();
    /// assert_eq!(out.len(), 12 + 3 + OVERHEAD);
    /// ```
    pub fn append(&mut self, out: &mut Vec<u8>, write: impl FnOnce(&mut Vec<u8>)) -> Result<(), SealError> {
        let start = out.len();
        write(out);
        out.extend([0; OVERHEAD]);
        let sealed = out.get_mut(start..).ok_or(SealError::Malformed).and_then(|packet| self.seal(packet));
        if sealed.is_err() {
            out.truncate(start);
        }
        sealed
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum OpenError {
    #[error("not a sealed packet")]
    Malformed,
    /// Sent back to whoever sealed it, or by someone who ignores the rule of [`Side`].
    #[error("counter of the other side")]
    WrongSide,
    #[error("already received, or too late")]
    Repeated,
    #[error("wrong seal")]
    Refused,
}

/// A genuine packet, in clear.
#[derive(PartialEq, Eq, Debug)]
pub struct Opened<'a> {
    pub packet: &'a [u8],
    pub counter: u32,
    /// Its counter is the highest so far. A relay follows a change of address for these only: an
    /// old packet sent again from elsewhere must not divert a call.
    pub newest: bool,
}

/// Opens what the other side sealed.
#[derive(Debug)]
pub struct Opener {
    key: SessionKey,
    from: Option<Side>,
    window: Window,
}

impl Opener {
    /// `from` is the side that seals. Counters of the other half, or seen before, are refused.
    ///
    /// `None` for the servers of Discord: how they count is not documented, so any counter goes
    /// and repeated packets are left to the RTP sequence numbers.
    pub fn new(key: SessionKey, from: Option<Side>) -> Self {
        Self { key, from, window: Window::default() }
    }

    /// Opens in place. On error, `datagram` holds nothing useful any more.
    pub fn open<'a>(&mut self, datagram: &'a mut [u8]) -> Result<Opened<'a>, OpenError> {
        let length = datagram.len().checked_sub(OVERHEAD).ok_or(OpenError::Malformed)?;
        let clear = clear_part(&datagram[..length]).ok_or(OpenError::Malformed)?;
        let end: [u8; COUNTER] = take(datagram, length + TAG).ok_or(OpenError::Malformed)?;
        let counter = u32::from_be_bytes(end);
        // Cheaper than the seal, and it changes nothing.
        if let Some(side) = self.from {
            if Side::of(counter) != side {
                return Err(OpenError::WrongSide);
            }
            if !self.window.is_fresh(counter) {
                return Err(OpenError::Repeated);
            }
        }
        let (head, sealed) = datagram[..length + TAG].split_at_mut(clear);
        self.key.open(end, head, sealed).ok_or(OpenError::Refused)?;
        let newest = self.window.mark(counter);
        Ok(Opened { packet: &datagram[..length], counter, newest })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioLevel, Extensions, Header, Packet, Rtcp, rtcp};

    const SECRET: [u8; 32] = {
        let mut key = [0; 32];
        let mut i = 0;
        while i < 32 {
            key[i] = i as u8;
            i += 1;
        }
        key
    };

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
    }

    fn packet() -> Packet<'static> {
        Packet {
            header: Header { marker: false, payload_type: 120, sequence: 1, timestamp: 960, ssrc: 1111 },
            extensions: Extensions {
                audio_level: Some(AudioLevel { voice: true, quiet: 5 }),
                speaking: Some(1),
                ..Default::default()
            },
            payload: b"opus frame",
        }
    }

    fn sealer(mode: Mode, next: u32) -> Sealer {
        Sealer { next, ..Sealer::new(SessionKey::new(mode, &SECRET), Side::Client) }
    }

    /// Computed with the `cryptography` package of Python (OpenSSL), and for XChaCha20 with
    /// HChaCha20 written from its specification and checked against the example there.
    #[test]
    fn known_answers() {
        for (mode, counter, expected) in [
            (
                Mode::Aes256Gcm,
                5,
                "90780001000003c000000457bede0001593e3c052220692d85ededb0c64b1a4558dd5bb5ebd1cd3b4736f37233ec00000005",
            ),
            (
                Mode::XChaCha20Poly1305,
                5,
                "90780001000003c000000457bede0001c4672830477e0fcddd2bd2eae06140787c6202eda016d91965499a5c232400000005",
            ),
            (
                Mode::Aes256Gcm,
                HALF + 5,
                "90780001000003c000000457bede0001ae8c4f88fcd5e19be4f2e20e76d393ad28e41669472ad46f04ae4808003780000005",
            ),
            (
                Mode::XChaCha20Poly1305,
                HALF + 5,
                "90780001000003c000000457bede0001f75e82d663431866d060e9229f7fada577e1740be2c90af69ed6124e113280000005",
            ),
        ] {
            let mut out = Vec::new();
            sealer(mode, counter).append(&mut out, |out| packet().write(out)).unwrap();
            assert_eq!(out, bytes(expected), "{mode:?} {counter}");
            let mut opener = Opener::new(SessionKey::new(mode, &SECRET), Some(Side::of(counter)));
            let opened = opener.open(&mut out).unwrap();
            assert_eq!((opened.counter, opened.newest), (counter, true));
            assert_eq!(Packet::read(opened.packet), Some(packet()));
        }
        // Eight bytes of RTCP stay in clear.
        let mut out = Vec::new();
        let pli = Rtcp::Pli { sender: 0x902F_9E2E, media: 0x902F_9E2E };
        sealer(Mode::Aes256Gcm, 7).append(&mut out, |out| pli.write(out)).unwrap();
        assert_eq!(out, bytes("81ce0002902f9e2ecfc84aaff1de9f945866f75a80880e0f6b2256b100000007"));
        let mut opener = Opener::new(SessionKey::new(Mode::Aes256Gcm, &SECRET), None);
        assert_eq!(rtcp::read(opener.open(&mut out).unwrap().packet).collect::<Vec<_>>(), [pli]);
    }

    #[test]
    fn counters_keep_to_their_half_and_run_out() {
        let key = SessionKey::new(Mode::Aes256Gcm, &SECRET);
        let mut server = Sealer::new(key.clone(), Side::Server);
        let mut out = Vec::new();
        server.append(&mut out, |out| packet().write(out)).unwrap();
        assert_eq!(out[out.len() - 4..], [0x80, 0, 0, 0]);
        assert_eq!(Opener::new(key.clone(), Some(Side::Client)).open(&mut out.clone()), Err(OpenError::WrongSide));
        assert!(Opener::new(key.clone(), Some(Side::Server)).open(&mut out).is_ok());
        for (side, last) in [(Side::Client, HALF - 1), (Side::Server, u32::MAX)] {
            let mut sealer = Sealer { next: last, left: 1, ..Sealer::new(key.clone(), side) };
            let mut out = Vec::new();
            sealer.append(&mut out, |out| packet().write(out)).unwrap();
            assert_eq!(out[out.len() - 4..], last.to_be_bytes());
            let length = out.len();
            assert_eq!(sealer.append(&mut out, |out| packet().write(out)), Err(SealError::Exhausted));
            assert_eq!((sealer.left(), out.len()), (0, length));
        }
        assert_eq!(Sealer::new(key, Side::Client).left(), HALF);
    }

    #[test]
    fn nothing_changed_or_repeated_is_opened() {
        for mode in Mode::ALL {
            let key = SessionKey::new(mode, &SECRET);
            let mut sealer = Sealer::new(key.clone(), Side::Client);
            let mut opener = Opener::new(key.clone(), Some(Side::Client));
            let sent: Vec<Vec<u8>> = (0..3)
                .map(|_| {
                    let mut out = Vec::new();
                    sealer.append(&mut out, |out| packet().write(out)).unwrap();
                    out
                })
                .collect();
            for i in 0..sent[0].len() {
                let mut damaged = sent[0].clone();
                damaged[i] ^= 1;
                assert!(opener.open(&mut damaged).is_err(), "{mode:?} byte {i}");
                assert!(opener.open(&mut sent[0][..i].to_vec()).is_err(), "{mode:?} cut at {i}");
            }
            // None of these attempts spent the counter of the genuine ones.
            assert!(opener.open(&mut sent[2].clone()).unwrap().newest);
            assert!(!opener.open(&mut sent[0].clone()).unwrap().newest);
            assert_eq!(opener.open(&mut sent[0].clone()), Err(OpenError::Repeated));
            assert!(!opener.open(&mut sent[1].clone()).unwrap().newest);
            let mut lenient = Opener::new(key, None);
            assert!(lenient.open(&mut sent[0].clone()).is_ok() && lenient.open(&mut sent[0].clone()).is_ok());
        }
    }

    #[test]
    fn modes_are_chosen_by_name() {
        assert_eq!(Mode::choose(&["xsalsa20_poly1305", Mode::ALL[1].name()]), Some(Mode::XChaCha20Poly1305));
        assert_eq!(Mode::choose(&[Mode::ALL[1].name(), Mode::ALL[0].name()]), Some(Mode::Aes256Gcm));
        assert_eq!(Mode::choose::<&str>(&[]), None);
        assert_eq!(Mode::from_name("aead_aes256_gcm"), None);
        assert!(!format!("{:?}", SessionKey::new(Mode::Aes256Gcm, &SECRET)).contains('1'));
    }
}
