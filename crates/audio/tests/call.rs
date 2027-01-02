//! Whole calls between engines, with invented devices and an invented network.

use std::collections::BinaryHeap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};
use turbocord_audio::synthetic::{Ear, Synthetic};
use turbocord_audio::{
    Activation, Backend, Clip, Controls, Cue, DeviceState, Encoded, Engine, Error, Event, Host, Playback, Received,
    Recorder, Ring, Settings, Source, Track,
};

/// The tone of each person, far enough from the others and their multiples.
const TONES: [f32; 4] = [440.0, 610.0, 830.0, 1130.0];
/// Of [`turbocord_audio::synthetic::LOUDNESS`].
const LEVEL: f32 = -12.04;

struct Frame {
    from: usize,
    sequence: u16,
    timestamp: u32,
    data: Vec<u8>,
}

#[derive(Default)]
struct Diary {
    frames: Vec<(u32, Vec<u8>)>,
    events: Vec<Event>,
}

struct Wire {
    number: usize,
    network: Option<Sender<Frame>>,
    sequence: u16,
    diary: Arc<Mutex<Diary>>,
}

impl Host for Wire {
    fn encoded(&mut self, frame: Encoded<'_>) {
        self.diary.lock().unwrap().frames.push((frame.timestamp, frame.data.to_vec()));
        self.sequence = self.sequence.wrapping_add(1);
        if let Some(network) = &self.network {
            let _ = network.send(Frame {
                from: self.number,
                sequence: self.sequence,
                timestamp: frame.timestamp,
                data: frame.data.to_vec(),
            });
        }
    }

    fn event(&mut self, event: Event) {
        self.diary.lock().unwrap().events.push(event);
    }
}

/// One call at a time: they are played for real, and must not make each other late.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct Person {
    engine: Engine,
    ear: Ear,
    diary: Arc<Mutex<Diary>>,
}

impl Person {
    fn new(number: usize, tone: Option<f32>, network: Option<Sender<Frame>>, settings: Settings) -> Self {
        Self::with(number, Synthetic::new(tone), network, settings)
    }

    fn with(
        number: usize,
        (devices, ear): (Synthetic, Ear),
        network: Option<Sender<Frame>>,
        settings: Settings,
    ) -> Self {
        let diary = Arc::new(Mutex::new(Diary::default()));
        let wire = Wire { number, network, sequence: 65_500, diary: diary.clone() };
        let controls = Controls { muted: false, ..Default::default() };
        let engine = Engine::start(Box::new(devices), settings, controls, Box::new(wire)).unwrap();
        Self { engine, ear, diary }
    }

    fn alone(tone: Option<f32>) -> Self {
        Self::new(0, tone, None, Synthetic::settings())
    }

    fn events(&self) -> Vec<Event> {
        self.diary.lock().unwrap().events.clone()
    }

    fn frames(&self) -> usize {
        self.diary.lock().unwrap().frames.len()
    }
}

#[derive(Clone, Copy, Default)]
struct Weather {
    /// In percent.
    loss: u32,
    /// The mean of the random part of the delay, in milliseconds.
    jitter: f32,
}

struct Dice(u64);

impl Dice {
    /// From 0 to 1.
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Carries each frame to all the others.
fn network(frames: Receiver<Frame>, everybody: Vec<Playback>, weather: Weather) {
    let mut dice = Dice(0x2545_F491_4F6C_DD1D);
    let mut waiting: BinaryHeap<(std::cmp::Reverse<Instant>, usize)> = BinaryHeap::new();
    let mut kept = Vec::new();
    let mut open = true;
    while open || !waiting.is_empty() {
        while let Some((std::cmp::Reverse(when), _)) = waiting.peek() {
            if *when > Instant::now() {
                break;
            }
            let (_, index) = waiting.pop().unwrap();
            let (to, frame): &(usize, Arc<Frame>) = &kept[index];
            everybody[*to].push(Received {
                source: Source { person: frame.from as u64, screen: false },
                ssrc: 1000 + frame.from as u32,
                sequence: frame.sequence,
                timestamp: frame.timestamp,
                data: &frame.data,
            });
        }
        let pause = waiting.peek().map_or(Duration::from_millis(50), |(when, _)| {
            when.0.saturating_duration_since(Instant::now()).min(Duration::from_millis(50))
        });
        match frames.recv_timeout(pause) {
            Ok(frame) => {
                let frame = Arc::new(frame);
                for to in (0..everybody.len()).filter(|to| *to != frame.from) {
                    if dice.roll() * 100.0 < weather.loss as f32 {
                        continue;
                    }
                    let delay = -(1.0 - dice.roll()).ln() * weather.jitter;
                    waiting.push((
                        std::cmp::Reverse(Instant::now() + Duration::from_secs_f32(delay / 1000.0)),
                        kept.len(),
                    ));
                    kept.push((to, frame.clone()));
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                open = false;
                thread::sleep(pause);
            }
        }
    }
}

fn call(count: usize, weather: Weather) -> Vec<Person> {
    connect(weather, |network| {
        (0..count)
            .map(|number| Person::new(number, Some(TONES[number]), Some(network.clone()), Synthetic::settings()))
            .collect()
    })
}

fn connect(weather: Weather, people: impl Fn(Sender<Frame>) -> Vec<Person>) -> Vec<Person> {
    let (sender, frames) = channel();
    let people = people(sender);
    let everybody = people.iter().map(|person| person.engine.playback()).collect();
    thread::spawn(move || network(frames, everybody, weather));
    people
}

fn wait(what: &str, limit: Duration, condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < limit, "waited too long: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Lets that much be played.
fn listen(person: &Person, during: Duration) {
    let until = person.ear.time() + during;
    wait("the sound", 20 * during, || person.ear.time() >= until);
}

const BAD: Weather = Weather { loss: 5, jitter: 10.0 };

/// Lets some time pass during which this computer kept up with the sound, to judge what was played
/// then. One busy with something else makes holes of its own, which say nothing of the engine.
fn undisturbed(people: &[Person], during: Duration) {
    let missed = || people.iter().map(|person| person.engine.measures().missed).sum::<u32>();
    for _ in 0..100 {
        let before = missed();
        listen(&people[0], during);
        // Told a little later than it happens.
        thread::sleep(Duration::from_millis(50));
        if missed() == before {
            return;
        }
    }
    panic!("this computer is always late: nothing can be judged");
}

/// Checks the share of the sound made up while waiting, for each person. A computer busy with
/// something else is late by itself, and that counts too: it gets a few chances, and the tests of
/// the mixer check the same without a real clock.
fn check_invented(people: &[Person], during: Duration, most: f32) {
    for chance in 1.. {
        let before: Vec<_> = people.iter().map(|person| person.engine.measures()).collect();
        listen(&people[0], during);
        let mut disturbed = false;
        let mut worst = 0f32;
        for (person, before) in people.iter().zip(before) {
            let after = person.engine.measures();
            let share = (after.invented - before.invented) as f32 / (after.heard - before.heard) as f32;
            let missed = after.missed - before.missed;
            println!("invented {:.2} %, waits {} ms, too late {missed} times", 100.0 * share, after.delay);
            disturbed |= missed > 0;
            worst = worst.max(share);
        }
        if worst < most {
            return;
        }
        assert!(disturbed && chance < 6, "{worst} of the sound is invented");
    }
}

/// Whether each one hears the tones of all the others, and them alone.
fn check_tones(people: &[Person], during: Duration, most: f32) {
    for (number, person) in people.iter().enumerate() {
        let others: Vec<f32> = (0..people.len()).filter(|other| *other != number).map(|other| TONES[other]).collect();
        let noise = person.ear.invented(&others, during);
        let levels: Vec<f32> = others.iter().map(|tone| person.ear.level(*tone, during)).collect();
        let own = person.ear.level(TONES[number], during);
        println!("{number} hears {levels:.2?} dB, itself {own:.0} dB, noise {:.3} %", 100.0 * noise);
        assert!(levels.iter().all(|level| (level - LEVEL).abs() < 1.0), "{levels:?}");
        assert!(own < -40.0, "hears oneself");
        assert!(noise < most, "{number}: {noise} of the sound is no tone");
    }
}

#[test]
fn each_tone_comes_out_at_the_others() {
    let _turn = turn();
    let people = call(3, Weather::default());
    listen(&people[0], Duration::from_secs(2));
    let during = Duration::from_secs(4);
    check_invented(&people, during, 0.01);
    let during = Duration::from_millis(400);
    undisturbed(&people, during);
    check_tones(&people, during, 0.01);
}

#[test]
fn a_bad_network_leaves_tones_clean() {
    let _turn = turn();
    let people = call(2, BAD);
    let during = Duration::from_secs(8);
    listen(&people[0], Duration::from_secs(2) + during);
    check_tones(&people, during, 0.05);
}

/// Voices are better protected than tones: each frame repeats the previous one when it matters.
/// With all the usual cleaning, which must let them through.
#[test]
fn a_bad_network_is_hardly_heard_on_voices() {
    let _turn = turn();
    let people = connect(BAD, |network| {
        [120.0, 210.0]
            .into_iter()
            .enumerate()
            .map(|(number, pitch)| {
                Person::with(number, Synthetic::voice(pitch), Some(network.clone()), Settings::default())
            })
            .collect()
    });
    listen(&people[0], Duration::from_secs(2));
    let during = Duration::from_secs(8);
    check_invented(&people, during, 0.05);
    for person in &people {
        let sound = person.ear.played(during);
        let level = (sound.iter().map(|sample| sample * sample).sum::<f32>() / sound.len() as f32).sqrt();
        println!("voice at {level}");
        assert!(level > 0.03, "{level}");
    }
}

#[test]
fn volumes_silence_and_the_limit() {
    let _turn = turn();
    let people = call(2, Weather::default());
    let (one, other) = (&people[0], Source { person: 1, screen: false });
    let short = Duration::from_millis(300);
    let level = |expected: f32| {
        listen(one, Duration::from_millis(700));
        undisturbed(&people, short);
        let level = one.ear.level(TONES[1], short);
        assert!((level - expected).abs() < 1.0, "{level} instead of {expected}");
    };
    level(LEVEL);
    one.engine.set_volume(other, 0.5);
    level(LEVEL - 6.02);
    // Four times 0.25: it has to be held back, and stays a clean tone.
    one.engine.set_volume(other, 4.0);
    level(-1.0);
    let peak = one.ear.played(short).iter().fold(0f32, |peak, sample| peak.max(sample.abs()));
    assert!(peak < 0.9, "{peak}");
    assert!(one.ear.invented(&[TONES[1]], short) < 0.01);
    one.engine.set_volume(other, 0.0);
    listen(one, Duration::from_millis(1200));
    assert!(one.ear.played(short).iter().all(|sample| *sample == 0.0));
    // A volume that is not a number is no volume.
    one.engine.set_volume(other, f32::NAN);
    one.engine.configure(Settings { output_volume: 0.5, ..Synthetic::settings() });
    level(LEVEL - 6.02);
}

#[test]
fn muting_closes_the_microphone_and_sleeping_costs_nothing() {
    let _turn = turn();
    let people = call(2, Weather::default());
    let (one, two) = (&people[0], &people[1]);
    wait("speech", Duration::from_secs(5), || one.frames() > 20);
    one.engine.control(Controls { muted: true, ..Default::default() });
    wait("closing", Duration::from_secs(2), || !one.ear.open().0);
    let count = one.frames();
    listen(two, Duration::from_millis(600));
    assert_eq!(one.frames(), count, "sent while muted");
    {
        let diary = one.diary.lock().unwrap();
        let last: Vec<_> = diary.frames.iter().rev().take(5).map(|(_, data)| data.as_slice()).collect();
        assert_eq!(last, [&[0xF8, 0xFF, 0xFE]; 5]);
        assert!(diary.frames.windows(2).all(|pair| pair[1].0 - pair[0].0 >= 960), "times go back");
    }
    assert_eq!(one.events().last(), Some(&Event::Speaking { source: None, on: false }));
    assert!(two.events().contains(&Event::Speaking { source: Some(Source { person: 0, screen: false }), on: false }));
    assert!(two.ear.level(TONES[0], Duration::from_millis(300)) < -60.0);
    assert!(one.engine.levels().microphone.is_none());
    // Still heard while muted.
    assert!((one.ear.level(TONES[1], Duration::from_millis(300)) - LEVEL).abs() < 1.0);

    one.engine.control(Controls { muted: true, deafened: true, ..Default::default() });
    wait("closing", Duration::from_secs(2), || one.ear.open() == (false, false));
    assert_eq!(one.events().last(), Some(&Event::Output(DeviceState::Closed)));
    // A sound of the application opens the speakers for a moment.
    one.engine.play(Cue::Muted);
    wait("the cue", Duration::from_secs(2), || one.ear.open().1);
    wait("the end of the cue", Duration::from_secs(2), || !one.ear.open().1);
    // So does a telephone, which goes on until it is stopped, without a microphone.
    let still = Controls { deafened: true, ..Default::default() };
    one.engine.control(Controls { ring: Some(Ring::Called), ..still });
    let loud = || one.ear.played(Duration::from_millis(300)).iter().any(|sample| sample.abs() > 0.05);
    wait("ringing", Duration::from_secs(5), loud);
    let time = one.ear.time();
    wait("another time", Duration::from_secs(20), || one.ear.time() > time + Duration::from_secs(3) && loud());
    assert_eq!(one.ear.open(), (false, true));
    one.engine.control(still);
    wait("silence", Duration::from_secs(2), || one.ear.open() == (false, false));

    one.engine.control(Controls { muted: false, ..Default::default() });
    wait("both again", Duration::from_secs(2), || one.ear.open() == (true, true));
    listen(two, Duration::from_millis(1500));
    assert!((two.ear.level(TONES[0], Duration::from_millis(300)) - LEVEL).abs() < 1.0);
    assert!((one.ear.level(TONES[1], Duration::from_millis(300)) - LEVEL).abs() < 1.0);
}

#[test]
fn nothing_is_left_after_the_call() {
    let _turn = turn();
    let person = Person::alone(Some(440.0));
    wait("devices", Duration::from_secs(2), || person.ear.open() == (true, true));
    let (playback, ear, diary) = (person.engine.playback(), person.ear.clone(), person.diary.clone());
    let started = Instant::now();
    drop(person);
    assert!(started.elapsed() < Duration::from_millis(50), "hanging up waits");
    wait("closing", Duration::from_secs(2), || ear.open() == (false, false));
    // The host was given back, and with it the thread is over.
    wait("the end", Duration::from_secs(2), || Arc::strong_count(&diary) == 1);
    let source = Source { person: 1, screen: false };
    playback.push(Received { source, ssrc: 1, sequence: 1, timestamp: 0, data: &[0xF8, 0xFF, 0xFE] });
    playback.forget(source);
}

#[test]
fn devices_come_back_after_being_pulled_out() {
    let _turn = turn();
    let people = call(2, Weather::default());
    let one = &people[0];
    wait("devices", Duration::from_secs(2), || one.ear.open() == (true, true));
    listen(one, Duration::from_millis(500));
    one.ear.unplug(true);
    wait("the loss", Duration::from_secs(3), || {
        let events = one.events();
        events.contains(&Event::Input(DeviceState::Failed(Error::Lost)))
            && events.contains(&Event::Output(DeviceState::Failed(Error::NoDevice)))
    });
    assert_eq!(one.ear.open(), (false, false));
    one.ear.unplug(false);
    wait("the return", Duration::from_secs(8), || one.ear.open() == (true, true));
    listen(one, Duration::from_millis(1500));
    let short = Duration::from_millis(500);
    assert!((one.ear.level(TONES[1], short) - LEVEL).abs() < 1.0);
    assert!((people[1].ear.level(TONES[0], short) - LEVEL).abs() < 1.0);
}

#[test]
fn a_chosen_device_that_is_not_there_is_replaced() {
    let _turn = turn();
    let (mut devices, _) = Synthetic::new(Some(440.0));
    let real = devices.devices().unwrap();
    let missing = Some(turbocord_audio::DeviceId("a headset left at work".into()));
    let settings = Settings { input: missing.clone(), output: missing, ..Synthetic::settings() };
    let person = Person::new(0, Some(440.0), None, settings);
    wait("devices", Duration::from_secs(2), || person.ear.open() == (true, true));
    let opened = Event::Input(DeviceState::Open(real.inputs[0].name.clone()));
    wait("its name", Duration::from_secs(2), || person.events().contains(&opened));
    // Choosing a microphone leaves the speakers alone.
    let played = person.events().len();
    person.engine.configure(Settings { input: Some(real.inputs[0].id.clone()), ..Synthetic::settings() });
    listen(&person, Duration::from_millis(500));
    assert!(person.ear.open().0);
    assert!(person.events().len() > played || person.ear.open().1);
}

#[test]
fn without_a_microphone_one_still_listens() {
    let _turn = turn();
    let (sender, frames) = channel();
    let deaf = Person::new(0, None, None, Synthetic::settings());
    let speaks = Person::new(1, Some(TONES[1]), Some(sender), Synthetic::settings());
    let everybody = vec![deaf.engine.playback(), speaks.engine.playback()];
    thread::spawn(move || network(frames, everybody, Weather::default()));
    listen(&deaf, Duration::from_secs(2));
    assert!((deaf.ear.level(TONES[1], Duration::from_millis(500)) - LEVEL).abs() < 1.0);
    assert!(deaf.events().contains(&Event::Input(DeviceState::Failed(Error::NoDevice))));
}

#[test]
fn the_microphone_test_sends_nothing() {
    let _turn = turn();
    let people = [Person::alone(Some(440.0))];
    let person = &people[0];
    wait("speech", Duration::from_secs(5), || person.frames() > 5);
    person.engine.control(Controls { monitor: true, ..Default::default() });
    listen(person, Duration::from_millis(500));
    let count = person.frames();
    let short = Duration::from_millis(300);
    listen(person, Duration::from_millis(500));
    undisturbed(&people, short);
    assert_eq!(person.frames(), count);
    let level = person.ear.level(440.0, short);
    assert!((level - LEVEL).abs() < 1.0, "{level}");
    assert!(person.ear.invented(&[440.0], short) < 0.01);
    let microphone = microphone(person).unwrap();
    assert!((microphone - LEVEL).abs() < 1.0, "{microphone}");
    // What the test shows: this would be sent, that would not.
    let levels = person.engine.levels();
    assert!(levels.passing && !levels.sending);
    // Once open, it takes 3 decibels less to stay so.
    let deaf = Activation::Voice { threshold: Some(LEVEL + 6.0) };
    person.engine.configure(Settings { activation: deaf, ..Synthetic::settings() });
    wait("silence", Duration::from_secs(2), || !person.engine.levels().passing);
}

/// Levels are only kept while someone looks: the first look finds nothing yet.
fn microphone(person: &Person) -> Option<f32> {
    person.engine.levels();
    thread::sleep(Duration::from_millis(100));
    person.engine.levels().microphone
}

#[test]
fn a_key_or_a_threshold_decides_what_leaves() {
    let _turn = turn();
    let keyed = Settings { activation: Activation::PushToTalk { release: 100 }, ..Synthetic::settings() };
    let person = Person::new(0, Some(440.0), None, keyed);
    wait("the microphone", Duration::from_secs(2), || person.ear.open().0);
    listen(&person, Duration::from_millis(300));
    assert_eq!(person.frames(), 0);
    let held = Controls { muted: false, talking: true, ..Default::default() };
    person.engine.control(held);
    let since = person.ear.time();
    listen(&person, Duration::from_millis(500));
    assert!(microphone(&person).is_some());
    person.engine.control(Controls { talking: false, ..held });
    // Then 100 ms before closing. One frame for each 20 ms, and those of silence.
    let expected = ((person.ear.time() - since).as_millis() / 20 + 5) as usize;
    listen(&person, Duration::from_millis(500));
    let count = person.frames();
    assert!(count.abs_diff(expected) < 13, "{count} frames instead of {expected}");
    let spoke = |on| Event::Speaking { source: None, on };
    assert!(person.events().ends_with(&[spoke(true), spoke(false)]));

    // Just over the level of the tone, then just under it.
    let threshold = |level| Settings { activation: Activation::Voice { threshold: Some(level) }, ..keyed_off() };
    person.engine.configure(threshold(LEVEL + 3.0));
    listen(&person, Duration::from_millis(500));
    assert_eq!(person.frames(), count);
    person.engine.configure(threshold(LEVEL - 3.0));
    wait("speech", Duration::from_secs(2), || person.frames() > count + 5);
    person.ear.hush(true);
    listen(&person, Duration::from_millis(800));
    assert_eq!(person.diary.lock().unwrap().frames.last().unwrap().1, [0xF8, 0xFF, 0xFE]);
}

/// Neither the end of the test nor the choice of a key is a key held: nothing said then may leave.
#[test]
fn only_the_key_opens_the_microphone() {
    let _turn = turn();
    let keyed = Settings { activation: Activation::PushToTalk { release: 1000 }, ..Synthetic::settings() };
    let person = Person::new(0, Some(440.0), None, keyed.clone());
    let call = Controls { muted: false, ..Default::default() };
    person.engine.control(Controls { monitor: true, ..call });
    wait("oneself", Duration::from_secs(3), || person.engine.levels().passing);
    person.engine.control(call);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(person.frames(), 0, "heard by the others once the test is over");

    person.engine.configure(keyed_off());
    wait("speech", Duration::from_secs(3), || person.frames() > 5);
    person.engine.configure(keyed);
    thread::sleep(Duration::from_millis(100));
    let count = person.frames();
    thread::sleep(Duration::from_millis(400));
    // The frames of silence.
    assert!(person.frames() - count <= 5, "{} frames without the key", person.frames() - count);
    assert!(!person.engine.levels().sending);
}

fn keyed_off() -> Settings {
    Synthetic::settings()
}

/// Two seconds of a tone, as a voice message.
fn recorded(tone: f32) -> Arc<Clip> {
    let (devices, _ear) = Synthetic::new(Some(tone));
    let recorder = Recorder::start(Box::new(devices), &Synthetic::settings(), Duration::from_secs(2)).unwrap();
    wait("the end", Duration::from_secs(20), || recorder.progress(0).duration >= Duration::from_secs(2));
    Clip::read(&recorder.finish().unwrap().file, Duration::from_secs(60)).unwrap()
}

#[test]
fn sounds_of_the_soundboard_follow_deafening_and_what_one_listens_to_does_not() {
    let _turn = turn();
    let (clip, short) = (recorded(1000.0), Duration::from_millis(300));
    let person = Person::new(0, None, None, Synthetic::settings());
    wait("the speakers", Duration::from_secs(3), || person.ear.open().1);
    person.engine.effect(clip.clone(), 0.5);
    wait("the sound", Duration::from_secs(3), || person.ear.level(1000.0, short) > LEVEL - 8.0);
    listen(&person, Duration::from_millis(300));
    let level = person.ear.level(1000.0, short);
    assert!((level - LEVEL + 6.02).abs() < 1.5, "half as strong: {level}");

    // Deafened, it stops at once, and another one is not even kept for later.
    let deaf = Controls { muted: true, deafened: true, ..Default::default() };
    person.engine.control(deaf);
    wait("silence", Duration::from_secs(3), || !person.ear.open().1);
    person.engine.effect(clip.clone(), 1.0);
    thread::sleep(short);
    assert!(!person.ear.open().1);

    // What we want to listen to is heard all the same, and only opens the speakers meanwhile.
    let track = Track::new(clip.clone());
    person.engine.listen(Some(track.clone()));
    wait("the message", Duration::from_secs(3), || person.ear.level(1000.0, short) > LEVEL - 1.0);
    track.pause(true);
    person.engine.listen(Some(track.clone()));
    wait("a pause", Duration::from_secs(3), || !person.ear.open().1);
    assert!(!track.is_over() && !person.events().contains(&Event::Listened));
    track.go_to(Duration::from_millis(1700));
    track.pause(false);
    person.engine.listen(Some(track.clone()));
    wait("the end", Duration::from_secs(5), || person.events().contains(&Event::Listened));
    assert!(track.is_over());
    assert_eq!(track.position(), clip.duration());
    wait("the speakers", Duration::from_secs(3), || !person.ear.open().1);

    // Another one takes its place, and giving nothing stops it.
    let (first, second) = (Track::new(clip.clone()), Track::new(clip));
    person.engine.listen(Some(first.clone()));
    person.engine.listen(Some(second.clone()));
    wait("another one", Duration::from_secs(3), || first.is_over());
    assert!(!second.is_over());
    person.engine.listen(None);
    wait("nothing", Duration::from_secs(3), || second.is_over());
}

#[test]
fn what_nobody_can_play_is_over_soon() {
    let _turn = turn();
    let clip = recorded(1000.0);
    let person = Person::new(0, None, None, Synthetic::settings());
    person.engine.control(Controls { deafened: true, ..Default::default() });
    person.ear.unplug(true);
    let track = Track::new(clip);
    person.engine.listen(Some(track.clone()));
    wait("the end", Duration::from_secs(10), || track.is_over());
    assert_eq!(track.problem(), Some(Error::NoDevice));
}
