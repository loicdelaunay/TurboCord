//! The process that decodes the video of one person. It opens its codec, gives up its rights, and
//! only then reads the first byte of a stranger. When it cannot give one up, it stops there.

use super::{
    FLAG, Which,
    codec::{self, Decode},
    rights,
    wire::{Answer, Question},
};
use crate::{
    MAX_PIXELS,
    picture::{self, Colours},
};
use moq_video::Frame;
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    process,
};

/// A whole picture that this program made, 320 × 180, and another of 640 × 360: four squares, red,
/// green, blue and white. The first one has the codec load all that it needs while it still may, the
/// second one tells that it still works without its rights.
const SAMPLES: [&[u8]; 2] = [include_bytes!("small.h264"), include_bytes!("large.h264")];

impl Which {
    pub fn to_args(&self) -> Vec<OsString> {
        match self {
            Self::System => vec!["system".into()],
            Self::Cisco(path) => vec!["cisco".into(), path.into()],
            #[cfg(feature = "testing")]
            Self::Built => vec!["built".into()],
            #[cfg(feature = "testing")]
            Self::Probe => vec!["probe".into()],
        }
    }

    fn from_args(kind: &OsStr, path: Option<OsString>) -> Option<Self> {
        match kind.to_str()? {
            "system" => Some(Self::System),
            "cisco" => Some(Self::Cisco(path?.into())),
            #[cfg(feature = "testing")]
            "built" => Some(Self::Built),
            #[cfg(feature = "testing")]
            "probe" => Some(Self::Probe),
            _ => None,
        }
    }
}

/// Never returns when this process was started to decode, does nothing otherwise.
pub fn run() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(FLAG)) {
        return;
    }
    // Read before anything else: neither may be mistaken for what a codec opens.
    let (mut input, mut output) = rights::standard_pipes();
    let ready = (|| {
        let version = args.next()?;
        let way = rights::Way::from_name(&args.next()?)?;
        let which = Which::from_args(&args.next()?, args.next())?;
        if version != env!("CARGO_PKG_VERSION") {
            return None;
        }
        rights::close_the_rest();
        let mut decoder = codec::open(&which)?;
        works(&mut *decoder, SAMPLES[0])?;
        rights::give_up(way, &which)?;
        works(&mut *decoder, SAMPLES[1])?;
        Some(decoder)
    })();
    let Some(decoder) = ready else {
        let _ = Answer::Unable.write(&mut output, &[]);
        process::exit(2)
    };
    serve(decoder, &mut input, &mut output);
    process::exit(0)
}

/// Whether the four colours come out where they should.
fn works(decoder: &mut dyn Decode, sample: &[u8]) -> Option<()> {
    let frame = decoder.decode(sample, true).ok()??;
    let size = (frame.size().width, frame.size().height);
    let image = picture::shown(&frame, size, 0)?;
    let at = |x: u32, y: u32| {
        let from = ((y * size.1 / 4) * size.0 + x * size.0 / 4) as usize * 4;
        let pixel = image.pixels.get(from..from + 3)?;
        Some([pixel[2] > 128, pixel[1] > 128, pixel[0] > 128])
    };
    let seen = [at(1, 1)?, at(3, 1)?, at(1, 3)?, at(3, 3)?];
    let expected = [[true, false, false], [false, true, false], [false, false, true], [true; 3]];
    (seen == expected).then_some(())
}

/// Until the application closes the pipe or ends this process.
fn serve(mut decoder: Box<dyn Decode>, input: &mut File, output: &mut File) {
    let mut data = Vec::new();
    // What was last shown, to say nothing when nothing changed: it would be drawn again.
    let mut before = Shown::default();
    let mut last: Option<Frame> = None;
    if Answer::Ready(decoder.id()).write(output, &[]).is_err() {
        return;
    }
    while let Ok(question) = Question::read(input, &mut data) {
        #[cfg(feature = "testing")]
        if data == REACH {
            let _ = Answer::Ready(rights::reach()).write(output, &[]);
            continue;
        }
        #[cfg(feature = "testing")]
        match &data[..] {
            crate::testing::DIE => process::exit(3),
            crate::testing::HANG => loop {
                std::hint::spin_loop();
            },
            _ => {}
        }
        let mut damaged = false;
        if !data.is_empty() {
            match codec::acceptable(&data, question.keyframe).then(|| decoder.decode(&data, question.keyframe)) {
                Some(Ok(Some(frame))) => last = Some(frame),
                Some(Ok(None)) => {}
                None | Some(Err(())) => damaged = true,
            }
        }
        let answer = match (&last, question.show) {
            _ if damaged => Answer::Damaged,
            (Some(frame), Some(most)) => before.update(frame, most),
            _ => Answer::Nothing,
        };
        let planar: &[u8] = if matches!(answer, Answer::Picture { .. }) { &before.planar } else { &[] };
        if answer.write(output, planar).is_err() {
            return;
        }
    }
}

#[derive(Default)]
struct Shown {
    size: (u32, u32),
    colours: Option<Colours>,
    planar: Vec<u8>,
}

impl Shown {
    fn update(&mut self, frame: &Frame, most: (u32, u32)) -> Answer {
        let from = (frame.size().width, frame.size().height);
        if from.0 < 2 || from.1 < 2 || from.0.saturating_mul(from.1) > MAX_PIXELS {
            return Answer::Damaged;
        }
        let size = picture::fit(from, most);
        let Ok(planar) = picture::planar(frame, size) else { return Answer::Damaged };
        let colours = Colours::of(frame.surface.color(), from);
        if self.size == size && self.colours == Some(colours) && self.planar == planar.data() {
            return Answer::Nothing;
        }
        *self = Self { size, colours: Some(colours), planar: planar.into_data() };
        Answer::Picture { size, colours: colours.to_byte() }
    }
}

/// Asks what this process can still do, in tests.
#[cfg(feature = "testing")]
pub const REACH: &[u8] = b"what can you reach?";
