//! One connection to a voice server: its WebSocket, its packets, its end-to-end encryption.
//!
//! A channel, a private call, a stream sent and a stream watched are the same thing here. It
//! carries encoded frames, and knows neither a sound card nor a codec. When to connect, and to
//! what, is decided by `turbocord-core`, from the events of the main gateway.
//!
//! Not written yet: these are the types and signatures that `turbocord-core` relies on.

#![expect(unused_variables, reason = "bodies are still to come")]

// For the bodies to come.
use davey as _;
use turbocord_rtp as _;

use crate::{Endpoints, Inspector};
use std::{sync::Arc, time::Duration};
use tokio::{runtime::Handle, sync::mpsc};
pub use turbocord_model::voice::SpeakingFlags;
use turbocord_model::{Secret, Snowflake};

/// What to connect to.
#[derive(Clone, Debug)]
pub struct Target {
    /// The guild, the private channel, or the server of a stream.
    pub server: Snowflake,
    pub channel: Snowflake,
    /// Names the encryption group. Another one than expected is refused.
    pub group: u64,
    /// A stage channel: the only place where official Discord may leave a call without
    /// end-to-end encryption. Everywhere else that is refused, whatever the server says.
    pub stage: bool,
    pub access: Access,
}

/// How to be let in: what `VOICE_SERVER_UPDATE` or `STREAM_SERVER_UPDATE` just gave. It serves
/// for one session, and is never kept for another one.
#[derive(Clone, Debug)]
pub struct Access {
    pub user: Snowflake,
    /// From our own voice state.
    pub session: Secret,
    pub token: Secret,
    /// As received, without a scheme. The token only goes to the host of the instance, or to
    /// `*.discord.media` for official Discord: see [`Reason::Misplaced`].
    pub endpoint: String,
}

impl Target {
    pub fn guild(guild: Snowflake, channel: Snowflake, access: Access) -> Self {
        Self { server: guild, channel, group: channel.0, stage: false, access }
    }

    /// In a private channel.
    pub fn call(channel: Snowflake, access: Access) -> Self {
        Self { server: channel, channel, group: channel.0, stage: false, access }
    }

    /// Ours or someone's, with the identifiers of `STREAM_CREATE`. Its group comes just before
    /// its server (U).
    pub fn stream(server: Snowflake, channel: Snowflake, access: Access) -> Self {
        Self { server, channel, group: server.0.wrapping_sub(1), stage: false, access }
    }
}

#[derive(Clone)]
pub struct Options {
    /// Where the frames of the others go.
    pub receiver: Arc<dyn Receive>,
    pub video: VideoUse,
    /// `false` never leaves by UDP, which ignores the proxy of the system: only the tunnel of our
    /// own server is then possible.
    pub udp: bool,
    pub inspector: Option<Arc<dyn Inspector>>,
}

impl Options {
    /// Sound alone.
    pub fn new(receiver: Arc<dyn Receive>) -> Self {
        Self { receiver, video: VideoUse::None, udp: true, inspector: None }
    }
}

/// What to announce when connecting: it cannot change afterwards.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VideoUse {
    #[default]
    None,
    /// Watches a stream, and sends nothing at all.
    Watch,
    /// Watches, and may send a camera in two qualities.
    Camera,
    /// Sends a screen in one quality.
    Screen,
}

/// Is given what the others send, decrypted, straight from the network and without passing
/// through [`VoiceEvent`]s: frames come by the hundreds each second, and a late one is worth
/// nothing. Called from the runtime: it must return at once.
///
/// Only from people of the encryption group, in the order of arrival, which may not be the one of
/// `sequence`.
pub trait Receive: Send + Sync {
    fn sound(&self, frame: SoundFrame<'_>);
    fn video(&self, frame: VideoFrame<'_>) {}
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SoundFrame<'a> {
    pub user: Snowflake,
    /// The sound of a screen, as opposed to a voice.
    pub screen: bool,
    pub ssrc: u32,
    /// Of the packet: gaps are losses.
    pub sequence: u16,
    /// In 1/48000 of a second.
    pub timestamp: u32,
    /// Opus.
    pub data: &'a [u8],
}

/// A whole picture, rebuilt from its packets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VideoFrame<'a> {
    pub user: Snowflake,
    /// In 1/90000 of a second.
    pub timestamp: u32,
    /// Can be shown without the ones before.
    pub keyframe: bool,
    /// H.264, as units separated by start codes.
    pub data: &'a [u8],
}

/// Connects, and stays connected through cuts until dropped or refused. [`VoiceEvent::Closed`]
/// comes last.
pub fn connect(
    rt: &Handle,
    endpoints: &Endpoints,
    target: Target,
    options: Options,
) -> (VoiceHandle, mpsc::Receiver<VoiceEvent>) {
    todo!()
}

/// Few, and none is ever lost: the connection waits for them to be taken.
#[derive(Clone, PartialEq, Debug)]
pub enum VoiceEvent {
    Status(Status),
    /// Everyone connected but us, each time something changes.
    People(Vec<Person>),
    /// What someone sends, before the first frame. For who is talking now, listen to the sound.
    Speaking {
        user: Snowflake,
        flags: SpeakingFlags,
    },
    /// 30 digits that are the same for everybody when nobody listens in, to be compared by
    /// another way. They change with each arrival and departure. `None` without encryption, or
    /// when alone.
    Code(Option<String>),
    /// Someone cannot show our video until its next whole picture.
    KeyframeWanted,
    /// What the network seems to carry, in bits per second, for all we send as video.
    Bitrate(u32),
    Closed(Reason),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Connecting,
    /// Sound goes to whoever is [`PersonState::Ready`].
    Connected {
        /// End to end. `false` only on a stage: to be shown.
        encrypted: bool,
        route: Route,
    },
    /// Cut, and trying by itself. Sound may still pass.
    Reconnecting,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    Udp,
    /// Through a WebSocket of our own server: more delay.
    Tunnel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Person {
    pub user: Snowflake,
    pub state: PersonState,
    /// The size of the video they offer, 0 when they do not say. Nothing of it is received until
    /// [`VoiceHandle::want`].
    pub video: Option<(u32, u32)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PersonState {
    /// Announced by the server, not in the encryption group: neither side hears the other.
    Arriving,
    Ready,
    /// What they send has not been readable for a second. It is being repaired.
    Unreadable,
}

/// Why a connection ended for good, and what to do about it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    /// The handle was dropped.
    Requested,
    /// The session is lost: ask the main gateway for another one, once.
    SessionLost,
    /// By someone, or moved elsewhere: the main gateway tells within a few seconds.
    Disconnected,
    /// The call is over for everybody.
    Ended,
    /// With the code of the server: trying again would give the same.
    Refused(u16),
    /// The server wanted a call without end-to-end encryption.
    Unencrypted,
    /// The endpoint is not of this instance: nothing was sent there.
    Misplaced,
    /// The WebSocket works, but no packet passes, by any route allowed.
    NoRoute,
    /// Nothing answers.
    Unreachable,
}

/// Controls a connection. Dropping it hangs up.
pub struct VoiceHandle {
    _private: (),
}

impl VoiceHandle {
    pub fn sender(&self) -> Sender {
        todo!()
    }

    /// Announces our video, or its end. Only frames of an announced video leave.
    pub fn publish(&self, format: Option<VideoFormat>) {
        todo!()
    }

    /// Says what to receive of someone. Kept for when they come back.
    pub fn want(&self, user: Snowflake, want: Want) {
        todo!()
    }

    /// Their video cannot be shown any more. Requests are grouped.
    pub fn ask_keyframe(&self, user: Snowflake) {
        todo!()
    }

    /// To call when the network changed or the computer woke up: checks the connection at once.
    pub fn poke(&self) {
        todo!()
    }

    pub fn measures(&self) -> Measures {
        todo!()
    }
}

/// Sends our frames, from any thread, without ever waiting. Does not keep the call alive.
///
/// Frames given while nobody could read them are dropped: before the encryption is ready, or
/// while disconnected.
#[derive(Clone)]
pub struct Sender {
    _private: (),
}

impl Sender {
    /// What kind of sound ours is: needed before the first frame, and again when it changes, not
    /// at each word. Said again by itself after a cut.
    pub fn speaking(&self, flags: SpeakingFlags) {
        todo!()
    }

    /// `timestamp` in 1/48000 of a second. What is given is what is sent: the frames of silence
    /// before a pause come from the engine.
    pub fn sound(&self, timestamp: u32, opus: &[u8]) {
        todo!()
    }

    /// A whole picture. `layer` 0 is the best quality.
    pub fn video(&self, layer: u8, frame: Picture<'_>) {
        todo!()
    }
}

/// A picture of ours, encoded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Picture<'a> {
    /// In 1/90000 of a second.
    pub timestamp: u32,
    pub keyframe: bool,
    /// As in [`VideoFrame`].
    pub data: &'a [u8],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VideoFormat {
    pub width: u32,
    pub height: u32,
    pub framerate: u32,
    /// The most it will use, in bits per second.
    pub bitrate: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Want {
    pub sound: bool,
    /// The quality of the video, from 0 for nothing to 100.
    pub video: u8,
    /// How large it is shown.
    pub pixels: u32,
}

impl Default for Want {
    /// Heard, not seen.
    fn default() -> Self {
        Self { sound: true, video: 0, pixels: 0 }
    }
}

/// Measures of a connection, kept through cuts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Measures {
    /// Time a packet takes to go and come back.
    pub latency: Option<Duration>,
    pub packets_sent: u64,
    pub packets_received: u64,
    /// Never arrived.
    pub packets_lost: u64,
    /// Arrived, and could not be decrypted.
    pub unreadable: u64,
    pub bytes_sent: u64,
    pub bytes_received: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_of_call_names_its_group() {
        let access = Access {
            user: Snowflake(1),
            session: Secret::new("session"),
            token: Secret::new("token"),
            endpoint: "chat.example.org/voice".into(),
        };
        let channel = Target::guild(Snowflake(10), Snowflake(20), access.clone());
        assert_eq!((channel.server, channel.group), (Snowflake(10), 20));
        let call = Target::call(Snowflake(20), access.clone());
        assert_eq!((call.server, call.group), (Snowflake(20), 20));
        let stream = Target::stream(Snowflake(30), Snowflake(31), access);
        assert_eq!((stream.server, stream.group), (Snowflake(30), 29));
        let printed = format!("{stream:?}");
        assert!(!printed.contains("token\"") && !printed.contains("session\""), "{printed}");
    }
}
