//! What goes in and out. None of it prints a picture.

use crate::{Error, MAX_LAYERS};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Names a screen, a window or a camera. That of a camera can be saved; the others change with the
/// session of the user. Never shown.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SourceId(pub String);

/// What to show to the others.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Source {
    Screen(SourceId),
    Window(SourceId),
    /// `None` is the default one.
    Camera(Option<SourceId>),
    /// A screen or a window that the desktop has the user choose, once started. The only way under
    /// Wayland, see [`Offers::chooser`].
    Chooser,
}

impl Source {
    pub fn is_camera(&self) -> bool {
        matches!(self, Self::Camera(_))
    }
}

/// Something that can be shown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Offer {
    pub source: Source,
    /// As the system calls it, or the title of the window: written by strangers, sometimes empty.
    pub name: String,
    /// Whose window it is.
    pub application: Option<String>,
    /// The same, by the number of its process: for `turbocord_audio::share` to take the sound of
    /// that program alone. `None` when the system does not say.
    pub process: Option<u32>,
    pub size: Option<(u32, u32)>,
    /// The main screen, or the default camera.
    pub is_default: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Offers {
    pub screens: Vec<Offer>,
    /// Those of this application are left out.
    pub windows: Vec<Offer>,
    pub cameras: Vec<Offer>,
    /// The desktop asks which screen or window by itself: only [`Source::Chooser`] can be started,
    /// and the lists of screens and windows are empty.
    pub chooser: bool,
}

/// What matters when the network cannot carry everything.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Content {
    /// Text stays sharp, with fewer pictures a second.
    #[default]
    Detail,
    /// Games and faces: smaller pictures, as many a second.
    Motion,
}

/// How to capture. Cannot change afterwards: start again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    /// The picture is made smaller to fit in, and never larger. Its shape does not change.
    pub width: u32,
    pub height: u32,
    /// At most. A screen where nothing moves gives fewer.
    pub framerate: u32,
    pub content: Content,
    /// 1, or [`MAX_LAYERS`] for a small picture next to the best one.
    pub layers: u8,
    /// Whether the mouse pointer is part of a screen or a window.
    pub cursor: bool,
    /// Blurs what is behind the person whom a camera films.
    pub blur: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            framerate: 30,
            content: Content::default(),
            layers: 1,
            cursor: true,
            blur: false,
        }
    }
}

/// What may change at any time. Always given as a whole.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Controls {
    /// The most to send, in bits per second, for all layers together. Followed at once, up as well
    /// as down, without a new whole picture.
    pub bitrate: u32,
    /// The layers somebody watches. The others are not encoded, and start with a whole picture when
    /// wanted again. With none, the source stays open, for it to stay ours, and nothing is encoded.
    pub wanted: [bool; MAX_LAYERS],
    /// How large to show ourselves what we send. `None` for not at all.
    pub preview: Option<(u32, u32)>,
}

impl Default for Controls {
    fn default() -> Self {
        Self { bitrate: 2_500_000, wanted: [true; MAX_LAYERS], preview: None }
    }
}

/// What a layer really is, once the size of its source is known.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Format {
    pub width: u32,
    pub height: u32,
    pub framerate: u32,
    /// The most it will use, in bits per second.
    pub bitrate: u32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    /// The capture began, or its size changed with that of the window, or of a camera for which the
    /// network became too slow. Comes before the pictures that it describes, and even when nobody
    /// watches. The best layer first.
    Formats(Vec<Format>),
    /// The last one. After [`Error::Cancelled`] or [`Error::Lost`], nothing is broken.
    Stopped(Error),
}

/// A picture of ours, encoded.
///
/// H.264, constrained baseline profile from Cisco's codec and up to High from those of the systems,
/// as units separated by start codes; a whole picture comes with its parameter sets. No picture
/// refers to a later one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Encoded<'a> {
    pub layer: u8,
    /// In 1/90000 of a second. The same for both layers of one instant.
    pub timestamp: u32,
    /// Whole: can be shown without the ones before.
    pub keyframe: bool,
    /// At most [`crate::MAX_ENCODED`] bytes.
    pub data: &'a [u8],
}

/// A picture of someone else, still encoded: made by a stranger, and only checked by the decoder.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Received<'a> {
    pub timestamp: u32,
    pub keyframe: bool,
    /// As in [`Encoded`]. A larger one than [`crate::MAX_ENCODED`] is dropped.
    pub data: &'a [u8],
}

/// A picture ready to be drawn. Moved from hand to hand, never copied: 8 MB at 1080p.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub timestamp: u32,
    /// Blue, green, red, 255: four bytes each, row after row, without anything between rows.
    pub pixels: Vec<u8>,
}

macro_rules! no_picture {
    ($($name:ident $(<$l:lifetime>)? { $($f:ident),* } $bytes:ident);+ $(;)?) => { $(
        impl fmt::Debug for $name $(<$l>)? {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name))$(.field(stringify!($f), &self.$f))*
                    .field(stringify!($bytes), &format_args!("[{} bytes]", self.$bytes.len()))
                    .finish()
            }
        }
    )+ };
}

no_picture! {
    Encoded<'_> { layer, timestamp, keyframe } data;
    Received<'_> { timestamp, keyframe } data;
    Image { width, height, timestamp } pixels;
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ViewerEvent {
    /// Nothing can be shown until the next whole picture: it has to be asked for. Said once: the
    /// connection repeats it until one comes.
    KeyframeWanted,
    /// The last one.
    Failed(Error),
}

/// Who encodes and decodes H.264 on this computer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Codec {
    /// The system or the graphics card, always preferred. With its name, for the developer mode.
    System(String),
    /// Cisco's, downloaded by the user: [`crate::OpenH264`].
    OpenH264,
    None(Missing),
}

/// Why there is no codec, and what can be done.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Missing {
    /// Cisco's would do: to be offered.
    NotDownloaded,
    /// Cisco makes none for this kind of computer either.
    Impossible,
}

/// Sending and showing are apart: many systems decode without being able to encode.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Codecs {
    pub encode: Codec,
    pub decode: Codec,
}
