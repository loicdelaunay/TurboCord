//! H.264 out of our own pictures: by the system or the graphics card, else by Cisco's codec.

use crate::{Content, OpenH264, picture};
use moq_video::{
    Color, Frame, FrameRate,
    color::{Matrix, Range},
    encode,
};
use openh264::{
    OpenH264API,
    encoder::{
        BitRate, ColorPrimaries, Complexity, EncoderConfig, FrameType, IntraFramePeriod, MatrixCoefficients, QpRange,
        RateControlMode, TransferCharacteristics, UsageType, VuiConfig,
    },
    formats::YUVSlices,
};
use openh264_sys2 as sys;
use std::{sync::OnceLock, thread, time::Duration};

/// Whole pictures only come when asked for: they weigh ten times more than the others.
const NEVER: Duration = Duration::from_secs(12 * 3600);

/// What an encoder is made for. Another size or colour takes another encoder.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub size: (u32, u32),
    pub framerate: u32,
    pub content: Content,
    pub color: Option<Color>,
}

/// What encodes on this computer.
pub struct Encoders {
    codec: OpenH264,
    /// The name of the one of the system, `None` when it has none that works. Asked once.
    system: OnceLock<Option<String>>,
    /// Built from its source instead, for tests, with a source that they draw.
    #[cfg(feature = "testing")]
    pub painter: Option<crate::testing::Painter>,
}

impl Encoders {
    pub fn new(codec: OpenH264) -> Self {
        Self {
            codec,
            system: OnceLock::new(),
            #[cfg(feature = "testing")]
            painter: None,
        }
    }

    #[cfg(feature = "testing")]
    pub fn built(codec: OpenH264, painter: crate::testing::Painter) -> Self {
        Self { painter: Some(painter), ..Self::new(codec) }
    }

    /// Whether the system encodes: a grey picture is given to it. Takes a moment the first time.
    pub fn system(&self) -> Option<&str> {
        let try_it = || {
            let shape = Shape { size: (1280, 720), framerate: 30, content: Content::Motion, color: None };
            let grey =
                moq_video::I420::new(moq_video::Size::new(1280, 720), vec![128; picture::planar_len(shape.size)]);
            let mut encoder = System::open(shape, 1_000_000)?;
            let mut done = false;
            // Some keep one picture until the next.
            for count in 0..3 {
                let frame = picture::frame(grey.clone().ok()?, count * 33_333)?;
                encoder.encode(&frame, false, &mut |_, _, data| done |= !data.is_empty()).ok()?;
            }
            done.then(|| encoder.name().to_owned())
        };
        // On a thread of its own: what the system attaches to a thread goes with it.
        let ask = || thread::spawn(try_it).join().ok().flatten();
        self.system.get_or_init(ask).as_deref()
    }

    /// `None` when there is no codec.
    pub fn open(&self, shape: Shape, bitrate: u32) -> Option<Encoder> {
        #[cfg(feature = "testing")]
        if self.painter.is_some() {
            return Cisco::open(OpenH264API::from_source(), shape, bitrate)
                .map(|cisco| Encoder::Cisco(Box::new(cisco)));
        }
        if self.system().is_some()
            && let Some(system) = System::open(shape, bitrate)
        {
            return Some(Encoder::System(system));
        }
        let library = self.codec.library()?;
        Cisco::open(OpenH264API::from_blob_path(library).ok()?, shape, bitrate)
            .map(|cisco| Encoder::Cisco(Box::new(cisco)))
    }
}

pub enum Encoder {
    System(System),
    Cisco(Box<Cisco>),
}

/// Given the time of the picture, in microseconds, whether it is a whole one, and its bytes.
pub type Out<'a> = &'a mut dyn FnMut(u64, bool, &[u8]);

impl Encoder {
    /// Of the size and colour that the encoder was made for.
    pub fn encode(&mut self, frame: &Frame, whole: bool, out: Out<'_>) -> Result<(), String> {
        match self {
            Self::System(system) => system.encode(frame, whole, out),
            Self::Cisco(cisco) => cisco.encode(frame, whole, out),
        }
    }

    /// Followed from the next picture on, without a whole one. `framerate` is how many are really
    /// given each second.
    pub fn pace(&mut self, bitrate: u32, framerate: u32) -> Result<(), String> {
        match self {
            Self::System(system) => system.pace(bitrate, framerate),
            Self::Cisco(cisco) => cisco.pace(bitrate, framerate),
        }
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn micros(frame: &Frame) -> u64 {
    frame.timestamp.as_micros().map_or(0, |time| time as u64)
}

/// VideoToolbox, Media Foundation, VA-API, NVENC.
pub struct System {
    encoder: encode::Encoder,
    /// That it was opened for.
    framerate: u32,
}

impl System {
    fn open(shape: Shape, bitrate: u32) -> Option<Self> {
        #[cfg(target_os = "macos")]
        if !crate::system::has(c"kVTCompressionPropertyKey_MinAllowedFrameQP") {
            return None;
        }
        let framerate = shape.framerate.max(1);
        let rate = FrameRate::new(framerate, 1).ok()?;
        let mut config = encode::Config::new(shape.size.0, shape.size.1, rate);
        config.backend = encode::Backend::Hardware;
        config.bitrate = Some(moq_net::bandwidth::Rate::from_bps(bitrate.into()));
        config.join = NEVER;
        config.color = shape.color;
        match encode::Encoder::new(&config) {
            Ok(encoder) => Some(Self { encoder, framerate }),
            Err(e) => {
                tracing::debug!("no encoder in the system: {e}");
                None
            }
        }
    }

    fn name(&self) -> &str {
        match self.encoder.name() {
            "videotoolbox" => "VideoToolbox",
            "mediafoundation" => "Media Foundation",
            "vaapi" => "VA-API",
            "nvenc" => "NVENC",
            other => other,
        }
    }

    fn encode(&mut self, frame: &Frame, whole: bool, out: Out<'_>) -> Result<(), String> {
        if whole {
            self.encoder.cut().map_err(text)?;
        }
        self.encoder.encode(frame).map_err(text)?;
        while let Some(encoded) = self.encoder.receive().map_err(text)? {
            let time = encoded.timestamp.as_micros().map_or(0, |time| time as u64);
            out(time, encoded.keyframe, &encoded.payload);
        }
        Ok(())
    }

    fn pace(&mut self, bitrate: u32, framerate: u32) -> Result<(), String> {
        // Except VideoToolbox, which reads the time of each picture, they share the rate between as
        // many pictures as they were opened for: fewer pictures would otherwise use less of it.
        let share = if cfg!(target_os = "macos") { 1 } else { self.framerate / framerate.max(1) };
        let bitrate = bitrate.saturating_mul(share.clamp(1, 8));
        self.encoder.set_bitrate(moq_net::bandwidth::Rate::from_bps(bitrate.into())).map_err(text)
    }
}

/// Cisco's file, once the user has it.
pub struct Cisco {
    encoder: openh264::encoder::Encoder,
    size: (u32, u32),
    /// Its settings can only be changed once a picture went through.
    started: bool,
    pace: (u32, u32),
    data: Vec<u8>,
}

/// The finest that is worth sending: beyond, nobody sees a difference, and a still picture weighs
/// more.
const FINEST: u8 = 18;
const COARSEST: u8 = 46;

impl Cisco {
    fn open(api: OpenH264API, shape: Shape, bitrate: u32) -> Option<Self> {
        let color = shape.color.unwrap_or(Color::BT709);
        let hd = color.matrix != Matrix::Bt601;
        let colors = VuiConfig::new()
            .color_primaries(if hd { ColorPrimaries::Bt709 } else { ColorPrimaries::Smpte170M })
            .transfer_characteristics(TransferCharacteristics::Bt709)
            .matrix_coefficients(if hd { MatrixCoefficients::Bt709 } else { MatrixCoefficients::Smpte170M })
            .full_range(color.range == Range::Full);
        let usage = match shape.content {
            Content::Detail => UsageType::ScreenContentRealTime,
            Content::Motion => UsageType::CameraVideoRealTime,
        };
        let config = EncoderConfig::new()
            // Turned on again by `make_room`.
            .background_detection(false)
            // Not there for a screen.
            .adaptive_quantization(shape.content == Content::Motion)
            .bitrate(BitRate::from_bps(bitrate))
            .max_frame_rate(openh264::encoder::FrameRate::from_hz(shape.framerate as f32))
            .rate_control_mode(RateControlMode::Bitrate)
            .qp(QpRange::new(FINEST, COARSEST))
            .skip_frames(true)
            .usage_type(usage)
            // Of a screen, always: a page that is replaced is better sent whole.
            .scene_change_detect(shape.content == Content::Detail)
            .intra_frame_period(IntraFramePeriod::from_num_frames(0))
            .complexity(Complexity::Low)
            .vui(colors);
        let encoder = openh264::encoder::Encoder::with_api_config(api, config).ok()?;
        let pace = (bitrate, shape.framerate);
        Some(Self { encoder, size: shape.size, started: false, pace, data: Vec::new() })
    }

    fn encode(&mut self, frame: &Frame, whole: bool, out: Out<'_>) -> Result<(), String> {
        let planar = frame.surface.to_i420().map_err(text)?;
        let (width, height) = (planar.width() as usize, planar.height() as usize);
        let strides = (width, width / 2, width / 2);
        if (planar.width(), planar.height()) != self.size {
            return Err("another size".into());
        }
        if !self.started {
            let grey = vec![128; picture::planar_len(self.size)];
            let (y, colour) = grey.split_at(width * height);
            let (u, v) = colour.split_at(colour.len() / 2);
            self.encoder.encode(&YUVSlices::new((y, u, v), (width, height), strides)).map_err(text)?;
            self.make_room()?;
            self.started = true;
            self.set_pace(self.pace)?;
        }
        if whole {
            self.encoder.force_intra_frame();
        }
        let slices = YUVSlices::new((planar.y(), planar.u(), planar.v()), (width, height), strides);
        let stream = self.encoder.encode(&slices).map_err(text)?;
        self.data.clear();
        stream.write_vec(&mut self.data);
        // Empty when it skips one, for not going over the rate.
        if !self.data.is_empty() {
            out(micros(frame), stream.frame_type() == FrameType::IDR, &self.data);
        }
        Ok(())
    }

    fn pace(&mut self, bitrate: u32, framerate: u32) -> Result<(), String> {
        if self.started && self.pace != (bitrate, framerate) {
            self.set_pace((bitrate, framerate))?;
        }
        self.pace = (bitrate, framerate);
        Ok(())
    }

    fn set_pace(&mut self, (bitrate, framerate): (u32, u32)) -> Result<(), String> {
        let bitrate = i32::try_from(bitrate).unwrap_or(i32::MAX);
        let mut rate = sys::SBitrateInfo { iLayer: sys::SPATIAL_LAYER_ALL, iBitrate: bitrate };
        let mut frames = framerate.max(1) as f32;
        // It refuses a rate above the most, and a most below the rate: whichever way it moves, one
        // of the two orders works.
        let _ = self.set(sys::ENCODER_OPTION_MAX_BITRATE, &mut rate);
        self.set(sys::ENCODER_OPTION_BITRATE, &mut rate)?;
        self.set(sys::ENCODER_OPTION_MAX_BITRATE, &mut rate)?;
        self.set(sys::ENCODER_OPTION_FRAME_RATE, &mut frames)
    }

    /// Its buffer holds about one raw picture, while it needs up to one and a half: a whole picture
    /// of pure noise would close it. Without sharing the work between threads, which we do not use,
    /// it takes twice as much, but only once its settings change.
    fn make_room(&mut self) -> Result<(), String> {
        let mut params = sys::SEncParamExt::default();
        self.get(sys::ENCODER_OPTION_SVC_ENCODE_PARAM_EXT, &mut params)?;
        params.bUseLoadBalancing = false;
        params.bEnableBackgroundDetection = true;
        self.set(sys::ENCODER_OPTION_SVC_ENCODE_PARAM_EXT, &mut params)
    }

    #[allow(unsafe_code)]
    fn set<T>(&mut self, option: sys::ENCODER_OPTION, value: &mut T) -> Result<(), String> {
        // SAFETY: each option above takes the type that is given with it, and copies it.
        let status = unsafe { self.encoder.raw_api().set_option(option, std::ptr::from_mut(value).cast()) };
        if status == 0 { Ok(()) } else { Err(format!("OpenH264 refuses setting {option}: {status}")) }
    }

    #[allow(unsafe_code)]
    fn get<T>(&mut self, option: sys::ENCODER_OPTION, value: &mut T) -> Result<(), String> {
        // SAFETY: as above, and it writes one.
        let status = unsafe { self.encoder.raw_api().get_option(option, std::ptr::from_mut(value).cast()) };
        if status == 0 { Ok(()) } else { Err(format!("OpenH264 hides setting {option}: {status}")) }
    }
}
