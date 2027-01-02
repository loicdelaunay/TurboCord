//! Shares a screen or a window of this computer with itself: captured, encoded, decoded by another
//! process, and thrown away. Says what each part costs.
//!
//! ```sh
//! cargo run --release -p turbocord-video --example share                    # what there is
//! cargo run --release -p turbocord-video --example share -- 10 HDMI-1 height=720 rate=30
//! ```
//!
//! `codec=folder` takes Cisco's file from there, as the application does; without it, the codec of
//! the system. `still=file.ppm` writes the last picture that came back.

use parking_lot::Mutex;
use std::{
    collections::BTreeMap,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use turbocord_video::{
    Backend, Content, Controls, Encoded, Event, Host, Image, OpenH264, Received, Settings, Source, System, Viewer,
    ViewerEvent, Watching, run_decoder, this_program,
};

#[derive(Default)]
struct Counts {
    pictures: u32,
    whole: u32,
    bytes: usize,
    images: u32,
    /// From the moment a picture was encoded to the one it came back.
    waits: Vec<Duration>,
    sent: BTreeMap<u32, Instant>,
    last: Option<Image>,
}

#[derive(Clone, Default)]
struct Both {
    counts: Arc<Mutex<Counts>>,
    to: Arc<Mutex<Option<Arc<dyn Watching>>>>,
}

impl Host for Both {
    fn encoded(&mut self, picture: Encoded<'_>) {
        let Encoded { timestamp, keyframe, data, .. } = picture;
        {
            let counts = &mut *self.counts.lock();
            counts.pictures += 1;
            counts.whole += u32::from(keyframe);
            counts.bytes += data.len();
            counts.sent.insert(timestamp, Instant::now());
        }
        if let Some(to) = &*self.to.lock() {
            to.push(Received { timestamp, keyframe, data });
        }
    }
    fn event(&mut self, event: Event) {
        println!("{event:?}");
    }
}

impl Viewer for Both {
    fn image(&mut self, image: Image) {
        let counts = &mut *self.counts.lock();
        counts.images += 1;
        if let Some(sent) = counts.sent.remove(&image.timestamp) {
            counts.waits.push(sent.elapsed());
        }
        counts.sent = counts.sent.split_off(&image.timestamp);
        counts.last = Some(image);
    }
    fn event(&mut self, event: ViewerEvent) {
        println!("{event:?}");
    }
}

fn main() {
    run_decoder();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| args.iter().find_map(|arg| arg.strip_prefix(name)?.strip_prefix('='));
    let number = |name: &str| option(name).and_then(|value| value.parse::<u32>().ok());
    let system = System::new(this_program(), OpenH264::new(option("codec").unwrap_or("/nonexistent")));
    println!("{:?}", system.codecs());
    let offers = system.offers().unwrap();
    let all: Vec<_> = [&offers.screens, &offers.windows, &offers.cameras].into_iter().flatten().collect();
    let Some(name) = args.get(1).filter(|name| !name.contains('=')) else {
        all.iter().for_each(|offer| println!("{offer:?}"));
        return println!("chooser: {}", offers.chooser);
    };
    let seconds: u64 = args[0].parse().unwrap();
    let source = match all.iter().find(|offer| offer.name == *name) {
        Some(offer) => offer.source.clone(),
        None if name == "chooser" => Source::Chooser,
        None => return println!("no {name}"),
    };
    let height = number("height").unwrap_or(720);
    let size = (height * 16 / 9, height);
    let settings = Settings {
        width: size.0,
        height: size.1,
        framerate: number("rate").unwrap_or(30),
        content: if source.is_camera() || option("content") == Some("motion") {
            Content::Motion
        } else {
            Content::Detail
        },
        layers: number("layers").unwrap_or(1) as u8,
        cursor: option("cursor") != Some("no"),
        blur: false,
    };
    let controls = Controls { bitrate: number("bitrate").unwrap_or(4_000_000), ..Controls::default() };
    let both = Both::default();
    let watching: Arc<dyn Watching> = system.watch(Box::new(both.clone())).unwrap().into();
    if option("watch") != Some("no") {
        let shown = number("shown").map_or(size, |height| (height * 16 / 9, height));
        watching.show(Some(shown));
        *both.to.lock() = Some(watching);
    }
    let recording = system.record(source, settings, controls, Box::new(both.clone())).unwrap();
    // Starting is not what lasts.
    thread::sleep(Duration::from_secs(2));
    let before = used();
    *both.counts.lock() = Counts::default();
    let start = Instant::now();
    thread::sleep(Duration::from_secs(seconds));
    let time = start.elapsed().as_secs_f64();
    let after = used();
    drop(recording);
    let counts = &mut *both.counts.lock();
    println!(
        "{:.1} pictures a second, {} whole, {:.0} kb/s; {:.1} shown a second",
        f64::from(counts.pictures) / time,
        counts.whole,
        counts.bytes as f64 * 8.0 / time / 1000.0,
        f64::from(counts.images) / time,
    );
    counts.waits.sort();
    if let Some(middle) = counts.waits.get(counts.waits.len() / 2) {
        let late = counts.waits[counts.waits.len() * 95 / 100];
        println!("from encoded to ready to draw: {middle:.1?}, {late:.1?} for the slowest twentieth");
    }
    for (name, (cpu, memory)) in after {
        let cpu = cpu - before.get(&name).map_or(0.0, |before| before.0);
        let each = cpu * 1000.0 / f64::from(counts.pictures.max(1));
        let memory = memory.map(|memory| format!(", {memory} kB of its own")).unwrap_or_default();
        println!("{name:>16}: {:5.1} % of a core, {each:5.2} ms for each picture{memory}", cpu / time * 100.0);
    }
    if let (Some(path), Some(image)) = (option("still"), &counts.last) {
        let mut out = format!("P6 {} {} 255\n", image.width, image.height).into_bytes();
        out.extend(image.pixels.as_chunks::<4>().0.iter().flat_map(|&[blue, green, red, _]| [red, green, blue]));
        std::fs::write(path, out).unwrap();
    }
}

/// Seconds of processor by thread, then of the process that decodes, with their memory.
#[cfg(target_os = "linux")]
fn used() -> BTreeMap<String, (f64, Option<u64>)> {
    let mut used = BTreeMap::new();
    let seconds = |stat: &str| {
        let fields: Vec<_> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
        (fields[11].parse::<f64>().unwrap() + fields[12].parse::<f64>().unwrap()) / 100.0
    };
    let own = |process: &str| {
        let status = std::fs::read_to_string(format!("/proc/{process}/status")).ok()?;
        status.lines().find_map(|line| line.strip_prefix("RssAnon:")?.trim().strip_suffix(" kB")?.parse().ok())
    };
    for task in std::fs::read_dir("/proc/self/task").unwrap().flatten() {
        let read = |name: &str| std::fs::read_to_string(task.path().join(name)).unwrap_or_default();
        let (name, stat) = (read("comm"), read("stat"));
        if !stat.is_empty() {
            used.entry(name.trim().to_owned()).or_insert((0.0, None)).0 += seconds(&stat);
        }
        for child in read("children").split_whitespace() {
            if let Ok(stat) = std::fs::read_to_string(format!("/proc/{child}/stat")) {
                used.insert("(the decoder)".into(), (seconds(&stat), own(child)));
            }
        }
    }
    used.insert("(all but it)".into(), (seconds(&std::fs::read_to_string("/proc/self/stat").unwrap()), own("self")));
    used
}

#[cfg(not(target_os = "linux"))]
fn used() -> BTreeMap<String, (f64, Option<u64>)> {
    BTreeMap::new()
}
