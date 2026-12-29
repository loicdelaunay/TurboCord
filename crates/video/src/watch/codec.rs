//! What decodes, inside the process made for it.

use super::Which;
use crate::{MAX_PIXELS, picture};
use kodecs_h264::{NaluType, Parser, Unit};
use moq_video::{Color, Frame, I420, Size};
use openh264::{
    OpenH264API,
    decoder::{Decoder, DecoderConfig, Flush},
    formats::YUVSource,
};

pub trait Decode {
    /// `None` while there is no picture to show; an error when the data makes no sense, or refers to
    /// what is missing.
    fn decode(&mut self, data: &[u8], keyframe: bool) -> Result<Option<Frame>, ()>;
    /// For [`name`].
    fn id(&self) -> u32;
}

const OPENH264: u32 = 0;
const VAAPI: u32 = 1;
const VIDEO_TOOLBOX: u32 = 2;
pub const MEDIA_FOUNDATION: u32 = 3;

/// Numbers and not words: a process that was taken over writes nothing of its own on the screen.
pub fn name(id: u32) -> &'static str {
    match id {
        OPENH264 => "OpenH264",
        VAAPI => "VA-API",
        VIDEO_TOOLBOX => "VideoToolbox",
        MEDIA_FOUNDATION => "Media Foundation",
        _ => "?",
    }
}

pub fn open(which: &Which) -> Option<Box<dyn Decode>> {
    match which {
        Which::System => system(),
        Which::Cisco(path) => Some(Box::new(Cisco::new(OpenH264API::from_blob_path(path).ok()?)?)),
        #[cfg(feature = "testing")]
        Which::Built | Which::Probe => Some(Box::new(Cisco::new(OpenH264API::from_source())?)),
    }
}

/// The largest unit of the parameter sets that is read, once out of its escapes.
const MAX_UNIT: usize = 1 << 16;

/// Read before any codec sees them: a size that nothing should have, and what is not in the profiles
/// that we announce. Codecs reserve memory from these numbers alone.
pub fn acceptable(data: &[u8], keyframe: bool) -> bool {
    let mut parser = Parser::new(MAX_UNIT);
    let mut stream = data;
    let mut sets = 0;
    while let Ok(Some(unit)) = kodecs_h264::split_annex_b(&mut stream, crate::MAX_ENCODED) {
        // Only the parameter sets, which are small: the slices are for the codec.
        if unit.first().is_none_or(|first| NaluType::new(*first) != NaluType::Sps) {
            continue;
        }
        let Ok(Unit::Sps(sps)) = parser.parse(unit) else { return false };
        let pixels = sps.width_mbs.saturating_mul(sps.height_mbs).saturating_mul(256);
        // Room for the lines that complete the last blocks: 1080 is 1088.
        if pixels > MAX_PIXELS + MAX_PIXELS / 64 || !sps.frame_mbs_only || sps.bit_depth_luma != 8 {
            return false;
        }
        if sps.chroma_format_idc != 1 {
            return false;
        }
        sets += 1;
    }
    sets > 0 || !keyframe
}

/// What the parameter sets say of the colours, for a codec that keeps it to itself.
pub fn colours(data: &[u8]) -> Option<Color> {
    let mut parser = Parser::new(MAX_UNIT);
    let mut stream = data;
    while let Ok(Some(unit)) = kodecs_h264::split_annex_b(&mut stream, crate::MAX_ENCODED) {
        if unit.first().is_some_and(|first| NaluType::new(*first) == NaluType::Sps) {
            let Ok(Unit::Sps(sps)) = parser.parse(unit) else { return None };
            let signal = sps.vui.as_ref()?.video_signal?;
            let mut color = match signal.colour.map(|colour| colour.matrix) {
                Some(5 | 6) => Color::BT601,
                Some(1) => Color::BT709,
                // Unsaid: the size tells.
                _ if signal.full_range => {
                    let size = Size::new(sps.width_mbs * 16, sps.height_mbs * 16);
                    Color::infer(size)
                }
                _ => return None,
            };
            if signal.full_range {
                color.range = moq_video::color::Range::Full;
            }
            return Some(color);
        }
    }
    None
}

struct Cisco {
    decoder: Decoder,
    /// Said with each whole picture.
    color: Option<Color>,
    broken: bool,
}

impl Cisco {
    fn new(api: OpenH264API) -> Option<Self> {
        let config = DecoderConfig::new().flush_after_decode(Flush::NoFlush);
        Some(Self { decoder: Decoder::with_api_config(api, config).ok()?, color: None, broken: true })
    }
}

impl Decode for Cisco {
    fn decode(&mut self, data: &[u8], keyframe: bool) -> Result<Option<Frame>, ()> {
        if keyframe {
            self.color = colours(data);
            self.broken = false;
        } else if self.broken {
            return Err(());
        }
        let color = self.color;
        let decoded = self.decoder.decode(data).map_err(|_| ()).and_then(|picture| {
            let Some(picture) = picture else { return Ok(None) };
            let (width, height) = picture.dimensions();
            let planar = pack(picture.y(), picture.u(), picture.v(), picture.strides(), (width, height)).ok_or(())?;
            let mut planar = I420::new(Size::new(width as u32, height as u32), planar).map_err(|_| ())?;
            if let Some(color) = color {
                planar = planar.with_color(color);
            }
            picture::frame(planar, 0).map(Some).ok_or(())
        });
        self.broken = decoded.is_err();
        decoded
    }

    fn id(&self) -> u32 {
        OPENH264
    }
}

/// Three planes one after the other, without what the codec leaves between rows.
fn pack(
    y: &[u8],
    u: &[u8],
    v: &[u8],
    strides: (usize, usize, usize),
    (width, height): (usize, usize),
) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(width * height * 3 / 2);
    let half = (width / 2, height / 2);
    for (plane, stride, (width, height)) in
        [(y, strides.0, (width, height)), (u, strides.1, half), (v, strides.2, half)]
    {
        for row in 0..height {
            out.extend_from_slice(plane.get(row * stride..row * stride + width)?);
        }
    }
    Some(out)
}

#[cfg(windows)]
fn system() -> Option<Box<dyn Decode>> {
    Some(Box::new(super::media_foundation::Decoder::new()?))
}

#[cfg(not(windows))]
fn system() -> Option<Box<dyn Decode>> {
    System::open().map(|system| Box::new(system) as Box<dyn Decode>)
}

/// VideoToolbox, or VA-API.
#[cfg(not(windows))]
struct System {
    decoder: moq_video::decode::Decoder,
    broken: bool,
    /// The codec wants a time that goes forward.
    count: u64,
}

#[cfg(not(windows))]
impl System {
    const NAME: &str = if cfg!(target_os = "macos") { "videotoolbox" } else { "vaapi" };

    fn open() -> Option<Self> {
        use moq_video::decode::{Backend, Config};
        // Only for its kind: the sizes and the profile come with each whole picture.
        let codec = hang::catalog::H264 { in_band: true, profile: 0x42, constraints: 0xc0, level: 0x1f };
        let catalog = hang::catalog::VideoConfig::new(codec);
        let mut config = Config::new();
        config.backend = Backend::Named(Self::NAME.into());
        config.output = moq_video::Output::Cpu;
        let decoder = moq_video::decode::Decoder::new(&catalog, &config).ok()?;
        Some(Self { decoder, broken: true, count: 0 })
    }
}

#[cfg(not(windows))]
impl Decode for System {
    fn decode(&mut self, data: &[u8], keyframe: bool) -> Result<Option<Frame>, ()> {
        if self.broken && !keyframe {
            return Err(());
        }
        self.count += 1;
        let time = moq_net::Timestamp::from_micros(self.count * 1000).map_err(|_| ())?;
        self.broken = true;
        self.decoder.decode(&bytes::Bytes::copy_from_slice(data), time, keyframe).map_err(|_| ())?;
        let mut last = None;
        while let Some(frame) = self.decoder.receive().map_err(|_| ())? {
            last = Some(frame);
        }
        self.broken = false;
        Ok(last)
    }

    fn id(&self) -> u32 {
        if cfg!(target_os = "macos") { VIDEO_TOOLBOX } else { VAAPI }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the two pictures that a decoder tries itself on.
    #[test]
    #[ignore = "writes in the source"]
    fn make_the_samples() {
        for (name, size) in [("small", (320, 180)), ("large", (640, 360))] {
            let colour = |x: u32, y: u32| match (x * 2 / size.0, y * 2 / size.1) {
                (0, 0) => [0, 0, 255, 255],
                (1, 0) => [0, 255, 0, 255],
                (0, _) => [255, 0, 0, 255],
                _ => [255; 4],
            };
            let bgra: Vec<u8> = (0..size.1).flat_map(|y| (0..size.0).flat_map(move |x| colour(x, y))).collect();
            let color = Color::infer(Size::new(size.0, size.1));
            let planar = I420::from_bgra(&bgra, size.0 * 4, Size::new(size.0, size.1), color).unwrap();
            let shape = crate::record::encoder::Shape {
                size,
                framerate: 30,
                content: crate::Content::Motion,
                color: Some(color),
            };
            let encoders = crate::record::encoder::Encoders::built(crate::OpenH264::new(""), Default::default());
            let mut encoder = encoders.open(shape, 2_000_000).unwrap();
            let path = format!("{}/src/watch/{name}.h264", env!("CARGO_MANIFEST_DIR"));
            let mut out = |_: u64, whole: bool, data: &[u8]| {
                assert!(whole);
                std::fs::write(&path, data).unwrap();
            };
            encoder.encode(&picture::frame(planar, 0).unwrap(), true, &mut out).unwrap();
        }
    }

    #[test]
    fn senseless_sizes_never_reach_a_codec() {
        let small = include_bytes!("small.h264");
        assert!(acceptable(small, true));
        assert!(!acceptable(b"", true), "nothing to begin with");
        assert!(acceptable(b"\0\0\0\x01\x61abc", false));
        assert!(!acceptable(b"\0\0\0\x01\x67abc", false), "damaged");
        // The largest level says how much a decoder reserves.
        for cut in 0..small.len().min(40) {
            acceptable(&small[..cut], true);
        }
    }
}
