//! What client and server say to each other over the WebSocket of a call: version 8 of the voice
//! gateway, and the messages of its end-to-end encryption (DAVE).
//!
//! JSON is read as everywhere in this crate: what is unknown is ignored, what is absent takes its
//! default. **(U)** marks what is only known from unofficial documentation. Lists and numbers come
//! as they were sent: whoever uses them sets the limits.

use crate::{
    Secret, Snowflake,
    entity::{null_default, wire_flags},
};
use bitflags::bitflags;
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, IgnoredAny},
    ser::SerializeMap,
};
use serde_json::value::RawValue;
use std::{borrow::Cow, collections::BTreeMap, fmt};

/// The version to ask for: `wss://{endpoint}?v=8`.
pub const VERSION: u8 = 8;
/// The only version of the encryption there is. 0 stands for none.
pub const DAVE_VERSION: u16 = 1;

/// Why the server closed the WebSocket. Any other code, or none, calls for a resume.
pub mod close {
    pub const UNKNOWN_OPCODE: u16 = 4001;
    pub const DECODE_ERROR: u16 = 4002;
    pub const NOT_AUTHENTICATED: u16 = 4003;
    /// The voice token is wrong.
    pub const AUTHENTICATION_FAILED: u16 = 4004;
    pub const ALREADY_AUTHENTICATED: u16 = 4005;
    /// Ask the main gateway for another session.
    pub const SESSION_INVALID: u16 = 4006;
    pub const SESSION_TIMED_OUT: u16 = 4009;
    pub const SERVER_NOT_FOUND: u16 = 4011;
    pub const UNKNOWN_PROTOCOL: u16 = 4012;
    /// Disconnected by someone, or moved: the main gateway tells which.
    pub const DISCONNECTED: u16 = 4014;
    /// To be resumed.
    pub const SERVER_CRASHED: u16 = 4015;
    pub const UNKNOWN_MODE: u16 = 4016;
    /// End-to-end encryption is required.
    pub const ENCRYPTION_REQUIRED: u16 = 4017;
    pub const BAD_REQUEST: u16 = 4020;
    pub const RATE_LIMITED: u16 = 4021;
    /// Over for everybody: the channel is gone, or the call has ended.
    pub const CALL_ENDED: u16 = 4022;
}

// ---- Reading and writing ----------------------------------------------------

/// Numbers written as `5`, `5.0` or `null`, depending on the server.
fn number<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    // Out of range, a float goes to the nearest bound.
    Ok(Option::<f64>::deserialize(d)?.unwrap_or_default() as u32)
}

fn is_zero(number: &u32) -> bool {
    *number == 0
}

#[derive(Deserialize)]
struct Raw<'a> {
    op: u8,
    #[serde(borrow, default)]
    d: Option<&'a RawValue>,
    #[serde(default)]
    seq: Option<u32>,
}

#[derive(Serialize)]
struct Framed<T> {
    op: u8,
    d: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    seq: Option<u16>,
}

macro_rules! messages {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $variant:ident($t:ty) = $op:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, PartialEq, Debug)]
        pub enum $name {
            $($(#[$vm])* $variant($t),)+
            /// One this version does nothing with.
            Unknown(u8),
        }

        impl $name {
            pub const fn op(&self) -> u8 {
                match self { $(Self::$variant(_) => $op,)+ Self::Unknown(op) => *op }
            }

            fn read(raw: &Raw) -> serde_json::Result<Self> {
                let d = raw.d.map_or("null", RawValue::get);
                Ok(match raw.op {
                    $($op => Self::$variant(serde_json::from_str(d)?),)+
                    op => Self::Unknown(op),
                })
            }

            fn write(&self, seq: Option<u16>) -> serde_json::Result<String> {
                let op = self.op();
                match self {
                    $(Self::$variant(d) => serde_json::to_string(&Framed { op, d, seq }),)+
                    Self::Unknown(_) => serde_json::to_string(&Framed { op, d: (), seq }),
                }
            }
        }
    };
}

messages! {
    /// From the client.
    ClientMessage {
        Identify(Identify) = 0,
        /// Once in a session, even after a resume: a second one ends it.
        SelectProtocol(SelectProtocol) = 1,
        Heartbeat(Heartbeat) = 3,
        /// Before the first sound, and when the kind of sound changes.
        Speaking(Speaking) = 5,
        Resume(Resume) = 7,
        /// (U)
        Video(Video) = 12,
        /// The codecs we understand changed (U).
        SessionUpdate(Codecs) = 14,
        /// Replaces the ones sent before.
        Wants(Wants) = 15,
        TransitionReady(Transition) = 23,
        /// The commit or the welcome of this transition could not be used.
        InvalidCommit(Transition) = 31,
    }
}

messages! {
    /// From the server.
    ServerMessage {
        Ready(Ready) = 2,
        /// It wants a heartbeat now (U).
        HeartbeatNow(Nothing) = 3,
        SessionDescription(SessionDescription) = 4,
        Speaking(Speaking) = 5,
        HeartbeatAck(HeartbeatAck) = 6,
        Hello(Hello) = 8,
        /// What was missed follows.
        Resumed(Nothing) = 9,
        ClientsConnect(ClientsConnect) = 11,
        /// (U)
        Video(Video) = 12,
        ClientDisconnect(ClientDisconnect) = 13,
        /// The codec to send changed (U).
        SessionUpdate(SessionUpdate) = 14,
        /// What others want of our video, by our own SSRCs (U).
        Wants(Wants) = 15,
        PrepareTransition(PrepareTransition) = 21,
        ExecuteTransition(Transition) = 22,
        PrepareEpoch(PrepareEpoch) = 24,
    }
}

impl ClientMessage {
    pub fn parse(text: &str) -> serde_json::Result<Self> {
        Self::read(&serde_json::from_str(text)?)
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        self.write(None)
    }
}

impl ServerMessage {
    /// With its sequence number, to be repeated in heartbeats and in a resume.
    pub fn parse(text: &str) -> serde_json::Result<(Self, Option<u32>)> {
        let raw: Raw = serde_json::from_str(text)?;
        Ok((Self::read(&raw)?, raw.seq))
    }

    /// Those with a number share their count with [`DaveEvent`], and are kept for a resume. The
    /// answers to a client have none: operations 2, 4, 6, 8 and 9.
    pub fn to_json(&self, sequence: Option<u16>) -> serde_json::Result<String> {
        self.write(sequence)
    }
}

// ---- Connection -------------------------------------------------------------

/// No content that matters. Written as `null`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Nothing;

impl Serialize for Nothing {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_unit()
    }
}

impl<'de> Deserialize<'de> for Nothing {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        IgnoredAny::deserialize(d).map(|_| Self)
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Hello {
    pub v: u8,
    /// In milliseconds.
    #[serde(deserialize_with = "number")]
    pub heartbeat_interval: u32,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Heartbeat {
    /// Any number, which comes back in the answer.
    pub t: u64,
    /// The last sequence number received, -1 before the first one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq_ack: Option<i64>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HeartbeatAck {
    pub t: u64,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Identify {
    /// The guild, the private channel of a call, or the `rtc_server_id` of a stream.
    pub server_id: Snowflake,
    /// Never required by our server (U).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<Snowflake>,
    pub user_id: Snowflake,
    /// The one of the main gateway, from our own voice state.
    pub session_id: Secret,
    pub token: Secret,
    /// Whether this connection carries video (U).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub video: bool,
    /// The qualities we could send (U).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub streams: Vec<Stream>,
    /// Absent, it stands for no encryption, which is refused.
    #[serde(deserialize_with = "null_default")]
    pub max_dave_protocol_version: u16,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Resume {
    pub server_id: Snowflake,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<Snowflake>,
    pub session_id: Secret,
    pub token: Secret,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq_ack: Option<i64>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ready {
    /// Of our sound.
    pub ssrc: u32,
    pub ip: String,
    pub port: u16,
    /// Names of the ways to seal packets.
    #[serde(deserialize_with = "null_default")]
    pub modes: Vec<String>,
    /// The SSRCs given to the qualities we offered (U).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub streams: Vec<Stream>,
    /// Ours only: what `turbocord-server` can do beyond Discord. Nothing of it may be used, nor
    /// mentioned, without this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turbocord: Option<Extras>,
}

/// What only `turbocord-server` can do.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Extras {
    /// The answer to a discovery holds a proof, to be repeated in [`ProtocolData::proof`].
    pub proof: bool,
    /// Where UDP is blocked, the same datagrams go through `{endpoint}/tunnel`, discovery
    /// included: a WebSocket whose first message is this text, and each one after it a datagram.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel_token: Option<Secret>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SelectProtocol {
    /// `udp` here, `webrtc` in browsers.
    pub protocol: String,
    pub data: ProtocolData,
    /// Without any, the server expects Opus alone (U).
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub codecs: Vec<Codec>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtocolData {
    /// Ours, as discovery tells.
    pub address: String,
    pub port: u16,
    pub mode: String,
    /// Only when [`Extras::proof`] asks for it. In hexadecimal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
}

/// (U)
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Codec {
    /// `opus`, `H264`, `VP8`, `VP9`, `H265` or `AV1`.
    pub name: String,
    /// `audio` or `video`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The lowest is preferred. Multiples of 1000.
    pub priority: u32,
    pub payload_type: u8,
    /// Of the packets sent again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtx_payload_type: Option<u8>,
    pub encode: bool,
    pub decode: bool,
}

impl Codec {
    pub const H264: &str = "H264";

    /// What we can send and receive, H.264 being the only video, with the types of its packets and
    /// of those sent again.
    pub fn ours(opus: u8, h264: u8, repair: u8) -> Vec<Self> {
        let sound = Self {
            name: "opus".into(),
            kind: "audio".into(),
            priority: 1000,
            payload_type: opus,
            ..Default::default()
        };
        let video = Self {
            name: Self::H264.into(),
            kind: "video".into(),
            priority: 1000,
            payload_type: h264,
            rtx_payload_type: Some(repair),
            ..Default::default()
        };
        vec![sound, video]
    }
}

impl Default for Codec {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: String::new(),
            priority: 0,
            payload_type: 0,
            rtx_payload_type: None,
            encode: true,
            decode: true,
        }
    }
}

/// (U)
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Codecs {
    #[serde(deserialize_with = "null_default")]
    pub codecs: Vec<Codec>,
}

/// The `secret_key` of a session. Never printed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretKey(pub [u8; 32]);

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey([redacted])")
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionDescription {
    pub mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret_key: Option<SecretKey>,
    /// 0 when the call is not encrypted end to end.
    #[serde(deserialize_with = "null_default")]
    pub dave_protocol_version: u16,
    /// The codec to send. Others may send another one (U).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_session_id: Option<String>,
    /// How often to send a whole picture, in milliseconds (U). 0: only when asked.
    #[serde(deserialize_with = "number", skip_serializing_if = "is_zero")]
    pub keyframe_interval: u32,
}

/// (U)
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_session_id: Option<String>,
    #[serde(deserialize_with = "number", skip_serializing_if = "is_zero")]
    pub keyframe_interval: u32,
}

// ---- People, sound and video ------------------------------------------------

bitflags! {
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub struct SpeakingFlags: u32 {
        const MICROPHONE = 1 << 0;
        /// The sound of a shared screen: nobody is shown as speaking.
        const SCREEN = 1 << 1;
        /// Others are lowered.
        const PRIORITY = 1 << 2;
        const _ = !0;
    }
}
wire_flags!(SpeakingFlags);

/// Ties an SSRC to a person, and tells what kind of sound it is. Whether they talk right now is
/// better told by the packets.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Speaking {
    pub speaking: SpeakingFlags,
    pub ssrc: u32,
    /// From the server only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Snowflake>,
    /// From the client only: 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay: Option<u32>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientsConnect {
    #[serde(deserialize_with = "null_default")]
    pub user_ids: Vec<Snowflake>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientDisconnect {
    pub user_id: Snowflake,
}

/// What a person sends as video (U). To be sent once, even empty, before any video is sent or
/// received: Discord closes the connection otherwise.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Video {
    /// From the server only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub audio_ssrc: u32,
    /// The best quality, 0 when there is no video.
    #[serde(deserialize_with = "null_default")]
    pub video_ssrc: u32,
    /// From the client only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtx_ssrc: Option<u32>,
    /// Every quality. Empty when there is no video.
    #[serde(deserialize_with = "null_default")]
    pub streams: Vec<Stream>,
}

/// One quality of a video (U).
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stream {
    /// `video`, or `screen` when offered.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The quality as text: `100`, `50`.
    pub rid: String,
    #[serde(deserialize_with = "null_default")]
    pub quality: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssrc: Option<u32>,
    /// Of the packets sent again. When absent, the number after `ssrc`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rtx_ssrc: Option<u32>,
    /// In bits per second. Never told by the server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_bitrate: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_framerate: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_resolution: Option<Resolution>,
}

/// (U)
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Resolution {
    /// `fixed`, or `source` with a size of 0.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(deserialize_with = "number")]
    pub width: u32,
    #[serde(deserialize_with = "number")]
    pub height: u32,
}

/// The quality wanted of each SSRC, from 0 (nothing) to 100. Sound only knows these two.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Wants {
    /// For those that are not listed. Everything is sent by default.
    pub any: Option<u8>,
    /// The same, for the videos alone. Ours only: between the moment someone turns a camera on and
    /// the one where their viewers answer, it would otherwise be sent to everybody. Never said to
    /// Discord.
    pub any_video: Option<u8>,
    pub streams: BTreeMap<u32, u8>,
    /// How large each one is shown, in pixels (U).
    pub pixels: BTreeMap<u32, u32>,
}

impl Wants {
    /// SSRCs remembered of one message: more than two channels full of people with a camera.
    pub const MAX: usize = 256;

    pub fn quality(&self, ssrc: u32) -> u8 {
        self.streams.get(&ssrc).copied().or(self.any).unwrap_or(100)
    }

    /// The same, for the SSRC of a video.
    pub fn video_quality(&self, ssrc: u32) -> u8 {
        self.streams.get(&ssrc).copied().or(self.any_video).or(self.any).unwrap_or(100)
    }
}

impl Serialize for Wants {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(None)?;
        if let Some(any) = self.any {
            map.serialize_entry("any", &any)?;
        }
        if let Some(any) = self.any_video {
            map.serialize_entry("any_video", &any)?;
        }
        for (ssrc, quality) in &self.streams {
            map.serialize_entry(ssrc, quality)?;
        }
        if !self.pixels.is_empty() {
            map.serialize_entry("pixelCounts", &self.pixels)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Wants {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        /// The entries of an object whose keys are SSRCs, up to the limit.
        #[derive(Default)]
        struct Pixels(BTreeMap<u32, u32>);
        struct Fields;
        struct Counts;

        impl<'de> de::Visitor<'de> for Counts {
            type Value = Pixels;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("numbers of pixels by SSRC")
            }
            fn visit_unit<E>(self) -> Result<Pixels, E> {
                Ok(Pixels::default())
            }
            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Pixels, A::Error> {
                let mut found = Pixels::default();
                while let Some((key, count)) = map.next_entry::<Cow<str>, Option<f64>>()? {
                    if let (Ok(ssrc), Some(count), true) = (key.parse(), count, found.0.len() < Wants::MAX) {
                        found.0.insert(ssrc, count as u32);
                    }
                }
                Ok(found)
            }
        }
        impl<'de> Deserialize<'de> for Pixels {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                d.deserialize_any(Counts)
            }
        }
        impl<'de> de::Visitor<'de> for Fields {
            type Value = Wants;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("qualities by SSRC")
            }
            fn visit_unit<E>(self) -> Result<Wants, E> {
                Ok(Wants::default())
            }
            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Wants, A::Error> {
                let mut wants = Wants::default();
                let quality = |n: Option<f64>| n.map(|n| n.clamp(0., 100.) as u8);
                while let Some(key) = map.next_key::<Cow<str>>()? {
                    if key == "any" {
                        wants.any = quality(map.next_value()?);
                    } else if key == "any_video" {
                        wants.any_video = quality(map.next_value()?);
                    } else if key == "pixelCounts" {
                        wants.pixels = map.next_value::<Pixels>()?.0;
                    } else if let Ok(ssrc) = key.parse() {
                        if let (Some(n), true) = (quality(map.next_value()?), wants.streams.len() < Wants::MAX) {
                            wants.streams.insert(ssrc, n);
                        }
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(wants)
            }
        }
        d.deserialize_any(Fields)
    }
}

// ---- End-to-end encryption --------------------------------------------------

/// A change of keys: prepared by everybody, then executed by all at once.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Transition {
    pub transition_id: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PrepareTransition {
    /// 0 is executed at once: someone is alone.
    pub transition_id: u16,
    pub protocol_version: u16,
}

/// The group changes as a whole. With epoch 1, everybody makes a new one and sends another
/// [`DaveCommand::KeyPackage`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PrepareEpoch {
    pub protocol_version: u16,
    pub epoch: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transition_id: Option<u16>,
}

/// Binary messages of the server: `u16 sequence, u8 operation, content`. The content is MLS, as
/// it goes to and comes from the library: it is not looked at here, and never printed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DaveEvent<'a> {
    /// 25: who may propose arrivals and departures, the server itself.
    ExternalSender(&'a [u8]),
    /// 27: proposals to add to those already there, or references of those withdrawn. `list` is an
    /// MLS vector, its length included.
    Proposals { revoke: bool, list: &'a [u8] },
    /// 29: the commit that wins, to those who were there.
    Commit { transition: u16, commit: &'a [u8] },
    /// 30: to those who arrive.
    Welcome { transition: u16, welcome: &'a [u8] },
    /// One this version does nothing with, whose sequence number still counts.
    Unknown(u8),
}

/// Binary messages of the client: `u8 operation, content`.
#[derive(Clone, PartialEq, Eq)]
pub enum DaveCommand<'a> {
    /// 26: a bare KeyPackage, not the MLSMessage that the specification mentions.
    KeyPackage(Cow<'a, [u8]>),
    /// 28: a commit, then the welcome that goes with it if any, one after the other.
    CommitWelcome(Cow<'a, [u8]>),
    Unknown(u8),
}

impl<'a> DaveEvent<'a> {
    /// `None` for a damaged message.
    pub fn read(message: &'a [u8]) -> Option<(u16, Self)> {
        let ([a, b, op], content) = message.split_first_chunk()?;
        let with_transition = || {
            let (id, content) = content.split_first_chunk()?;
            Some((u16::from_be_bytes(*id), content))
        };
        let event = match op {
            25 => Self::ExternalSender(content),
            27 => {
                let (kind, list) = content.split_first()?;
                let revoke = match kind {
                    0 => false,
                    1 => true,
                    _ => return None,
                };
                Self::Proposals { revoke, list }
            }
            29 => with_transition().map(|(transition, commit)| Self::Commit { transition, commit })?,
            30 => with_transition().map(|(transition, welcome)| Self::Welcome { transition, welcome })?,
            op => Self::Unknown(*op),
        };
        Some((u16::from_be_bytes([*a, *b]), event))
    }

    pub fn to_bytes(&self, sequence: u16) -> Vec<u8> {
        let sequence = sequence.to_be_bytes();
        match self {
            Self::ExternalSender(content) => [&sequence, &[25][..], content].concat(),
            Self::Proposals { revoke, list } => [&sequence, &[27, u8::from(*revoke)][..], list].concat(),
            Self::Commit { transition, commit } => [&sequence, &[29][..], &transition.to_be_bytes(), commit].concat(),
            Self::Welcome { transition, welcome } => {
                [&sequence, &[30][..], &transition.to_be_bytes(), welcome].concat()
            }
            Self::Unknown(op) => [&sequence, &[*op][..]].concat(),
        }
    }
}

impl<'a> DaveCommand<'a> {
    pub fn commit(commit: &[u8], welcome: Option<&[u8]>) -> Self {
        Self::CommitWelcome([commit, welcome.unwrap_or_default()].concat().into())
    }

    /// `None` for an empty message.
    pub fn read(message: &'a [u8]) -> Option<Self> {
        let (op, content) = message.split_first()?;
        Some(match op {
            26 => Self::KeyPackage(content.into()),
            28 => Self::CommitWelcome(content.into()),
            op => Self::Unknown(*op),
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        match self {
            Self::KeyPackage(content) => [&[26][..], content].concat(),
            Self::CommitWelcome(content) => [&[28][..], content].concat(),
            Self::Unknown(op) => vec![*op],
        }
    }
}

impl fmt::Debug for DaveEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExternalSender(b) => write!(f, "ExternalSender({} bytes)", b.len()),
            Self::Proposals { revoke, list } => write!(f, "Proposals(revoke: {revoke}, {} bytes)", list.len()),
            Self::Commit { transition, commit } => write!(f, "Commit({transition}, {} bytes)", commit.len()),
            Self::Welcome { transition, welcome } => write!(f, "Welcome({transition}, {} bytes)", welcome.len()),
            Self::Unknown(op) => write!(f, "Unknown({op})"),
        }
    }
}

impl fmt::Debug for DaveCommand<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyPackage(b) => write!(f, "KeyPackage({} bytes)", b.len()),
            Self::CommitWelcome(b) => write!(f, "CommitWelcome({} bytes)", b.len()),
            Self::Unknown(op) => write!(f, "Unknown({op})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// Reads an example of a client, and checks that nothing of it is lost when written.
    fn client(example: Value) -> ClientMessage {
        let message = ClientMessage::parse(&example.to_string()).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&message.to_json().unwrap()).unwrap(), example);
        message
    }

    fn server(example: Value) -> ServerMessage {
        let (message, sequence) = ServerMessage::parse(&example.to_string()).unwrap();
        let written = message.to_json(sequence.map(|s| s as u16)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&written).unwrap(), example);
        message
    }

    /// The examples of the official documentation.
    #[test]
    fn examples_of_a_client() {
        let ClientMessage::Identify(identify) = client(json!({ "op": 0, "d": {
            "server_id": "41771983423143937", "user_id": "104694319306248192", "session_id": "my_session_id",
            "token": "my_token", "max_dave_protocol_version": 1 } }))
        else {
            panic!()
        };
        assert_eq!((identify.max_dave_protocol_version, identify.token.expose()), (DAVE_VERSION, "my_token"));
        assert!(!format!("{identify:?}").contains("my_"));

        let ClientMessage::SelectProtocol(select) = client(json!({ "op": 1, "d": { "protocol": "udp",
            "data": { "address": "127.0.0.1", "port": 1337, "mode": "aead_aes256_gcm_rtpsize" } } }))
        else {
            panic!()
        };
        assert_eq!((select.data.port, select.data.proof), (1337, None));

        client(json!({ "op": 3, "d": { "t": 1501184119561u64, "seq_ack": 10 } }));
        let ClientMessage::Speaking(s) = client(json!({ "op": 5, "d": { "speaking": 5, "delay": 0, "ssrc": 1 } }))
        else {
            panic!()
        };
        assert_eq!(s.speaking, SpeakingFlags::MICROPHONE | SpeakingFlags::PRIORITY);
        let resume = client(json!({ "op": 7, "d": { "server_id": "41771983423143937", "session_id": "my_session_id",
            "token": "my_token", "seq_ack": 10 } }));
        assert!(!format!("{resume:?}").contains("my_"));
        let ClientMessage::Wants(wants) = client(json!({ "op": 15, "d": { "any": 100, "2": 0 } })) else { panic!() };
        assert_eq!((wants.quality(2), wants.quality(3)), (0, 100));
        assert_eq!(client(json!({ "op": 23, "d": { "transition_id": 7 } })).op(), 23);
        assert_eq!(client(json!({ "op": 31, "d": { "transition_id": 7 } })).op(), 31);
    }

    #[test]
    fn examples_of_a_server() {
        let hello = server(json!({ "op": 8, "d": { "heartbeat_interval": 41250, "v": 8 } }));
        assert_eq!(hello, ServerMessage::Hello(Hello { v: 8, heartbeat_interval: 41250 }));
        let ServerMessage::Ready(ready) = server(json!({ "op": 2, "d": { "ssrc": 1, "ip": "127.0.0.1", "port": 1234,
            "modes": ["aead_aes256_gcm_rtpsize", "aead_xchacha20_poly1305_rtpsize"] } }))
        else {
            panic!()
        };
        assert_eq!((ready.modes.len(), ready.turbocord), (2, None));
        let key: Vec<u8> = (200..232).collect();
        let ServerMessage::SessionDescription(session) = server(json!({ "op": 4, "d": {
            "mode": "aead_aes256_gcm_rtpsize", "secret_key": key, "dave_protocol_version": 1 } }))
        else {
            panic!()
        };
        assert!(!format!("{session:?}").contains("20"), "{session:?}");
        assert_eq!(session.secret_key.unwrap().0[31], 231);
        let speaking = server(json!({ "op": 5, "d": { "speaking": 1, "ssrc": 2, "user_id": "104694319306248192" } }));
        assert!(matches!(speaking, ServerMessage::Speaking(s) if s.user_id == Some(Snowflake(104694319306248192))));
        server(json!({ "op": 6, "d": { "t": 1501184119561u64 } }));
        assert_eq!(server(json!({ "op": 9, "d": null })), ServerMessage::Resumed(Nothing));
        // "Example Message With Sequence Number".
        server(json!({ "op": 5, "d": { "speaking": 0, "delay": 0, "ssrc": 110 }, "seq": 10 }));
        assert_eq!(ServerMessage::parse(r#"{"op":9,"d":null,"seq":70000}"#).unwrap().1, Some(70_000));
        for (op, d) in [
            (21, json!({ "transition_id": 0, "protocol_version": 1 })),
            (22, json!({ "transition_id": 9 })),
            (24, json!({ "protocol_version": 1, "epoch": 1 })),
        ] {
            assert_eq!(server(json!({ "op": op, "d": d, "seq": 1 })).op(), op);
        }
    }

    /// The examples of the unofficial documentation.
    #[test]
    fn video_and_people() {
        let ClientMessage::Identify(identify) = client(json!({ "op": 0, "d": {
            "server_id": "41771983423143937", "channel_id": "127121515262115840", "user_id": "104694319306248192",
            "session_id": "30f32c5d54ae86130fc4a215c7474263", "token": "66d29164ee8cd919", "video": true,
            "streams": [{ "type": "video", "rid": "100", "quality": 100 }, { "type": "video", "rid": "50", "quality": 50 }],
            "max_dave_protocol_version": 1 } }))
        else {
            panic!()
        };
        assert!(identify.video && identify.streams.len() == 2);
        let stream =
            json!({ "type": "video", "ssrc": 12872, "rtx_ssrc": 12873, "rid": "50", "quality": 50, "active": false });
        server(json!({ "op": 2, "d": { "ssrc": 12871, "ip": "127.0.0.1", "port": 1234,
            "modes": ["aead_aes256_gcm_rtpsize"], "streams": [stream] } }));
        let ClientMessage::SelectProtocol(select) = ClientMessage::parse(
            r#"{"op":1,"d":{"protocol":"udp","data":{"address":"127.0.0.1","port":1337,"mode":"aead_aes256_gcm_rtpsize"},
                "codecs":[{"name":"opus","type":"audio","priority":1000,"payload_type":120},
                {"name":"H264","type":"video","priority":2000,"payload_type":103,"rtx_payload_type":104,"encode":false}],
                "rtc_connection_id":"d6b92f64-40df-48eb-8bce-7facb043149a","experiments":["fixed_keyframe_interval"]}}"#,
        )
        .unwrap() else {
            panic!()
        };
        assert!(select.codecs[0].encode && !select.codecs[1].encode && select.codecs[1].decode);
        let size = json!({ "type": "source", "width": 0, "height": 0 });
        // An H.264 decoder alone, then what is to be sent from now on.
        client(json!({ "op": 14, "d": { "codecs": [{ "name": "H264", "type": "video", "priority": 1000,
            "payload_type": 103, "rtx_payload_type": 104, "encode": false, "decode": true }] } }));
        let change = json!({ "op": 14, "d": { "video_codec": "H264", "keyframe_interval": 5000 }, "seq": 2 });
        let ServerMessage::SessionUpdate(change) = server(change) else { panic!() };
        assert_eq!((change.video_codec.as_deref(), change.keyframe_interval), (Some("H264"), 5000));
        client(json!({ "op": 12, "d": { "audio_ssrc": 13959, "video_ssrc": 13960, "rtx_ssrc": 13961, "streams": [{
            "type": "video", "rid": "100", "ssrc": 13960, "active": true, "quality": 100, "rtx_ssrc": 13961,
            "max_bitrate": 9000000, "max_framerate": 60, "max_resolution": size }] } }));
        let ServerMessage::Video(video) = server(json!({ "op": 12, "d": { "user_id": "852892297661906993",
            "audio_ssrc": 13959, "video_ssrc": 13960, "streams": [{ "ssrc": 13960, "rtx_ssrc": 13961, "rid": "100",
            "quality": 100, "max_resolution": size, "max_framerate": 60, "active": true }] } }))
        else {
            panic!()
        };
        assert_eq!(video.streams[0].rtx_ssrc, Some(13961));
        server(json!({ "op": 11, "d": { "user_ids": ["852892297661906993"] }, "seq": 3 }));
        server(json!({ "op": 13, "d": { "user_id": "852892297661906993" }, "seq": 4 }));
        // Ours: videos apart from sounds.
        let ours = Wants { any: Some(100), any_video: Some(0), streams: [(7, 60)].into(), ..Default::default() };
        let written = ClientMessage::Wants(ours.clone()).to_json().unwrap();
        assert_eq!(written, r#"{"op":15,"d":{"any":100,"any_video":0,"7":60}}"#);
        assert_eq!(ClientMessage::parse(&written).unwrap(), ClientMessage::Wants(ours.clone()));
        assert_eq!((ours.quality(8), ours.video_quality(8), ours.video_quality(7)), (100, 0, 60));
        assert_eq!(Wants { any: Some(40), ..Default::default() }.video_quality(8), 40);
        let wants = r#"{"op":15,"d":{"8964":100,"any":50,"pixelCounts":{"8964":1189844.5769597634}}}"#;
        let ClientMessage::Wants(wants) = ClientMessage::parse(wants).unwrap() else { panic!() };
        assert_eq!((wants.quality(8964), wants.quality(1), wants.pixels[&8964]), (100, 50, 1189844));
    }

    #[test]
    fn what_is_unknown_or_absent_is_tolerated() {
        let (message, _) = ServerMessage::parse(r#"{"op":18,"d":{"user_id":"852892297661906993","flags":3}}"#).unwrap();
        assert_eq!(message, ServerMessage::Unknown(18));
        assert_eq!(ClientMessage::parse(r#"{"op":16,"d":{}}"#).unwrap(), ClientMessage::Unknown(16));
        // A float, as some versions of the gateway send.
        let hello = r#"{"op":8,"d":{"heartbeat_interval":13750.0,"new":[1]},"other":true}"#;
        let (ServerMessage::Hello(hello), None) = ServerMessage::parse(hello).unwrap() else { panic!() };
        assert_eq!(hello.heartbeat_interval, 13750);
        let odd = r#"{"op":4,"d":{"mode":"m","dave_protocol_version":null,"video_codec":null}}"#;
        let (ServerMessage::SessionDescription(session), _) = ServerMessage::parse(odd).unwrap() else { panic!() };
        assert_eq!((session.dave_protocol_version, session.secret_key), (0, None));
        assert!(ServerMessage::parse(r#"{"op":4,"d":{"secret_key":[1,2]}}"#).is_err());
        assert!(ServerMessage::parse("").is_err() && ServerMessage::parse("[]").is_err());
        let odd = r#"{"op":15,"d":{"any":null,"7":250,"8":-1,"x":{},"pixelCounts":{"7":-3,"y":1,"8":null}}}"#;
        let ClientMessage::Wants(wants) = ClientMessage::parse(odd).unwrap() else { panic!() };
        assert_eq!((wants.quality(7), wants.quality(8), wants.quality(9)), (100, 0, 100));
        assert_eq!(wants.pixels, BTreeMap::from([(7, 0)]));
    }

    #[test]
    fn long_lists_of_wants_are_cut() {
        let long: BTreeMap<u32, u8> = (0..2000).map(|ssrc| (ssrc, 1)).collect();
        let text = json!({ "op": 15, "d": long }).to_string();
        let ClientMessage::Wants(wants) = ClientMessage::parse(&text).unwrap() else { panic!() };
        assert_eq!(wants.streams.len(), Wants::MAX);
    }

    #[test]
    fn what_only_our_server_offers_is_apart() {
        let extras = json!({ "proof": true, "tunnel_token": "secret-one" });
        let ready =
            server(json!({ "op": 2, "d": { "ssrc": 1, "ip": "::1", "port": 443, "modes": [], "turbocord": extras } }));
        assert!(!format!("{ready:?}").contains("secret-one"));
        client(json!({ "op": 1, "d": { "protocol": "udp", "data": { "address": "::1", "port": 1, "mode": "m",
            "proof": "00" } } }));
    }

    #[test]
    fn encryption_messages_survive_a_round_trip() {
        for (event, start) in [
            (DaveEvent::ExternalSender(&[7, 8]), &[0x12, 0x34, 25, 7, 8][..]),
            (DaveEvent::Proposals { revoke: false, list: &[1, 9] }, &[0x12, 0x34, 27, 0, 1, 9]),
            (DaveEvent::Proposals { revoke: true, list: &[] }, &[0x12, 0x34, 27, 1]),
            (DaveEvent::Commit { transition: 258, commit: &[5] }, &[0x12, 0x34, 29, 1, 2, 5]),
            (DaveEvent::Welcome { transition: 1, welcome: &[6] }, &[0x12, 0x34, 30, 0, 1, 6]),
            (DaveEvent::Unknown(99), &[0x12, 0x34, 99]),
        ] {
            assert_eq!(event.to_bytes(0x1234), start);
            assert_eq!(DaveEvent::read(start), Some((0x1234, event)));
        }
        for damaged in [&[][..], &[0, 1], &[0, 1, 27], &[0, 1, 27, 2], &[0, 1, 29, 0], &[0, 1, 30]] {
            assert_eq!(DaveEvent::read(damaged), None, "{damaged:?}");
        }
        let commit = DaveCommand::commit(&[1, 2], Some(&[3]));
        assert_eq!(commit.to_bytes(), [28, 1, 2, 3]);
        assert_eq!(DaveCommand::read(&[28, 1, 2, 3]), Some(commit));
        assert_eq!(DaveCommand::commit(&[1], None).to_bytes(), [28, 1]);
        assert_eq!(DaveCommand::read(&[26, 4]), Some(DaveCommand::KeyPackage([4].as_slice().into())));
        assert_eq!(DaveCommand::read(&[]), None);
        // Only sizes are printed.
        assert_eq!(format!("{:?}", DaveEvent::ExternalSender(&[77, 78])), "ExternalSender(2 bytes)");
        assert_eq!(format!("{:?}", DaveCommand::commit(&[77], None)), "CommitWelcome(1 bytes)");
    }
}
