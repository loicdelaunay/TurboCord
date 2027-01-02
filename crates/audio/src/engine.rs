use crate::run::{self, Shared};
use crate::{Backend, Clip, DeviceId, Error, Result, Track};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};

/// What the user chose for every call, saved by the application.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `None` follows the default device of the system.
    pub input: Option<DeviceId>,
    pub output: Option<DeviceId>,
    /// From 0 to [`crate::MAX_VOLUME`].
    pub input_volume: f32,
    pub output_volume: f32,
    /// Useless with a headset, and it damages the voice when two people talk at once.
    pub echo_cancellation: bool,
    pub noise: Noise,
    pub automatic_gain: bool,
    pub activation: Activation,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            input: None,
            output: None,
            input_volume: 1.0,
            output_volume: 1.0,
            echo_cancellation: true,
            noise: Noise::Standard,
            automatic_gain: false,
            activation: Activation::Voice { threshold: None },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Noise {
    Off,
    #[default]
    Standard,
}

/// When the microphone is sent.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activation {
    /// Above a level in decibels, 0 being the loudest sound. `None` recognises voices by itself.
    Voice { threshold: Option<f32> },
    /// While [`Controls::talking`], and for a moment after, in milliseconds.
    PushToTalk { release: u16 },
}

/// What changes during a call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Controls {
    /// Closes the microphone, for the system to show it. A call starts muted until it is connected.
    pub muted: bool,
    /// Plays nobody any more. Sounds of the application go on.
    pub deafened: bool,
    /// The key to talk is held.
    pub talking: bool,
    /// The microphone test: one hears oneself, and nothing is given to the [`Host`].
    pub monitor: bool,
    /// Of the channel, in bits per second.
    pub bitrate: u32,
    /// Plays until it is taken away, whatever else is turned off.
    pub ring: Option<Ring>,
}

impl Default for Controls {
    fn default() -> Self {
        Self { muted: true, deafened: false, talking: false, monitor: false, bitrate: 64_000, ring: None }
    }
}

/// Someone heard, with a volume and a buffer of their own.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Source {
    /// Their identifier on the server of the call.
    pub person: u64,
    /// The sound of their screen, as opposed to their voice.
    pub screen: bool,
}

/// A frame of our microphone, to be sent as it is. The five frames of silence that Discord asks for
/// before a pause are among those given.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Encoded<'a> {
    /// Opus, 20 ms.
    pub data: &'a [u8],
    /// In samples. It goes on during silences: the next words come later, not faster.
    pub timestamp: u32,
}

/// A frame of someone else, already decrypted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Received<'a> {
    pub source: Source,
    /// Another number means that they came back: what is kept of the former one is worthless.
    pub ssrc: u32,
    pub sequence: u16,
    pub timestamp: u32,
    pub data: &'a [u8],
}

/// What the engine works for. Called from its thread, where every millisecond is heard: it must
/// return at once.
pub trait Host: Send {
    fn encoded(&mut self, frame: Encoded<'_>);
    fn event(&mut self, event: Event);
}

#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    Input(DeviceState),
    Output(DeviceState),
    /// Starts or stops being heard. `None` is ourselves.
    Speaking {
        source: Option<Source>,
        on: bool,
    },
    /// What was given to [`Engine::listen`] is over, by itself or not.
    Listened,
}

/// The engine opens a device again by itself after a failure, and says when it works.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DeviceState {
    /// Nothing needs it.
    Closed,
    /// With its name.
    Open(String),
    Failed(Error),
}

/// How loud everything is now, in decibels, 0 being the loudest sound.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Levels {
    /// Once cleaned. `None` while it is closed.
    pub microphone: Option<f32>,
    /// Whether what it hears is loud enough, or voice enough: sent during a call, and only played
    /// back during the test.
    pub passing: bool,
    /// Whether it is being sent.
    pub sending: bool,
    pub sources: Vec<(Source, f32)>,
}

/// Short sounds of the application.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cue {
    Joined,
    Left,
    Muted,
    Unmuted,
    Disconnected,
}

/// A telephone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ring {
    /// Someone calls us.
    Called,
    /// We call someone, who did not answer yet. Fainter: we know.
    Calling,
}

/// What was heard, counted since the start.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Measures {
    /// Of the others, all together, in samples: 48,000 for a second of one person.
    pub heard: u64,
    /// The part of it made up to fill what the network lost or delayed.
    pub invented: u64,
    /// How long the sound of the others waits against irregular arrivals, in milliseconds.
    pub delay: u32,
    /// How many times the speakers were left without sound: this computer was too slow.
    pub missed: u32,
}

/// The sound of one call, or of the microphone test: one thread, which goes away with the
/// devices when this is dropped, and another that only opens and closes them. No method waits
/// for either.
pub struct Engine {
    shared: Arc<Shared>,
}

impl Engine {
    /// Returns at once: devices open afterwards, as [`Event`]s tell. A computer without a
    /// microphone can still listen, and the other way round.
    pub fn start(
        backend: Box<dyn Backend>,
        settings: Settings,
        controls: Controls,
        host: Box<dyn Host>,
    ) -> Result<Self> {
        run::start(backend, settings, controls, host).map(|shared| Self { shared })
    }

    /// Applies what changed, and only that: the other device is not interrupted.
    pub fn configure(&self, settings: Settings) {
        self.shared.order(|orders| orders.settings = Some(settings));
    }

    pub fn control(&self, controls: Controls) {
        self.shared.order(|orders| orders.controls = Some(controls));
    }

    /// For the network side.
    pub fn playback(&self) -> Playback {
        Playback { shared: Arc::downgrade(&self.shared) }
    }

    /// From 0 to [`crate::MAX_VOLUME`], 1 at first. Remembered for someone who is not there yet.
    pub fn set_volume(&self, source: Source, volume: f32) {
        self.shared.order(|orders| orders.volumes.push((source, volume)));
    }

    /// To be asked while it is displayed, at the pace of the display.
    pub fn levels(&self) -> Levels {
        self.shared.levels()
    }

    pub fn measures(&self) -> Measures {
        *self.shared.measures.lock()
    }

    pub fn play(&self, cue: Cue) {
        self.shared.order(|orders| orders.cues.push(cue));
    }

    /// Plays a sound of someone in the call, from 0 to [`crate::MAX_VOLUME`]. Not while deafened.
    pub fn effect(&self, clip: Arc<Clip>, volume: f32) {
        self.shared.order(|orders| orders.effects.push((clip, volume)));
    }

    /// Lets us listen to something, deafened or not, instead of the former one. To be called again
    /// when the track was paused, moved or stopped.
    pub fn listen(&self, track: Option<Arc<Track>>) {
        self.shared.order(|orders| {
            // One that the engine has not even heard of.
            let former = orders.listen.take().flatten();
            let same = |former: &Arc<Track>| track.as_ref().is_some_and(|track| Arc::ptr_eq(track, former));
            if let Some(former) = former.filter(|former| !same(former)) {
                former.stop();
            }
            orders.listen = Some(track);
        });
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.order(|orders| orders.over = true);
    }
}

/// Gives the engine what others say, from any thread. It does nothing once the engine is gone.
#[derive(Clone)]
pub struct Playback {
    shared: Weak<Shared>,
}

impl Playback {
    /// Returns at once. Frames may come late, twice or never. When too many wait, they are dropped.
    pub fn push(&self, frame: Received<'_>) {
        if let Some(shared) = self.shared.upgrade() {
            shared.receive(frame);
        }
    }

    /// They left.
    pub fn forget(&self, source: Source) {
        if let Some(shared) = self.shared.upgrade() {
            shared.order(|orders| orders.gone.push(source));
        }
    }
}
