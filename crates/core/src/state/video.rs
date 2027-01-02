//! Screens and cameras of the call, as they are shown. What makes them go on is in `core::video`.

use super::{Instance, Part, State};
use crate::Key;
use std::collections::{BTreeMap, BTreeSet};
use turbocord_audio::share::{Heard, Why};
use turbocord_model::{Permissions, Snowflake, gateway::VideoLimits};
use turbocord_video::{Error, Format, Missing, Settings, Source};

/// One video of the call. Everybody can show a screen and a camera at the same time.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct VideoId {
    /// On the instance of the call. Ourselves for what we send.
    pub person: Key,
    /// A screen or a window, as opposed to a camera.
    pub screen: bool,
}

/// Every video we send or receive. Empty without a call. Who shares something in a channel, watched
/// or not, is in [`super::GuildState::voice`]: `self_stream` and `self_video`.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Videos {
    /// What we share, from the click on. To be shown for as long as it is there.
    pub screen: Option<Sent>,
    /// Our camera, from the click on. The same.
    pub camera: Option<Sent>,
    /// The streams we asked to watch.
    pub watched: BTreeMap<Key, Watched>,
    /// The cameras of the others, which need no request, with their size once known.
    pub cameras: BTreeMap<Key, Option<(u32, u32)>>,
    /// Those of the others that cannot be shown here, and why. Their sound goes on. Tried again when
    /// a codec is downloaded, or with another [`crate::Core::video`].
    pub failed: BTreeMap<VideoId, Error>,
}

impl Videos {
    /// Whether anything of ours is seen by the others, or is about to be.
    pub fn shows_something(&self) -> bool {
        self.screen.is_some() || self.camera.is_some()
    }
}

/// What to share, as chosen by the user.
#[derive(Clone, PartialEq, Debug)]
pub struct Share {
    /// The call that it was chosen for: nobody sees it elsewhere.
    pub channel: Key,
    pub source: Source,
    /// What it was called when it was chosen, to say later what is being shared.
    pub name: String,
    pub settings: Settings,
    /// The sound to send with it, never that of the call.
    pub sound: Option<Heard>,
}

/// The sound that goes with a shared screen.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum ShareSound {
    /// Not asked.
    #[default]
    Off,
    /// Sent, or about to be.
    On,
    /// The pictures go alone.
    Impossible(Why),
}

/// A video of ours.
#[derive(Clone, PartialEq, Debug)]
pub struct Sent {
    pub source: Source,
    /// Of the screen or window, as it was chosen. Empty for a camera, and for what the desktop has
    /// the user choose.
    pub name: String,
    pub status: VideoStatus,
    /// What is really sent, the best quality first. Empty until the source is open.
    pub formats: Vec<Format>,
    /// Who watches our screen, as the server says. Nobody tells it of a camera.
    pub viewers: BTreeSet<Snowflake>,
    pub sound: ShareSound,
    /// The network carries much less than what this would need: fewer pictures, or smaller ones.
    pub slow: bool,
}

/// The stream of someone.
#[derive(Clone, PartialEq, Debug)]
pub struct Watched {
    pub status: VideoStatus,
    /// Of what they send, once a picture came.
    pub size: Option<(u32, u32)>,
    /// By the one who shares: the last picture stays.
    pub paused: bool,
    pub viewers: BTreeSet<Snowflake>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VideoStatus {
    /// Asked, and nothing passes yet. The desktop may be asking what to share.
    Starting,
    Live,
    /// Cut, and coming back by itself. The call may be fine: a stream has its own connection.
    Reconnecting,
}

/// Why there is no video, or not any more.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum VideoEnd {
    /// We have to be in the call first.
    #[error("not in this call")]
    NoCall,
    #[error("not allowed to share video in this channel")]
    Forbidden,
    /// They share nothing, or not any more.
    #[error("nothing is shared")]
    NothingShared,
    /// Too many people watch, or the server carries all the video it may.
    #[error("the server cannot take more video")]
    Full,
    #[error("the server did not answer")]
    NoAnswer,
    /// It refused, or its connection cannot be used, encryption included.
    #[error("the server refused this video")]
    Refused,
    #[error("the connection was lost")]
    Lost,
    /// Capturing, encoding or decoding. [`Error::Cancelled`] never gets here.
    #[error(transparent)]
    Failed(#[from] Error),
}

impl VideoEnd {
    /// Whether downloading a codec would help: to be offered, see [`turbocord_video::OpenH264`].
    pub fn wants_codec(&self) -> bool {
        *self == Self::Failed(Error::NoCodec(Missing::NotDownloaded))
    }
}

/// What anyone may share on official Discord: "all users can stream up to 720p/30fps", as its help
/// says of Go Live (support.discord.com, article 360040816151). More comes with what was paid, by the
/// account or for the server where the call is, and only then. No official page gives a rate: these
/// are enough for those sizes, no more.
const DISCORD: VideoLimits = VideoLimits { width: 1280, height: 720, framerate: 30, bitrate: 2_500_000 };
/// A server of level 1.
const SMOOTH: VideoLimits = VideoLimits { framerate: 60, bitrate: 4_000_000, ..DISCORD };
/// A server of level 2 or 3, and Nitro Classic.
const HD: VideoLimits = VideoLimits { width: 1920, height: 1080, framerate: 60, bitrate: 8_000_000 };
/// Nitro. Discord says "HD video streaming" without a number: this stays below what its
/// application offers.
const NITRO: VideoLimits = VideoLimits { width: 2560, height: 1440, framerate: 60, bitrate: 12_000_000 };

/// What an account and a server were paid for. Nitro Basic (3) has no better video.
fn bought(plan: Option<u8>, tier: u8) -> VideoLimits {
    let own = match plan {
        Some(2) => NITRO,
        Some(1) => HD,
        _ => DISCORD,
    };
    let server = match tier {
        0 => DISCORD,
        1 => SMOOTH,
        _ => HD,
    };
    if (own.height, own.framerate) >= (server.height, server.framerate) { own } else { server }
}

/// The best a camera sends anywhere: faces in a grid need no more.
const CAMERA: VideoLimits = VideoLimits { width: 1280, height: 720, framerate: 30, bitrate: 2_500_000 };
/// Whatever a server says: beyond, this computer and its line would suffer for nothing.
const MOST: VideoLimits = VideoLimits { width: 3840, height: 2160, framerate: 60, bitrate: 20_000_000 };
/// Below, nothing could be recognised. A server that wants no video refuses the permission.
const LEAST: VideoLimits = VideoLimits { width: 160, height: 90, framerate: 1, bitrate: 100_000 };

fn within(limits: VideoLimits, most: VideoLimits) -> VideoLimits {
    VideoLimits {
        width: limits.width.clamp(LEAST.width, most.width),
        height: limits.height.clamp(LEAST.height, most.height),
        framerate: limits.framerate.clamp(LEAST.framerate, most.framerate),
        bitrate: limits.bitrate.clamp(LEAST.bitrate, most.bitrate),
    }
}

impl Instance {
    /// The best video that may be sent in a channel: what its owner decided on our server, the usual
    /// limits where nothing is said, and what was paid for on official Discord, whatever it says.
    pub fn video_limits(&self, camera: bool, channel: Snowflake) -> VideoLimits {
        let told = if self.config.endpoints.quirks.official {
            bought(self.me.premium_type, self.guild_of(channel).map_or(0, |g| g.info.premium_tier))
        } else {
            self.video_limits.unwrap_or_default()
        };
        within(told, if camera { CAMERA } else { MOST })
    }

    /// The settings that will really be used, whatever was asked.
    pub fn allowed_video(&self, source: &Source, asked: Settings, channel: Snowflake) -> Settings {
        let limits = self.video_limits(source.is_camera(), channel);
        Settings {
            width: asked.width.clamp(LEAST.width, limits.width),
            height: asked.height.clamp(LEAST.height, limits.height),
            framerate: asked.framerate.clamp(LEAST.framerate, limits.framerate),
            layers: if source.is_camera() { turbocord_video::MAX_LAYERS as u8 } else { 1 },
            ..asked
        }
    }
}

impl State {
    /// What prevents us from sharing a screen or turning our camera on, as far as we know.
    pub fn sharing_refused(&self) -> Option<VideoEnd> {
        let Some(call) = &self.call else { return Some(VideoEnd::NoCall) };
        // On a stage, only who speaks shows something.
        let listens = self.stage(call.channel).is_some_and(|stage| stage.part != Some(Part::Speaker));
        let allowed = !listens && self.permissions(call.channel).contains(Permissions::STREAM);
        (!allowed).then_some(VideoEnd::Forbidden)
    }

    /// What prevents us from watching what someone shares, as far as we know.
    pub fn watching_refused(&self, person: Key) -> Option<VideoEnd> {
        let Some(call) = self.call.as_ref().filter(|call| call.channel.instance == person.instance) else {
            return Some(VideoEnd::NoCall);
        };
        // Ours is seen without a stream: see `Videos::screen`.
        let ours = self.instance(person.instance).is_some_and(|i| i.me.id == person.id);
        let shares = !ours && self.voice_state(call.channel, person.id).is_some_and(|v| v.self_stream);
        (!shares).then_some(VideoEnd::NothingShared)
    }
}
