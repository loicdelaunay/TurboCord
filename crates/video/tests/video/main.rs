//! Pictures through real codecs and real processes: from a source that the test draws, to what
//! comes back from the process that decodes them. That process is this very program, started again:
//! hence a `main` of our own.

#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod x11;

use parking_lot::{Condvar, Mutex, MutexGuard};
use std::{
    panic,
    sync::Arc,
    time::{Duration, Instant},
};
use turbocord_video::{
    Backend, Codec, Content, Controls, Encoded, Error, Event, Format, Host, Image, Received, Recording, Settings,
    System, Viewer, ViewerEvent, Watching, run_decoder,
    testing::{self, Painter},
    this_program,
};

/// For things that take milliseconds, on machines that sometimes stop for seconds.
const LONG: Duration = Duration::from_secs(60);

fn main() {
    run_decoder();
    #[cfg(target_os = "linux")]
    let servers = (x11::server(), portal::servers());
    #[cfg_attr(windows, expect(unused_mut, reason = "the other systems have more"))]
    let mut tests: Vec<(&str, fn())> = vec![
        ("a_decoder_reaches_nothing", a_decoder_reaches_nothing),
        ("every_picture_arrives_in_order", every_picture_arrives_in_order),
        ("a_loss_asks_for_a_whole_picture", a_loss_asks_for_a_whole_picture),
        ("damage_stops_that_video_alone", damage_stops_that_video_alone),
        ("a_dead_decoder_is_started_again_a_few_times", a_dead_decoder_is_started_again_a_few_times),
        ("a_stuck_decoder_is_ended", a_stuck_decoder_is_ended),
        ("two_layers_and_only_what_is_watched", two_layers_and_only_what_is_watched),
        ("the_rate_is_followed_at_once", the_rate_is_followed_at_once),
        ("a_still_picture_costs_little", a_still_picture_costs_little),
        ("another_size_begins_again", another_size_begins_again),
        ("a_source_that_ends_says_so", a_source_that_ends_says_so),
        ("the_codecs_of_the_system_say_what_they_are", the_codecs_of_the_system_say_what_they_are),
    ];
    #[cfg(target_os = "macos")]
    tests.push(("an_older_system_starts_this_program", an_older_system_starts_this_program));
    #[cfg(target_os = "linux")]
    {
        tests.extend(if servers.0.is_some() { x11::TESTS } else { &[] });
        tests.extend(if servers.1.is_some() { portal::TESTS } else { &[] });
    }
    let wanted: Vec<String> = std::env::args().skip(1).filter(|arg| !arg.starts_with('-')).collect();
    let mut failed = Vec::new();
    for (name, test) in tests {
        if !wanted.is_empty() && !wanted.iter().any(|wanted| name.contains(wanted.as_str())) {
            continue;
        }
        let start = Instant::now();
        let passed = panic::catch_unwind(test).is_ok();
        println!("test {name} ... {} in {:.1?}", if passed { "ok" } else { "FAILED" }, start.elapsed());
        if !passed {
            failed.push(name);
        }
    }
    if !failed.is_empty() {
        eprintln!("failed: {failed:?}");
        #[cfg(target_os = "linux")]
        drop(servers);
        std::process::exit(1);
    }
}

/// What a capture gave.
#[derive(Default)]
struct Sent {
    pictures: Vec<Picture>,
    events: Vec<Event>,
    previews: Vec<Image>,
    /// Where each picture goes at once, when there is somebody.
    to: Option<Arc<dyn Watching>>,
}

struct Picture {
    layer: u8,
    timestamp: u32,
    keyframe: bool,
    data: Vec<u8>,
}

/// What was seen of it.
#[derive(Default)]
struct Seen {
    images: Vec<Image>,
    wanted: usize,
    failed: Option<Error>,
}

struct Log<T>(Arc<(Mutex<T>, Condvar)>);

impl<T> Clone for Log<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Default> Default for Log<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T> Log<T> {
    fn get(&self) -> MutexGuard<'_, T> {
        self.0.0.lock()
    }

    fn change(&self, change: impl FnOnce(&mut T)) {
        change(&mut self.get());
        self.0.1.notify_all();
    }

    /// Until something is so.
    #[track_caller]
    fn wait<R>(&self, what: &str, mut so: impl FnMut(&mut T) -> Option<R>) -> R {
        let mut state = self.get();
        let end = Instant::now() + LONG;
        loop {
            if let Some(result) = so(&mut state) {
                return result;
            }
            assert!(!self.0.1.wait_until(&mut state, end).timed_out(), "never: {what}");
        }
    }
}

impl Host for Log<Sent> {
    fn encoded(&mut self, picture: Encoded<'_>) {
        let Encoded { layer, timestamp, keyframe, data } = picture;
        let to = self.get().to.clone();
        self.change(|sent| sent.pictures.push(Picture { layer, timestamp, keyframe, data: data.to_vec() }));
        if let Some(to) = to.filter(|_| layer == 0) {
            to.push(Received { timestamp, keyframe, data });
        }
    }
    fn preview(&mut self, image: Image) {
        self.change(|sent| sent.previews.push(image));
    }
    fn event(&mut self, event: Event) {
        self.change(|sent| sent.events.push(event));
    }
}

impl Viewer for Log<Seen> {
    fn image(&mut self, image: Image) {
        assert_eq!(image.pixels.len(), image.width as usize * image.height as usize * 4);
        self.change(|seen| seen.images.push(image));
    }
    fn event(&mut self, event: ViewerEvent) {
        self.change(|seen| match event {
            ViewerEvent::KeyframeWanted => seen.wanted += 1,
            ViewerEvent::Failed(error) => seen.failed = Some(error),
        });
    }
}

/// A capture of what the test draws, and what shows it.
struct Stage {
    system: System,
    painter: Painter,
    sent: Log<Sent>,
    recording: Box<dyn Recording>,
}

impl Stage {
    fn new(camera: bool, settings: Settings, controls: Controls) -> Self {
        let painter = Painter::default();
        let system = System::built(this_program(), painter.clone());
        let sent = Log::default();
        let source = Painter::source(camera);
        let recording = system.record(source, settings, controls, Box::new(sent.clone())).unwrap();
        Self { system, painter, sent, recording }
    }

    fn watch(&self, size: (u32, u32)) -> (Arc<dyn Watching>, Log<Seen>) {
        let seen = Log::default();
        let watching: Arc<dyn Watching> = self.system.watch(Box::new(seen.clone())).unwrap().into();
        watching.show(Some(size));
        (watching, seen)
    }

    /// Draws a picture until it is encoded: the capture may still be opening.
    fn paint(&self, number: u32, size: (u32, u32)) {
        let end = Instant::now() + LONG;
        while self.painter.paint(number, size) == 0 {
            assert!(Instant::now() < end, "the capture never started");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// One picture, encoded.
    fn encode(&self, number: u32, size: (u32, u32)) -> Picture {
        self.sent.get().pictures.clear();
        self.paint(number, size);
        self.sent.wait("a picture", |sent| (!sent.pictures.is_empty()).then(|| sent.pictures.remove(0)))
    }
}

fn give(watching: &dyn Watching, picture: &Picture) {
    watching.push(Received { timestamp: picture.timestamp, keyframe: picture.keyframe, data: &picture.data });
}

const SIZE: (u32, u32) = (640, 360);

fn a_decoder_reaches_nothing() {
    let (way, reach) = testing::reach(&this_program()).unwrap();
    println!("a decoder that gave up its rights ({way}) reaches {reach:#06b}");
    // To read a file and to use the network are what Windows leaves without a container.
    let left = if cfg!(windows) && way == "own" { 0b0101 } else { 0 };
    assert_eq!(reach & !left, 0);
}

fn every_picture_arrives_in_order() {
    let stage = Stage::new(false, Settings::default(), Controls::default());
    let (watching, seen) = stage.watch((320, 320));
    seen.wait("the first question", |seen| (seen.wanted == 1).then_some(()));
    stage.sent.change(|sent| sent.to = Some(watching.clone()));
    // Each one waits for the one before: a slow machine gets fewer pictures, not other ones.
    for number in 1..=40 {
        stage.paint(number * 0x0101_0101, SIZE);
        let image = seen.wait("the picture", |seen| {
            let last = seen.images.last()?;
            (testing::number(last) == Some(number * 0x0101_0101)).then(|| last.clone())
        });
        assert_eq!((image.width, image.height), (320, 180), "no larger than it is shown");
    }
    let state = seen.get();
    let numbers: Vec<_> = state.images.iter().map(testing::number).collect();
    assert!(numbers.is_sorted() && !numbers.contains(&None), "{numbers:?}");
    assert!(state.images.is_sorted_by_key(|image| image.timestamp));
    assert_eq!((state.wanted, &state.failed), (1, &None));
    drop(state);
    // Larger, without anything new to decode.
    watching.show(Some((640, 640)));
    seen.wait("the same, larger", |seen| (seen.images.last()?.width == 640).then_some(()));
}

fn a_loss_asks_for_a_whole_picture() {
    let stage = Stage::new(false, Settings::default(), Controls::default());
    let (watching, seen) = stage.watch(SIZE);
    let first = stage.encode(1, SIZE);
    assert!(first.keyframe);
    give(&*watching, &first);
    seen.wait("the first", |seen| (testing::number(seen.images.last()?) == Some(1)).then_some(()));
    let mut damaged = stage.encode(0xffff, SIZE);
    assert!(!damaged.keyframe);
    // The parameter sets are not in this one: damage in the header of the slice itself.
    damaged.data[4..12].fill(0xff);
    give(&*watching, &damaged);
    seen.wait("another question", |seen| (seen.wanted == 2).then_some(()));
    give(&*watching, &stage.encode(3, SIZE));
    stage.recording.ask_keyframe(0);
    let whole = loop {
        let picture = stage.encode(4, SIZE);
        if picture.keyframe {
            break picture;
        }
    };
    give(&*watching, &whole);
    seen.wait("the whole one", |seen| (testing::number(seen.images.last()?) == Some(4)).then_some(()));
    let state = seen.get();
    assert!(!state.images.iter().any(|image| testing::number(image) == Some(3)), "nothing after a hole");
    assert_eq!(state.wanted, 2);
}

fn damage_stops_that_video_alone() {
    let stage = Stage::new(false, Settings::default(), Controls::default());
    let (good, seen) = stage.watch(SIZE);
    let (bad, _) = stage.watch(SIZE);
    let whole = stage.encode(1, SIZE);
    give(&*good, &whole);
    // Always the same dice.
    let mut dice = 0x2545_f491_u32;
    let mut roll = |most: usize| {
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        dice as usize % most
    };
    for _ in 0..300 {
        let mut data = whole.data.clone();
        for _ in 0..=roll(8) {
            let at = roll(data.len());
            data[at] = roll(256) as u8;
        }
        data.truncate(1 + roll(data.len()));
        give(&*bad, &Picture { layer: 0, timestamp: 0, keyframe: true, data });
    }
    let next = stage.encode(2, SIZE);
    give(&*good, &next);
    seen.wait("the other video", |seen| (testing::number(seen.images.last()?) == Some(2)).then_some(()));
    assert_eq!(seen.get().failed, None);
}

fn special(data: &'static [u8]) -> Picture {
    Picture { layer: 0, timestamp: 0, keyframe: true, data: data.to_vec() }
}

fn a_dead_decoder_is_started_again_a_few_times() {
    let stage = Stage::new(false, Settings::default(), Controls::default());
    let (watching, seen) = stage.watch(SIZE);
    let whole = stage.encode(9, SIZE);
    for death in 1..=3 {
        give(&*watching, &special(testing::DIE));
        seen.wait("a new question", |seen| (seen.wanted == death + 1).then_some(()));
        seen.change(|seen| seen.images.clear());
        give(&*watching, &whole);
        seen.wait("the picture", |seen| (testing::number(seen.images.last()?) == Some(9)).then_some(()));
    }
    give(&*watching, &special(testing::DIE));
    let error = seen.wait("the end", |seen| seen.failed.clone());
    assert_eq!(error, Error::Undecodable);
}

fn a_stuck_decoder_is_ended() {
    let stage = Stage::new(false, Settings::default(), Controls::default());
    let (watching, seen) = stage.watch(SIZE);
    let whole = stage.encode(9, SIZE);
    give(&*watching, &special(testing::HANG));
    seen.wait("a new question", |seen| (seen.wanted == 2).then_some(()));
    give(&*watching, &whole);
    seen.wait("the picture", |seen| (testing::number(seen.images.last()?) == Some(9)).then_some(()));
}

fn formats(sent: &mut Sent) -> Option<Vec<Format>> {
    sent.events.drain(..).find_map(|event| match event {
        Event::Formats(formats) => Some(formats),
        Event::Stopped(_) => None,
    })
}

fn two_layers_and_only_what_is_watched() {
    let settings = Settings { layers: 2, content: Content::Motion, ..Settings::default() };
    let none = Controls { wanted: [false; 2], ..Controls::default() };
    let stage = Stage::new(true, settings, none);
    let (small, seen) = stage.watch((1280, 1280));
    stage.paint(1, (1280, 720));
    let formats = stage.sent.wait("the formats", formats);
    assert_eq!(formats.iter().map(|f| (f.width, f.height)).collect::<Vec<_>>(), [(1280, 720), (640, 360)]);
    assert!(stage.sent.get().pictures.is_empty(), "nobody watches");

    // Someone wants the small one, of a picture that is already there.
    stage.recording.control(Controls { wanted: [false, true], ..none });
    let first = stage.sent.wait("the small one", |sent| (!sent.pictures.is_empty()).then(|| sent.pictures.remove(0)));
    assert_eq!((first.layer, first.keyframe), (1, true));
    give(&*small, &first);
    let image = seen.wait("its picture", |seen| seen.images.pop());
    assert_eq!((image.width, image.height, testing::number(&image)), (640, 360, Some(1)));

    stage.recording.control(Controls { wanted: [true, true], preview: Some((100, 100)), ..none });
    stage.paint(2, (1280, 720));
    let [best, second] = stage.sent.wait("both", |sent| {
        let of = |layer| sent.pictures.iter().rposition(|p| p.layer == layer && p.timestamp > first.timestamp);
        let (best, small) = (of(0)?, of(1)?);
        (sent.pictures[best].timestamp == sent.pictures[small].timestamp)
            .then(|| [best, small].map(|at| sent.pictures[at].keyframe))
    });
    assert!(!second, "the small one goes on");
    let _ = best;
    let preview =
        stage.sent.wait("ourselves", |sent| sent.previews.drain(..).find(|image| testing::number(image) == Some(2)));
    assert_eq!((preview.width, preview.height), (100, 56));
}

/// Draws what cannot be compressed, and counts what comes out in the time of the pictures.
fn rate(stage: &Stage, seconds: f64) -> f64 {
    let mut dice = 1u32;
    let (mut bytes, mut first, mut last) = (0, None, 0u32);
    loop {
        stage.sent.change(|sent| sent.pictures.clear());
        dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        stage.painter.paint_noise(dice, SIZE);
        // One that would go over the rate is left out: the next one then.
        std::thread::sleep(Duration::from_millis(10));
        for picture in stage.sent.get().pictures.drain(..) {
            first.get_or_insert(picture.timestamp);
            (bytes, last) = (bytes + picture.data.len(), picture.timestamp);
        }
        let time = f64::from(last.wrapping_sub(first.unwrap_or(last))) / 90_000.0;
        if time >= seconds {
            return bytes as f64 * 8.0 / time;
        }
    }
}

fn the_rate_is_followed_at_once() {
    for (content, camera) in [(Content::Detail, false), (Content::Motion, true)] {
        let settings = Settings { content, ..Settings::default() };
        let controls = Controls { bitrate: 3_000_000, ..Controls::default() };
        let stage = Stage::new(camera, settings, controls);
        stage.paint(1, SIZE);
        let mut rates = Vec::new();
        for bitrate in [3_000_000, 1_000_000, 3_000_000] {
            stage.recording.control(Controls { bitrate, ..controls });
            rate(&stage, 1.0);
            rates.push(rate(&stage, 2.0) / 1000.0);
        }
        println!("{content:?}: 3000, 1000, then 3000 kb/s asked, {rates:.0?} made");
        let [before, low, after] = rates[..] else { unreachable!() };
        // Noise is the worst that there is: some goes over for a while, and pictures are left out.
        assert!(low < 1800.0, "{low}");
        assert!(before < 4200.0 && after < 4200.0 && before > 1.4 * low && after > 1.4 * low);
        let whole = stage.sent.get().events.iter().filter(|event| matches!(event, Event::Formats(_))).count();
        assert_eq!(whole, 1, "the same size all along");
    }
}

fn a_still_picture_costs_little() {
    let stage = Stage::new(false, Settings::default(), Controls::default());
    let (watching, seen) = stage.watch(SIZE);
    stage.sent.change(|sent| sent.to = Some(watching.clone()));
    stage.paint(5, SIZE);
    let all = stage.sent.wait("four seconds", |sent| {
        let (first, last) = (sent.pictures.first()?, sent.pictures.last()?);
        (last.timestamp - first.timestamp > 4 * 90_000)
            .then(|| sent.pictures.iter().map(|p| p.data.len()).collect::<Vec<_>>())
    });
    assert!(all.len() < 14, "sent again a few times, then once a second: {all:?}");
    assert!(all[1..].iter().sum::<usize>() < 20_000, "{all:?}");
    // The same picture again is not drawn again, except while it gets sharper.
    let images = seen.wait("a picture", |seen| (!seen.images.is_empty()).then_some(seen.images.len()));
    assert!(images < all.len(), "{images} of {}", all.len());
}

fn another_size_begins_again() {
    let stage = Stage::new(false, Settings::default(), Controls::default());
    let (watching, seen) = stage.watch((1000, 1000));
    stage.sent.change(|sent| sent.to = Some(watching.clone()));
    for (number, size, expected) in
        [(1, (640, 360), (640, 360)), (2, (400, 800), (360, 720)), (3, (2560, 1440), (1000, 562))]
    {
        stage.paint(number, size);
        let image =
            seen.wait("the picture", |seen| seen.images.pop().filter(|image| testing::number(image) == Some(number)));
        assert_eq!((image.width, image.height), expected);
    }
    let formats: Vec<_> = stage
        .sent
        .get()
        .events
        .iter()
        .map(|event| match event {
            Event::Formats(formats) => (formats[0].width, formats[0].height),
            Event::Stopped(error) => panic!("{error}"),
        })
        .collect();
    assert_eq!(formats, [(640, 360), (360, 720), (1280, 720)]);
}

fn a_source_that_ends_says_so() {
    let stage = Stage::new(false, Settings::default(), Controls::default());
    stage.paint(1, SIZE);
    stage.painter.end(Error::Lost);
    let last = stage.sent.wait("its end", |sent| match sent.events.last()? {
        Event::Stopped(error) => Some(error.clone()),
        Event::Formats(_) => None,
    });
    assert_eq!(last, Error::Lost);
    // Dropped by us, it says nothing.
    let stage = Stage::new(false, Settings::default(), Controls::default());
    stage.paint(1, SIZE);
    let Stage { painter, sent, recording, .. } = stage;
    drop(recording);
    let end = Instant::now() + LONG;
    while painter.paint(2, SIZE) > 0 {
        assert!(Instant::now() < end, "the source stays open");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!sent.get().events.iter().any(|event| matches!(event, Event::Stopped(_))));
}

/// What is missing there is not asked for at start: see `build.rs`.
#[cfg(target_os = "macos")]
fn an_older_system_starts_this_program() {
    let output = std::process::Command::new("otool").arg("-L").arg(this_program()).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let recent = ["ScreenCaptureKit", "VideoToolbox", "AVFoundation"];
    for name in recent {
        let line = text.lines().find(|line| line.contains(&format!("{name}.framework")));
        assert!(line.is_some_and(|line| line.contains("weak")), "{name}: {text}");
    }
}

/// Different on each computer: what it says is what is checked.
fn the_codecs_of_the_system_say_what_they_are() {
    let folder = tempfile::tempdir().unwrap();
    let codec = turbocord_video::OpenH264::new(folder.path());
    let system = System::new(this_program(), codec);
    let codecs = system.codecs();
    println!("the system encodes with {:?} and decodes with {:?}", codecs.encode, codecs.decode);
    assert_ne!(codecs.encode, Codec::OpenH264, "not downloaded");
    let seen = Log::<Seen>::default();
    let watching = system.watch(Box::new(seen.clone())).unwrap();
    watching.show(Some(SIZE));
    match codecs.decode {
        Codec::System(_) => {
            let stage = Stage::new(false, Settings::default(), Controls::default());
            for number in 1..10 {
                give(&*watching, &stage.encode(number, SIZE));
                seen.wait("the picture", |seen| (testing::number(seen.images.last()?) == Some(number)).then_some(()));
            }
        }
        _ => {
            let error = seen.wait("a refusal", |seen| seen.failed.clone());
            assert!(matches!(error, Error::NoCodec(_)));
        }
    }
}
