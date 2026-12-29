//! Tries the sound engine without any server: what the microphone hears comes back, as if other
//! people said it. Says how loud it is, and what it costs.
//!
//! ```sh
//! cargo run -p turbocord-audio --example talk -- devices
//! cargo run --release -p turbocord-audio --example talk -- 10            # for ten seconds
//! cargo run --release -p turbocord-audio --example talk -- 10 people=25 raw
//! cargo run --release -p turbocord-audio --example talk -- 10 in=voice.wav out=result.wav
//! ```
//!
//! `raw` turns the cleaning and the recognition of voices off, `gain` turns the automatic gain on,
//! `muted` starts muted, `test` is the microphone test, `input=` and `output=` choose a device by its
//! identifier. Wear a headset, or the speakers will answer the microphone.

use std::time::{Duration, Instant};
use turbocord_audio::file::Files;
use turbocord_audio::{
    Activation, Backend, Controls, DeviceId, Encoded, Engine, Event, Host, Noise, Playback, Received, Settings, Source,
    system,
};

struct Echo {
    playback: std::sync::mpsc::Receiver<Playback>,
    to: Option<Playback>,
    people: u64,
    sequence: u16,
}

impl Host for Echo {
    fn encoded(&mut self, frame: Encoded<'_>) {
        if self.to.is_none() {
            self.to = self.playback.try_recv().ok();
        }
        self.sequence = self.sequence.wrapping_add(1);
        for person in 0..self.people {
            if let Some(playback) = &self.to {
                playback.push(Received {
                    source: Source { person, screen: false },
                    ssrc: person as u32,
                    sequence: self.sequence,
                    timestamp: frame.timestamp,
                    data: frame.data,
                });
            }
        }
    }

    fn event(&mut self, event: Event) {
        println!("{event:?}");
    }
}

/// Processor time used by the whole program, where the system says it simply.
fn processor() -> Option<Duration> {
    let mut total = 0;
    for thread in std::fs::read_dir("/proc/self/task").ok()? {
        let text = std::fs::read_to_string(thread.ok()?.path().join("schedstat")).ok()?;
        total += text.split(' ').next()?.parse::<u64>().ok()?;
    }
    Some(Duration::from_nanos(total))
}

fn threads() -> usize {
    std::fs::read_dir("/proc/self/task").map_or(0, Iterator::count)
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let has = |word: &str| arguments.iter().any(|argument| argument == word);
    let value = |name: &str| {
        arguments.iter().find_map(|argument| argument.strip_prefix(name)?.strip_prefix('=')).map(str::to_owned)
    };
    if has("devices") {
        println!("{:#?}", system().devices());
        return;
    }
    let seconds: u64 = arguments.first().and_then(|first| first.parse().ok()).unwrap_or(5);
    let files = Files { microphone: value("in").map(Into::into), speakers: value("out").map(Into::into) };
    let backend: Box<dyn Backend> =
        if files.microphone.is_some() || files.speakers.is_some() { Box::new(files) } else { system() };
    let mut settings = Settings {
        input: value("input").map(DeviceId),
        output: value("output").map(DeviceId),
        automatic_gain: has("gain"),
        ..Default::default()
    };
    if has("raw") {
        settings.echo_cancellation = false;
        settings.noise = Noise::Off;
        settings.activation = Activation::Voice { threshold: Some(-60.0) };
    }
    let (sender, playback) = std::sync::mpsc::channel();
    let people = value("people").and_then(|people| people.parse().ok()).unwrap_or(1);
    let host = Echo { playback, to: None, people, sequence: 0 };
    let controls = Controls { muted: has("muted"), monitor: has("test"), ..Default::default() };
    let engine = Engine::start(backend, settings, controls, Box::new(host)).expect("a thread");
    let _ = sender.send(engine.playback());

    std::thread::sleep(Duration::from_secs(2));
    let (start, used, before) = (Instant::now(), processor(), engine.measures());
    for _ in 0..seconds {
        std::thread::sleep(Duration::from_secs(1));
        let levels = engine.levels();
        let microphone = levels.microphone.map_or("closed".into(), |level| format!("{level:.0} dB"));
        let loudest = levels.sources.iter().map(|(_, level)| *level).fold(f32::NEG_INFINITY, f32::max);
        println!("microphone {microphone}{}, others {loudest:.0} dB", if levels.sending { ", sent" } else { "" });
    }
    let after = engine.measures();
    if let (Some(used), Some(now)) = (used, processor()) {
        let share = (now - used).as_secs_f64() / start.elapsed().as_secs_f64();
        println!("processor {:.2} % of a core, {} threads", 100.0 * share, threads());
    }
    println!(
        "waits {} ms, invented {} of {} samples, too late {} times",
        after.delay,
        after.invented - before.invented,
        after.heard - before.heard,
        after.missed - before.missed
    );
    drop(engine);
    std::thread::sleep(Duration::from_millis(500));
    println!("{} threads left", threads());
}
