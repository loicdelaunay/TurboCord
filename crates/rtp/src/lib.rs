//! What a call sends over UDP, for the client and for the server: discovery and ping, RTP and
//! its header extensions, RTCP, the seal around them, and what waits where UDP is blocked.
//!
//! No network and no clock here. Everything read comes from strangers: readers answer `None` or
//! an error, never panic, and never build more than a few times what they were given.
//!
//! ```text
//! RTP header + CSRC + 4 bytes of extension preamble | extensions + payload | tag 16 | counter 4
//! ------------------- clear ----------------------- | ------ sealed ------ |
//! ```
//!
//! A payload is a frame already encrypted end to end: this crate knows nothing of that.

#![forbid(unsafe_code)]

pub mod discovery;
mod estimate;
mod extensions;
pub mod h264;
mod loss;
mod pace;
mod packet;
pub mod ping;
mod replay;
pub mod rtcp;
mod seal;
mod sequence;
mod ssrc;
pub mod tunnel;

pub use estimate::Estimator;
pub use extensions::{AudioLevel, Extensions, PlayoutDelay, Rid};
pub use loss::{Arrivals, Came, Holes, REPORT_EVERY, Recent};
pub use pace::Pacer;
pub use packet::{Header, Packet, read_repair, write_repair};
pub use rtcp::Rtcp;
pub use seal::{Mode, OVERHEAD, OpenError, Opened, Opener, RENEW_BELOW, SealError, Sealer, SessionKey, Side};
pub use sequence::{Unwrapper, is_newer};
pub use ssrc::{MAX_LAYERS, Role, Ssrcs};

/// The Opus frame of silence. Five of them close a run of speech, so that decoders do not make up
/// a continuation.
pub const SILENCE: [u8; 3] = [0xF8, 0xFF, 0xFE];
pub const SILENCE_FRAMES: usize = 5;

/// Payload types. Those of video are the ones we announce, each client chooses its own (U).
/// 64 to 95 cannot be used: with a marker they look like RTCP.
pub const OPUS: u8 = 120;
pub const H264: u8 = 103;
pub const H264_REPAIR: u8 = 104;

/// Of the RTP timestamps of sound and video, per second.
pub const AUDIO_CLOCK: u32 = 48_000;
pub const VIDEO_CLOCK: u32 = 90_000;

/// What a datagram is, before any key is used.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Discovery,
    Ping,
    Rtp,
    Rtcp,
}

impl Kind {
    pub fn of(datagram: &[u8]) -> Option<Self> {
        match datagram {
            [0, 1 | 2, 0, 70, ..] if datagram.len() == discovery::SIZE => Some(Self::Discovery),
            _ if datagram.len() == ping::SIZE => Some(Self::Ping),
            // The second byte tells RTCP from RTP, as in RFC 5761.
            [first, 192..=223, ..] if first >> 6 == 2 && datagram.len() >= 8 + OVERHEAD => Some(Self::Rtcp),
            [first, ..] if first >> 6 == 2 && datagram.len() >= 12 + OVERHEAD => Some(Self::Rtp),
            _ => None,
        }
    }
}

/// The bytes at `at`, or `None` when there are not enough.
fn take<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..)?.first_chunk().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datagrams_are_told_apart_without_a_key() {
        assert_eq!(Kind::of(&discovery::request(1, false)), Some(Kind::Discovery));
        assert_eq!(Kind::of(&ping::request(1)), Some(Kind::Ping));
        let mut rtp = [0; 40];
        rtp[..2].copy_from_slice(&[0x80, 0x78]);
        assert_eq!(Kind::of(&rtp), Some(Kind::Rtp));
        rtp[1] = 0x80 | H264;
        assert_eq!(Kind::of(&rtp), Some(Kind::Rtp));
        for kind in [200, 201, 205, 206] {
            rtp[1] = kind;
            assert_eq!(Kind::of(&rtp), Some(Kind::Rtcp));
        }
        assert_eq!(Kind::of(&rtp[..27]), None);
        assert_eq!(Kind::of(&[0; 40]), None);
        assert_eq!(Kind::of(&[]), None);
    }
}
