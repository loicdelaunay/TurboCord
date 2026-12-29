//! One connection to a voice server: its WebSocket, its packets, its end-to-end encryption.
//!
//! A channel, a private call, a stream sent and a stream watched are the same thing here. It
//! carries encoded frames, and knows neither a sound card nor a codec. When to connect, and to
//! what, is decided by `turbocord-core`, from the events of the main gateway.
//!
//! Where UDP is blocked, the packets go through another WebSocket of our own server.
//!
//! Video goes the same way, in H.264: [`show`] is what we send, [`watch`] what we receive. Its types
//! are those of `turbocord-video`, field for field.

mod driver;
mod group;
mod link;
mod path;
mod show;
mod tunnel;
mod watch;

use crate::{Endpoints, Inspector};
use driver::Driver;
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc},
};
pub use turbocord_model::voice::SpeakingFlags;
use turbocord_model::{Secret, Snowflake};

/// Events waiting for the application.
const QUEUE: usize = 64;
/// Frames of ours waiting to leave: a third of a second, beyond which they are late anyway.
const FRAMES: usize = 16;
/// Pictures of ours waiting for the connection: more would only be late.
const PICTURES: usize = 4;
/// The largest frame of Opus. A larger one would not fit in a datagram.
const MAX_FRAME: usize = 1275;
/// Qualities of one video, sent side by side. 0 is the best.
pub const MAX_LAYERS: usize = turbocord_rtp::MAX_LAYERS as usize;
/// The largest encoded picture, both ways: a larger one is dropped, whoever made it.
pub const MAX_PICTURE: usize = 1 << 20;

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
    /// own server is then possible. So it is there by itself when the system has a proxy.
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
    /// Watches a stream, and sends nothing at all. With [`Target::stream`].
    Watch,
    /// Sees the cameras of the others, and may send one in [`MAX_LAYERS`] qualities.
    Camera,
    /// Sends a screen in one quality, with its sound, and receives nothing. With
    /// [`Target::stream`].
    Screen,
}

/// Is given what the others send, decrypted, straight from the network and without passing
/// through [`VoiceEvent`]s: frames come by the hundreds each second, and a late one is worth
/// nothing. Called from the runtime: it must return at once.
///
/// Only from people of the encryption group.
pub trait Receive: Send + Sync {
    /// In the order of arrival, which may not be the one of `sequence`.
    fn sound(&self, frame: SoundFrame<'_>);

    /// In the order they were sent, and nothing after a hole: once a picture is lost for good, the
    /// next one given is a whole one, which the connection asks for by itself. What is not wanted
    /// ([`Want::video`]) never comes. The quality may change with any whole picture, and the size
    /// with it.
    fn video(&self, _frame: VideoFrame<'_>) {}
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

/// A picture of someone, rebuilt from its packets. Made by a stranger: only a decoder kept apart may
/// look inside.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct VideoFrame<'a> {
    pub user: Snowflake,
    /// In 1/90000 of a second.
    pub timestamp: u32,
    /// Whole: can be shown without the ones before.
    pub keyframe: bool,
    /// H.264, as units separated by start codes. At most [`MAX_PICTURE`] bytes.
    pub data: &'a [u8],
}

/// Connects, and stays connected through cuts until dropped or refused. [`VoiceEvent::Closed`]
/// comes last.
pub fn connect(
    rt: &Handle,
    endpoints: &Endpoints,
    target: Target,
    mut options: Options,
) -> (VoiceHandle, mpsc::Receiver<VoiceEvent>) {
    let (events, receiver) = mpsc::channel(QUEUE);
    let (frames, sound) = mpsc::channel(FRAMES);
    let (pictures, shown) = mpsc::channel(PICTURES);
    let shared = Arc::<Shared>::default();
    match endpoints.voice(&target.access.endpoint) {
        Some(address) => {
            // Nothing else is possible on Discord: see `Endpoints::is_behind_proxy`.
            options.udp &= endpoints.quirks.official || !endpoints.is_behind_proxy();
            rt.spawn(Driver::new(endpoints, address, target, options, shared.clone(), events, (sound, shown)).run());
        }
        None => _ = events.try_send(VoiceEvent::Closed(Reason::Misplaced)),
    }
    (VoiceHandle { sender: Sender { frames, pictures, shared } }, receiver)
}

/// What the application and the connection share.
#[derive(Default)]
struct Shared {
    asked: Mutex<Asked>,
    wake: Notify,
    /// Whether a frame of sound could be read by someone. Otherwise it goes no further.
    sending: AtomicBool,
    /// The same for each quality of our video, one bit for each.
    showing: AtomicU8,
    measures: Mutex<Measures>,
}

/// What the application wants, in its latest state.
#[derive(Default)]
struct Asked {
    speaking: Option<SpeakingFlags>,
    wants: BTreeMap<Snowflake, Want>,
    wants_changed: bool,
    formats: Vec<VideoFormat>,
    /// Whose video cannot be shown any more.
    broken: BTreeSet<Snowflake>,
    /// Qualities of ours of which a picture was dropped before it reached the connection.
    dropped: [bool; MAX_LAYERS],
    poked: bool,
    closed: bool,
}

/// A frame of our sound, on its way to the network.
struct Frame {
    timestamp: u32,
    opus: Vec<u8>,
}

/// A picture of ours, on its way to the network.
struct Shown {
    layer: usize,
    timestamp: u32,
    keyframe: bool,
    data: Vec<u8>,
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
    /// Someone cannot show that quality of our video until its next whole picture, or one of ours
    /// was dropped on its way out. Grouped: once a second at most for each quality.
    KeyframeWanted {
        layer: u8,
    },
    /// What the network seems to carry, in bits per second, for all the qualities of our video
    /// together. Said when it changes enough to matter; before the first one, start low.
    Bitrate(u32),
    /// Which qualities of our video somebody watches: the others are not worth encoding. All of
    /// them until the server says otherwise.
    Wanted([bool; MAX_LAYERS]),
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
    /// What they send has not been readable for a second, or their key has not come for ten. It is
    /// being repaired, and is to be shown as a problem.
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
    /// The server does not follow the protocol: no way of sealing we know, no key, no address.
    /// Trying again would give the same.
    Incompatible,
    /// The endpoint is not of this instance: nothing was sent there.
    Misplaced,
    /// The WebSocket works, but no packet passes, by any route allowed.
    NoRoute,
    /// Nothing answers.
    Unreachable,
}

/// Controls a connection. Dropping it hangs up.
pub struct VoiceHandle {
    sender: Sender,
}

impl VoiceHandle {
    pub fn sender(&self) -> Sender {
        self.sender.clone()
    }

    /// Announces our video, the best quality first, or its end when there is none. Only pictures of
    /// an announced quality leave. To be called again when the size changes; said again by itself
    /// after a cut. Only with [`VideoUse::Camera`] and [`VideoUse::Screen`].
    pub fn publish(&self, layers: &[VideoFormat]) {
        let formats: Vec<_> = layers.iter().copied().take(MAX_LAYERS).collect();
        self.sender.shared.change(|asked| asked.formats = formats);
    }

    /// Says what to receive of someone. Kept for when they come back.
    pub fn want(&self, user: Snowflake, want: Want) {
        self.sender.shared.change(|asked| {
            let before =
                if want == Want::default() { asked.wants.remove(&user) } else { asked.wants.insert(user, want) };
            asked.wants_changed |= before.unwrap_or_default() != want;
        });
    }

    /// The decoder cannot show their video any more. Requests are grouped, and repeated until a
    /// whole picture comes. Losses on the way need no call.
    pub fn ask_keyframe(&self, user: Snowflake) {
        self.sender.shared.change(|asked| _ = asked.broken.insert(user));
    }

    /// To call when the network changed or the computer woke up: checks the connection at once.
    pub fn poke(&self) {
        self.sender.shared.change(|asked| asked.poked = true);
    }

    pub fn measures(&self) -> Measures {
        *self.sender.shared.measures.lock()
    }
}

impl Drop for VoiceHandle {
    fn drop(&mut self) {
        self.sender.shared.change(|asked| asked.closed = true);
    }
}

impl Shared {
    fn change(&self, f: impl FnOnce(&mut Asked)) {
        f(&mut self.asked.lock());
        self.wake.notify_one();
    }
}

/// Sends our frames, from any thread, without ever waiting. Does not keep the call alive.
///
/// Frames given while nobody could read them are dropped: before the encryption is ready, or
/// while disconnected.
#[derive(Clone)]
pub struct Sender {
    frames: mpsc::Sender<Frame>,
    pictures: mpsc::Sender<Shown>,
    shared: Arc<Shared>,
}

impl Sender {
    /// What kind of sound ours is: needed before the first frame, and again when it changes, not
    /// at each word. Said again by itself after a cut.
    pub fn speaking(&self, flags: SpeakingFlags) {
        self.shared.change(|asked| asked.speaking = Some(flags));
    }

    /// `timestamp` in 1/48000 of a second. What is given is what is sent: the frames of silence
    /// before a pause come from the engine.
    pub fn sound(&self, timestamp: u32, opus: &[u8]) {
        if self.shared.sending.load(Ordering::Relaxed) && (1..=MAX_FRAME).contains(&opus.len()) {
            // Full, the network is late: what is lost here would have come too late.
            let _ = self.frames.try_send(Frame { timestamp, opus: opus.to_vec() });
        }
    }

    /// All of a picture, in one quality. When the network is late it is dropped, with those that
    /// need it: [`VoiceEvent::KeyframeWanted`] follows, as it does for the first one that somebody
    /// can receive.
    pub fn video(&self, layer: u8, picture: Picture<'_>) {
        let Picture { timestamp, keyframe, data } = picture;
        let ready = layer < 8 && self.shared.showing.load(Ordering::Relaxed) & (1 << layer) != 0;
        let layer = usize::from(layer);
        if !ready || layer >= MAX_LAYERS || data.is_empty() {
            return;
        }
        let shown = Shown { layer, timestamp, keyframe, data: data.to_vec() };
        if data.len() > MAX_PICTURE || self.pictures.try_send(shown).is_err() {
            self.shared.change(|asked| asked.dropped[layer] = true);
        }
    }
}

/// A picture of ours, encoded.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Picture<'a> {
    /// In 1/90000 of a second. The same for the qualities of one instant.
    pub timestamp: u32,
    /// Whole, and then with its parameter sets.
    pub keyframe: bool,
    /// As in [`VideoFrame`], in 15 slices at most: the encryption has no room for more.
    pub data: &'a [u8],
}

impl fmt::Debug for VideoFrame<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { user, timestamp, keyframe, data } = self;
        write!(f, "VideoFrame {{ {user}, {timestamp}, keyframe: {keyframe}, [{} bytes] }}", data.len())
    }
}

impl fmt::Debug for Picture<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { timestamp, keyframe, data } = self;
        write!(f, "Picture {{ {timestamp}, keyframe: {keyframe}, [{} bytes] }}", data.len())
    }
}

/// One quality of our video.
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
    /// The quality of the video, from 0 for nothing, not even a packet, to 100. Below 100, the
    /// server may give the small one.
    pub video: u8,
    /// How large it is drawn: width times height, in real pixels.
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
    /// The way of the packets, as last known.
    pub route: Option<Route>,
    /// Time a packet takes to go and come back.
    pub latency: Option<Duration>,
    /// How irregularly the sound of the others arrives, on average.
    pub jitter: Option<Duration>,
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
