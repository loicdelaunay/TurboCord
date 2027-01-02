//! Shared screens and cameras, with our own client and a network that loses, delays and narrows.
//!
//! Pictures are never decoded: some are a clip of our own making, the others have the shape of H.264
//! and a content that says which one they are.

use crate::{harness::*, network::Network, voice::*};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::{runtime::Handle, time::sleep};
use turbocord_client::{Endpoints, Quirks, voice::*};
use turbocord_model::{Secret, Snowflake, voice::close};

/// 60 pictures of 640 x 360, a whole one first.
const CLIP: &[u8] = include_bytes!("../data/clip.h264");
const RATE: u64 = 30;
const TICKS: u32 = 90_000 / RATE as u32;

/// A server whose packets go through networks that the tests disturb.
async fn party(count: usize, change: impl FnOnce(&mut turbocord_server::config::Voice)) -> (Party, u16) {
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let server = TestServer::with(|c| {
        c.voice.port = Some(port);
        change(&mut c.voice);
    });
    (Party::of(server, count).await, port)
}

/// Another line to the same server.
async fn line(p: &Party, port: u16) -> Network {
    let network = Network::start(p.server.url.rsplit(':').next().unwrap().parse().unwrap()).await;
    network.lead_to(port);
    network
}

/// Puts everybody in the channel, without a connection for the sound.
async fn gather(p: &mut Party) {
    for i in 0..p.people.len() {
        p.ask(i).await;
    }
}

fn key(p: &Party, owner: usize) -> String {
    format!("guild:{}:{}:{}", p.guild, p.voice, p.people[owner].id)
}

async fn create(p: &mut Party, i: usize) -> Target {
    let wanted = json!({"type": "guild", "guild_id": p.guild, "channel_id": p.voice, "preferred_region": null});
    p.gateways[i].send(18, wanted).await;
    invited(p, i).await
}

async fn watch(p: &mut Party, i: usize, owner: usize) -> Target {
    let key = key(p, owner);
    p.gateways[i].send(20, json!({"stream_key": key})).await;
    invited(p, i).await
}

/// Where to connect, as `i` is told.
async fn invited(p: &mut Party, i: usize) -> Target {
    let id = |v: &Value| Snowflake(v.as_str().unwrap().parse().unwrap());
    let stream = p.gateways[i].expect("STREAM_CREATE").await;
    let server = p.gateways[i].expect("STREAM_SERVER_UPDATE").await;
    assert_eq!(stream["stream_key"], server["stream_key"]);
    let access = Access {
        user: Snowflake(p.people[i].id.parse().unwrap()),
        session: Secret::new(p.gateways[i].ready["session_id"].as_str().unwrap()),
        token: Secret::new(server["token"].as_str().unwrap()),
        endpoint: server["endpoint"].as_str().unwrap().into(),
    };
    Target::stream(id(&stream["rtc_server_id"]), id(&stream["rtc_channel_id"]), access)
}

/// What someone saw and heard.
#[derive(Default)]
struct Eye {
    pictures: Mutex<Vec<Seen>>,
    sounds: AtomicU32,
}

#[derive(Clone)]
struct Seen {
    user: u64,
    timestamp: u32,
    whole: bool,
    data: Vec<u8>,
    at: Instant,
}

impl Receive for Eye {
    fn sound(&self, frame: SoundFrame<'_>) {
        assert!(frame.screen);
        self.sounds.fetch_add(1, Relaxed);
    }

    fn video(&self, frame: VideoFrame<'_>) {
        let VideoFrame { user, timestamp, keyframe, data } = frame;
        let seen = Seen { user: user.0, timestamp, whole: keyframe, data: data.to_vec(), at: Instant::now() };
        self.pictures.lock().push(seen);
    }
}

#[derive(Default)]
struct State {
    status: Option<Status>,
    people: Vec<Person>,
    wanted: Option<[bool; MAX_LAYERS]>,
    rates: Vec<(Instant, u32)>,
    /// Whole pictures asked for, and not made yet.
    due: [bool; MAX_LAYERS],
    asked: u32,
    closed: Option<Reason>,
}

struct Screen {
    user: u64,
    handle: VoiceHandle,
    eye: Arc<Eye>,
    state: Arc<Mutex<State>>,
}

impl Screen {
    fn new(target: Target, video: VideoUse, through: &Network) -> Self {
        Self::at(target, video, through.port)
    }

    /// `web` is where the server answers.
    fn at(mut target: Target, video: VideoUse, web: u16) -> Self {
        target.access.endpoint = format!("127.0.0.1:{web}/voice");
        let origin = format!("http://127.0.0.1:{web}");
        let endpoints = Endpoints {
            name: "test".into(),
            api: format!("{origin}/api/v9").parse().unwrap(),
            gateway: origin.replacen("http", "ws", 1).parse().unwrap(),
            cdn: origin.parse().unwrap(),
            quirks: Quirks::default(),
            remote_auth: None,
        };
        let (eye, state) = (Arc::<Eye>::default(), Arc::<Mutex<State>>::default());
        let mut options = Options::new(eye.clone());
        options.video = video;
        let user = target.access.user.0;
        let (handle, mut events) = connect(&Handle::current(), &endpoints, target, options);
        let shared = state.clone();
        tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                let state = &mut *shared.lock();
                match event {
                    VoiceEvent::Status(status) => state.status = Some(status),
                    VoiceEvent::People(people) => state.people = people,
                    VoiceEvent::KeyframeWanted { layer } => {
                        state.due[usize::from(layer)] = true;
                        state.asked += 1;
                    }
                    VoiceEvent::Bitrate(rate) => state.rates.push((Instant::now(), rate)),
                    VoiceEvent::Wanted(wanted) => state.wanted = Some(wanted),
                    VoiceEvent::Closed(reason) => state.closed = Some(reason),
                    VoiceEvent::Speaking { .. } | VoiceEvent::Code(_) => {}
                }
            }
        });
        Self { user, handle, eye, state }
    }

    #[track_caller]
    fn until(&self, what: &str, mut done: impl FnMut(&State) -> bool) -> impl Future<Output = ()> {
        let (state, place, what) = (self.state.clone(), std::panic::Location::caller(), what.to_owned());
        async move {
            let limit = Instant::now() + Duration::from_secs(40);
            while !done(&state.lock()) {
                assert!(Instant::now() < limit, "never {what} ({place}): {:?}", state.lock().status);
                sleep(Duration::from_millis(5)).await;
            }
        }
    }

    /// Waits for so many pictures of someone.
    #[track_caller]
    fn sees(&self, user: u64, count: usize) -> impl Future<Output = ()> {
        let (eye, place) = (self.eye.clone(), std::panic::Location::caller());
        async move {
            let limit = Instant::now() + Duration::from_secs(40);
            let seen = || eye.pictures.lock().iter().filter(|p| p.user == user).count();
            while seen() < count {
                assert!(Instant::now() < limit, "saw {} of {count} ({place})", seen());
                sleep(Duration::from_millis(5)).await;
            }
        }
    }

    fn want(&self, user: u64, video: u8, pixels: u32) {
        self.handle.want(Snowflake(user), Want { sound: true, video, pixels });
    }

    fn seen(&self, user: u64) -> Vec<Seen> {
        self.eye.pictures.lock().iter().filter(|p| p.user == user).cloned().collect()
    }

    fn rate(&self) -> Option<u32> {
        self.state.lock().rates.last().map(|(_, rate)| *rate)
    }
}

const SIZE: VideoFormat = VideoFormat { width: 1280, height: 720, framerate: 30, bitrate: 3_000_000 };
const SMALL: VideoFormat = VideoFormat { width: 640, height: 360, framerate: 30, bitrate: 600_000 };

/// Which encoder invents the pictures.
#[derive(Clone, Copy, PartialEq)]
enum Making {
    /// The clip, again from its beginning when a whole picture is asked for.
    Clip,
    /// As large as the rate allows, a whole one being eight times larger than the others.
    Shape,
}

/// By quality and timestamp.
type Made = BTreeMap<(usize, u32), Vec<u8>>;

/// Films something until it is dropped. What it made is kept.
struct Camera {
    made: Arc<Mutex<Made>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// The pictures of the clip: one ends where the first slice of another begins.
fn clip() -> Vec<Vec<u8>> {
    let starts: Vec<usize> = (0..CLIP.len() - 5).filter(|i| CLIP[*i..].starts_with(&[0, 0, 0, 1])).collect();
    // `first_mb_in_slice` is 0, written as a single bit.
    let begins = |at: usize| CLIP[at + 4] & 0x1F == 7 || (CLIP[at + 4] & 0x1F == 1 && CLIP[at + 5] & 0x80 != 0);
    let mut cuts: Vec<usize> = starts.into_iter().filter(|at| begins(*at)).collect();
    cuts.push(CLIP.len());
    cuts.windows(2).map(|w| CLIP[w[0]..w[1]].to_vec()).collect()
}

/// A picture with the shape of H.264.
fn shape(layer: usize, number: u32, whole: bool, size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(size + 64);
    if whole {
        out.extend([0, 0, 0, 1, 0x67, 0x42, 0xC0, 0x1F, 0x8C, 0x68, layer as u8 + 1, 0x40]);
        out.extend([0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80]);
    }
    out.extend([0, 0, 0, 1, if whole { 0x65 } else { 0x41 }, 0xB8]);
    out.extend(format!("{layer}:{number}:").bytes());
    // Never a zero: no start code can appear.
    out.extend((0..size as u32).map(|i| (i.wrapping_mul(number | 1) >> 3) as u8 | 1));
    out
}

impl Camera {
    fn film(screen: &Screen, making: Making, formats: &[VideoFormat]) -> Self {
        let formats = formats.to_vec();
        let camera = Self { made: Arc::default(), stop: Arc::default() };
        let (made, stop) = (camera.made.clone(), camera.stop.clone());
        let (sender, state) = (screen.handle.sender(), screen.state.clone());
        tokio::spawn(async move {
            let (pictures, start) = (clip(), Instant::now());
            let (mut number, mut place) = (0u32, 0);
            let mut first = [true; MAX_LAYERS];
            while !stop.load(Relaxed) {
                number += 1;
                sleep((start + Duration::from_millis(1000 / RATE) * number).saturating_duration_since(Instant::now()))
                    .await;
                let (wanted, mut due, rate) = {
                    let state = &mut *state.lock();
                    let wanted = state.wanted.unwrap_or([true; MAX_LAYERS]);
                    let rate = state.rates.last().map_or(1_000_000, |(_, rate)| *rate);
                    (wanted, std::mem::take(&mut state.due), rate)
                };
                for layer in (0..formats.len()).filter(|layer| wanted[*layer]) {
                    let whole = std::mem::take(&mut first[layer]) || std::mem::take(&mut due[layer]);
                    let data = match making {
                        Making::Clip => {
                            place = if whole { 0 } else { (place + 1) % pictures.len() };
                            pictures[place].clone()
                        }
                        Making::Shape => {
                            let part = rate.min(formats[layer].bitrate);
                            // What a whole one takes is taken from the others.
                            let size = part as usize / 8 / RATE as usize * if whole { 8 } else { 1 } * 9 / 10;
                            shape(layer, number, whole, size)
                        }
                    };
                    let timestamp = number * TICKS;
                    let keyframe = data[4] == 0x67;
                    made.lock().insert((layer, timestamp), data.clone());
                    sender.video(layer as u8, Picture { timestamp, keyframe, data: &data });
                }
            }
        });
        camera
    }
}

/// Checks that all that was seen is what was made, in order, whole pictures first. Returns how many
/// were skipped, and the longest time without a new one.
fn check(seen: &[Seen], camera: &Camera, layer: usize) -> (u32, Duration) {
    let made = camera.made.lock();
    assert!(seen.first().is_some_and(|p| p.whole), "{} pictures", seen.len());
    let (mut skipped, mut longest) = (0, Duration::ZERO);
    for picture in seen {
        let original = made.get(&(layer, picture.timestamp)).expect("a picture that nobody made");
        assert!(*original == picture.data, "picture {} is damaged", picture.timestamp / TICKS);
        assert_eq!(picture.whole, original[4] == 0x67);
    }
    for pair in seen.windows(2) {
        let (from, to) = (pair[0].timestamp, pair[1].timestamp);
        assert!(from < to, "{} after {}", to / TICKS, from / TICKS);
        let between = made.range((layer, from + 1)..(layer, to)).count() as u32;
        // After a hole, only a whole one makes sense.
        assert!(between == 0 || pair[1].whole, "a picture without the one before");
        skipped += between;
        longest = longest.max(pair[1].at - pair[0].at);
    }
    (skipped, longest)
}

#[tokio::test(flavor = "multi_thread")]
async fn every_picture_of_a_screen_arrives_as_it_was() {
    let (mut p, port) = party(4, |_| {}).await;
    let network = line(&p, port).await;
    gather(&mut p).await;
    let owner = Screen::new(create(&mut p, 0).await, VideoUse::Screen, &network);
    owner.handle.publish(&[SIZE]);
    owner.handle.sender().speaking(SpeakingFlags::SCREEN);
    let film = Camera::film(&owner, Making::Clip, &[SIZE]);
    owner.until("told that nobody watches", |s| s.wanted == Some([false; 2])).await;
    let a = Screen::new(watch(&mut p, 1, 0).await, VideoUse::Watch, &network);
    let b = Screen::new(watch(&mut p, 2, 0).await, VideoUse::Watch, &network);
    a.until("someone to watch", |s| s.people.iter().any(|x| x.video == Some((1280, 720)))).await;
    sleep(Duration::from_millis(300)).await;
    assert!(a.eye.pictures.lock().is_empty() && owner.handle.measures().packets_sent == 0, "nobody asked for it");

    a.want(owner.user, 100, 0);
    b.want(owner.user, 100, 0);
    a.sees(owner.user, 60).await;
    b.sees(owner.user, 60).await;
    // The sound of the screen goes with it.
    for i in 0..20 {
        owner.handle.sender().sound(i * 960, &[0xFC, 1, 2, 3]);
        sleep(Duration::from_millis(5)).await;
    }
    // Someone who comes late does not wait.
    let late = Screen::new(watch(&mut p, 3, 0).await, VideoUse::Watch, &network);
    late.until("ready", |s| s.people.iter().any(|x| x.state == PersonState::Ready && x.video.is_some())).await;
    late.want(owner.user, 100, 0);
    let asked = Instant::now();
    late.sees(owner.user, 1).await;
    println!("a late viewer waited {:?}", asked.elapsed());
    assert!(asked.elapsed() < Duration::from_millis(2500), "{:?}", asked.elapsed());
    late.sees(owner.user, 30).await;
    for viewer in [&a, &b, &late] {
        assert_eq!(check(&viewer.seen(owner.user), &film, 0).0, 0);
    }
    assert!(a.eye.sounds.load(Relaxed) > 0 && b.eye.sounds.load(Relaxed) > 0);

    // Whoever does not look any more costs nothing, whatever the others do.
    b.want(owner.user, 0, 0);
    sleep(Duration::from_millis(300)).await;
    let (before, received) = (b.seen(owner.user).len(), b.handle.measures().packets_received);
    a.sees(owner.user, a.seen(owner.user).len() + 15).await;
    assert_eq!(b.seen(owner.user).len(), before);
    assert!(b.handle.measures().packets_received - received < 10);
    // Neither does a stream that nobody watches.
    a.want(owner.user, 0, 0);
    drop(late);
    owner.until("alone again", |s| s.wanted == Some([false; 2])).await;
    sleep(Duration::from_millis(200)).await;
    let sent = owner.handle.measures().packets_sent;
    sleep(Duration::from_millis(500)).await;
    assert_eq!(owner.handle.measures().packets_sent, sent);
    // And it begins again.
    let before = a.seen(owner.user).len();
    a.want(owner.user, 100, 0);
    a.sees(owner.user, before + 20).await;
    assert!(a.seen(owner.user)[before].whole);
    p.server.stop().await;
}

/// The stream of the first one, watched by all the others, each with a line of their own.
async fn show(p: &mut Party, port: u16, format: VideoFormat) -> (Vec<Network>, Vec<Screen>) {
    gather(p).await;
    let mut lines = vec![line(p, port).await];
    let owner = Screen::new(create(p, 0).await, VideoUse::Screen, &lines[0]);
    owner.handle.publish(&[format]);
    let mut screens = vec![owner];
    for i in 1..p.people.len() {
        lines.push(line(p, port).await);
        let viewer = Screen::new(watch(p, i, 0).await, VideoUse::Watch, &lines[i]);
        viewer.want(screens[0].user, 100, 0);
        screens.push(viewer);
    }
    (lines, screens)
}

#[tokio::test(flavor = "multi_thread")]
async fn losses_are_made_up_for() {
    let (mut p, port) = party(3, |_| {}).await;
    let (lines, screens) = show(&mut p, port, SIZE).await;
    let [owner, viewers @ ..] = &screens[..] else { panic!() };
    // 2 % each way, thus 4 % between two people, and up to 20 ms of disorder.
    lines.iter().for_each(|line| line.disturb(2, 20));
    let film = Camera::film(owner, Making::Shape, &[SIZE]);
    for viewer in viewers {
        viewer.sees(owner.user, 300).await;
        let seen = viewer.seen(owner.user);
        let (skipped, longest) = check(&seen, &film, 0);
        println!("{} pictures seen, {skipped} skipped, at most {longest:?} without one", seen.len());
        // Two seconds of 10, on a machine that may be very late.
        assert!(skipped <= 60, "{skipped} pictures skipped");
    }
    p.server.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_rate_follows_the_line_of_the_one_who_sends() {
    let (mut p, port) = party(2, |_| {}).await;
    let (lines, screens) = show(&mut p, port, SIZE).await;
    let owner = &screens[0];
    let film = Camera::film(owner, Making::Shape, &[SIZE]);
    owner.until("the best rate", |s| s.rates.last().is_some_and(|(_, rate)| *rate > 2_500_000)).await;
    lines[0].narrow(1_200_000, 0);
    owner.until("a lower one", |s| s.rates.last().is_some_and(|(_, rate)| *rate < 1_200_000)).await;
    sleep(Duration::from_secs(3)).await;
    let narrow = owner.rate().unwrap();
    println!("on 1.2 Mb/s: {narrow}");
    assert!((300_000..1_300_000).contains(&narrow), "{narrow}");
    lines[0].narrow(0, 0);
    owner.until("the best one again", |s| s.rates.last().is_some_and(|(_, rate)| *rate > 2_300_000)).await;
    let seen = screens[1].seen(owner.user);
    println!("{:?} for {} pictures", check(&seen, &film, 0), seen.len());
    p.server.stop().await;
}

/// The server tells the author what the others can receive, unless it is one alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_viewer_lowers_the_rate_and_does_not_ruin_it() {
    let (mut p, port) = party(3, |_| {}).await;
    let (lines, screens) = show(&mut p, port, SIZE).await;
    let owner = &screens[0];
    let film = Camera::film(owner, Making::Shape, &[SIZE]);
    owner.until("the best rate", |s| s.rates.last().is_some_and(|(_, rate)| *rate > 2_500_000)).await;
    // Far below half of what the other one can see.
    lines[2].narrow(0, 500_000);
    sleep(Duration::from_secs(6)).await;
    let shared = owner.rate().unwrap();
    println!("with one viewer on 0.5 Mb/s: {shared}");
    assert!(shared > 1_200_000, "{shared}");
    let (before, start) = (screens[1].seen(owner.user).len(), Instant::now());
    screens[1].sees(owner.user, before + 30).await;
    println!("the other one: 30 pictures in {:?}", start.elapsed());
    check(&screens[1].seen(owner.user), &film, 0);
    // Alone, it is the slow one who decides.
    screens[1].want(owner.user, 0, 0);
    owner.until("a rate for the slow one", |s| s.rates.last().is_some_and(|(_, rate)| *rate < 600_000)).await;
    let before = screens[2].seen(owner.user).len();
    screens[2].sees(owner.user, before + 30).await;
    check(&screens[2].seen(owner.user), &film, 0);
    p.server.stop().await;
}

/// Everybody in the channel itself, with a camera or not.
async fn meet(p: &mut Party, port: u16) -> (Vec<Network>, Vec<Screen>) {
    let (mut lines, mut screens) = (Vec::new(), Vec::new());
    for i in 0..p.people.len() {
        let way = p.ask(i).await;
        let access = Access {
            user: Snowflake(way.user),
            session: Secret::new(&*way.session),
            token: Secret::new(&*way.token),
            endpoint: way.endpoint.clone(),
        };
        lines.push(line(p, port).await);
        let target = Target::guild(Snowflake(way.server), Snowflake(way.channel), access);
        screens.push(Screen::new(target, VideoUse::Camera, &lines[i]));
    }
    (lines, screens)
}

/// Which quality each picture was made in. The content says it.
fn layers(seen: &[Seen]) -> HashMap<u8, usize> {
    let mut found = HashMap::new();
    for picture in seen {
        let at =
            picture.data.windows(2).position(|w| w[0] & 0x1F == [1, 5][usize::from(picture.whole)] && w[1] == 0xB8);
        *found.entry(picture.data[at.unwrap() + 2] - b'0').or_default() += 1;
    }
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn each_viewer_of_a_camera_receives_only_the_quality_asked_for() {
    let (mut p, port) = party(4, |_| {}).await;
    let (_lines, screens) = meet(&mut p, port).await;
    let [owner, large, small, blind] = &screens[..] else { panic!() };
    owner.handle.publish(&[SIZE, SMALL]);
    let film = Camera::film(owner, Making::Shape, &[SIZE, SMALL]);
    large.want(owner.user, 100, 1280 * 720);
    small.want(owner.user, 100, 320 * 180);
    large.sees(owner.user, 60).await;
    small.sees(owner.user, 60).await;
    let (of_large, of_small) = (large.seen(owner.user), small.seen(owner.user));
    // The best one may take a moment to come.
    let last = &of_large[of_large.len() - 20..];
    assert_eq!(layers(last).into_keys().collect::<Vec<_>>(), [0]);
    assert_eq!(layers(&of_small).into_keys().collect::<Vec<_>>(), [1], "{:?}", layers(&of_small));
    check(&of_small, &film, 1);
    assert!(blind.eye.pictures.lock().is_empty() && blind.handle.measures().packets_received < 30);

    // The one drawn large is now drawn small: the best quality is not even encoded any more.
    large.want(owner.user, 100, 320 * 180);
    owner.until("only the small one", |s| s.wanted == Some([false, true])).await;
    let before = large.seen(owner.user).len();
    large.sees(owner.user, before + 60).await;
    let seen = large.seen(owner.user);
    assert_eq!(layers(&seen[seen.len() - 20..]).into_keys().collect::<Vec<_>>(), [1]);
    assert!(seen.windows(2).all(|w| w[0].timestamp < w[1].timestamp), "back in time");
    // Both ways, and with a camera of one's own.
    large.want(owner.user, 100, 1280 * 720);
    small.handle.publish(&[SIZE, SMALL]);
    let _other = Camera::film(small, Making::Shape, &[SIZE, SMALL]);
    large.want(small.user, 50, 0);
    let before = large.seen(owner.user).len();
    large.sees(owner.user, before + 90).await;
    large.sees(small.user, 30).await;
    let seen = large.seen(owner.user);
    assert_eq!(layers(&seen[seen.len() - 20..]).into_keys().collect::<Vec<_>>(), [0]);
    assert_eq!(layers(&large.seen(small.user)).into_keys().collect::<Vec<_>>(), [1]);
    // The end is told.
    owner.handle.publish(&[]);
    large.until("no camera", |s| s.people.iter().any(|x| x.user.0 == owner.user && x.video.is_none())).await;
    p.server.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_narrow_line_gets_the_small_quality_and_leaves_the_others_alone() {
    let (mut p, port) = party(3, |_| {}).await;
    let (lines, screens) = meet(&mut p, port).await;
    let [owner, wide, narrow] = &screens[..] else { panic!() };
    owner.handle.publish(&[SIZE, SMALL]);
    let _film = Camera::film(owner, Making::Shape, &[SIZE, SMALL]);
    lines[2].narrow(0, 1_300_000);
    for viewer in [wide, narrow] {
        viewer.want(owner.user, 100, 1280 * 720);
    }
    sleep(Duration::from_secs(8)).await;
    let last = |viewer: &Screen| {
        let seen = viewer.seen(owner.user);
        layers(&seen[seen.len().saturating_sub(30)..])
    };
    println!("wide: {:?}, narrow: {:?}, sent at {:?}", last(wide), last(narrow), owner.rate());
    assert!(last(wide)[&0] == 30 && last(narrow).get(&1).is_some_and(|n| *n >= 25), "{:?}", last(narrow));
    p.server.stop().await;
}

/// Where UDP is blocked, video goes through HTTPS, with a lower limit.
#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_carries_a_lighter_video() {
    let (mut p, port) = party(3, |_| {}).await;
    let (lines, screens) = show(&mut p, port, SIZE).await;
    lines.iter().take(2).for_each(|line| line.block_packets(true));
    let owner = &screens[0];
    let film = Camera::film(owner, Making::Shape, &[SIZE]);
    let tunneled = |s: &State| matches!(s.status, Some(Status::Connected { route: Route::Tunnel, .. }));
    owner.until("through a tunnel", tunneled).await;
    screens[1].until("through a tunnel", tunneled).await;
    for viewer in &screens[1..] {
        viewer.sees(owner.user, 150).await;
        let (skipped, longest) = check(&viewer.seen(owner.user), &film, 0);
        println!("{skipped} skipped, at most {longest:?} without one, at {:?}", owner.rate());
    }
    assert!(owner.rate().is_some_and(|rate| rate <= 1_500_000), "{:?}", owner.rate());
    p.server.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_follows_the_place_and_the_rights_of_its_people() {
    let (mut p, _) = party(4, |v| (v.streams, v.streams_per_channel) = (2, 1)).await;
    let limits = &p.gateways[0].ready["video_limits"];
    assert_eq!(*limits, json!({"width": 1920, "height": 1080, "framerate": 30, "bitrate": 4_000_000}));
    let name = key(&p, 0);
    let ask = json!({"type": "guild", "guild_id": p.guild, "channel_id": p.voice});
    let refused = async |p: &mut Party, i: usize, op: u8, d: &Value, reason: &str| {
        p.gateways[i].send(op, d.clone()).await;
        let gone = p.gateways[i].expect("STREAM_DELETE").await;
        assert_eq!(gone["reason"], reason, "{gone}");
    };
    // Nobody shares anything from outside, nor watches what is not there.
    refused(&mut p, 0, 18, &ask, "invalid_channel").await;
    gather(&mut p).await;
    refused(&mut p, 1, 20, &json!({"stream_key": name}), "stream_ended").await;
    for gateway in &mut p.gateways {
        gateway.drain().await;
    }
    let first = create(&mut p, 0).await;
    assert_eq!(first.group + 1, first.server.0);
    let shown = p.state(1, 0).await;
    assert_eq!((&shown["self_stream"], &shown["channel_id"]), (&json!(true), &json!(p.voice)));
    refused(&mut p, 1, 18, &ask, "stream_full").await;
    refused(&mut p, 0, 20, &json!({"stream_key": name}), "unauthorized").await;
    let second = watch(&mut p, 1, 0).await;
    assert_eq!((second.server, second.group), (first.server, first.group));
    let told = p.gateways[0].expect("STREAM_UPDATE").await;
    assert_eq!(told["viewer_ids"], json!([p.people[1].id]));
    // Asked again, it is the same one with another way in.
    let again = create(&mut p, 0).await;
    assert_eq!(again.server, first.server);
    assert_ne!(again.access.token.expose(), first.access.token.expose());
    watch(&mut p, 2, 0).await;
    p.gateways[0].send(22, json!({"stream_key": name, "paused": true})).await;
    // Said by someone else, it changes nothing.
    p.gateways[1].send(22, json!({"stream_key": name, "paused": false})).await;
    p.gateways[1].send(19, json!({"stream_key": name.replace(&p.people[0].id, &p.people[2].id)})).await;
    loop {
        let told = p.gateways[1].expect("STREAM_UPDATE").await;
        if told["paused"] == json!(true) {
            assert_eq!(told["viewer_ids"].as_array().unwrap().len(), 2);
            break;
        }
    }
    // Muting oneself is not the end of it, leaving the channel is.
    let voice = p.voice.clone();
    p.update(0, Some(&voice), true, false).await;
    let shown = p.state(3, 0).await;
    let shown = if shown["self_mute"] == json!(true) { shown } else { p.state(3, 0).await };
    assert_eq!((&shown["self_mute"], &shown["self_stream"]), (&json!(true), &json!(true)));
    p.update(1, None, false, false).await;
    assert_eq!(p.gateways[1].expect("STREAM_DELETE").await["reason"], "stream_ended");
    p.gateways[2].send(19, json!({"stream_key": name})).await;
    assert_eq!(p.gateways[2].expect("STREAM_DELETE").await["reason"], "user_requested");
    watch(&mut p, 2, 0).await;
    // Without the permission, it ends for everybody, and cannot begin again.
    let channel = format!("/channels/{}/permissions/{}", p.voice, p.guild);
    p.people[3].put(&channel, json!({"type": 0, "deny": "512"})).await.denied(403, 50013);
    let everyone = json!({"type": 0, "allow": "0", "deny": "512"});
    // The owner of the guild may always: someone else shares.
    p.gateways[0].send(19, json!({"stream_key": name})).await;
    assert_eq!(p.gateways[2].expect("STREAM_DELETE").await["reason"], "stream_ended");
    create(&mut p, 3).await;
    let theirs = key(&p, 3);
    watch(&mut p, 2, 3).await;
    p.people[0].put(&channel, everyone).await;
    for i in [2, 3] {
        let gone = p.gateways[i].expect("STREAM_DELETE").await;
        assert_eq!((&gone["reason"], &gone["stream_key"]), (&json!("unauthorized"), &json!(theirs)));
    }
    refused(&mut p, 3, 18, &ask, "unauthorized").await;
    p.server.stop().await;
}

/// The permission is taken back, or the author leaves, while the pictures pass.
#[tokio::test(flavor = "multi_thread")]
async fn a_stream_is_seen_before_it_is_watched() {
    let (mut p, _) = party(2, |_| ()).await;
    gather(&mut p).await;
    let path = format!("/streams/{}/preview", key(&p, 0));
    // One white point.
    let picture = json!({"thumbnail": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg=="});
    assert_eq!(p.people[0].post(&path, picture.clone()).await.status, 404, "nothing is shared");
    create(&mut p, 0).await;
    assert_eq!(p.people[1].get(&path).await.status, 404, "none was sent");
    assert_eq!(p.people[1].post(&path, picture.clone()).await.status, 403, "only by its author");
    assert_eq!(p.people[0].post(&path, picture).await.status, 204);
    let answer = p.people[1].get(&path).await;
    let url = answer.body["url"].as_str().unwrap().to_owned();
    let seen = reqwest::get(&url).await.unwrap();
    assert!(seen.status().is_success() && seen.headers()["content-type"].to_str().unwrap().starts_with("image/"));
    // It goes with the stream.
    let stream = key(&p, 0);
    p.gateways[0].send(19, json!({"stream_key": stream})).await;
    p.gateways[0].expect("STREAM_DELETE").await;
    assert_eq!(reqwest::get(&url).await.unwrap().status(), 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_that_ends_closes_its_connections() {
    let (mut p, port) = party(3, |_| {}).await;
    let (_lines, screens) = show(&mut p, port, SIZE).await;
    let _film = Camera::film(&screens[0], Making::Shape, &[SIZE]);
    for viewer in &screens[1..] {
        viewer.sees(screens[0].user, 5).await;
    }
    p.update(1, None, false, false).await;
    screens[1].until("the end", |s| s.closed == Some(Reason::Disconnected)).await;
    let before = screens[2].seen(screens[0].user).len();
    screens[2].sees(screens[0].user, before + 5).await;
    p.update(0, None, false, false).await;
    screens[2].until("the end", |s| s.closed == Some(Reason::Ended)).await;
    screens[0].until("the end", |s| s.closed == Some(Reason::Ended)).await;
    p.server.stop().await;
}

/// What closes the connection of someone who comes with what they were told before.
async fn refusal(target: &Target) -> u16 {
    use crate::caller::{Way, closed, send};
    let access = &target.access;
    let way = Way {
        user: access.user.0,
        server: target.server.0,
        channel: target.group,
        session: access.session.expose().to_owned(),
        token: access.token.expose().to_owned(),
        endpoint: access.endpoint.clone(),
    };
    let mut socket = way.open().await;
    send(&mut socket, turbocord_model::voice::ClientMessage::Identify(way.identify())).await;
    closed(&mut socket).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_way_into_a_stream_is_for_one_person_there_and_only_to_watch() {
    let (mut p, port) = party(4, |_| {}).await;
    let network = line(&p, port).await;
    gather(&mut p).await;
    let name = key(&p, 0);
    // It ends before the one who asked comes.
    create(&mut p, 0).await;
    let late = watch(&mut p, 1, 0).await;
    p.gateways[0].send(19, json!({"stream_key": name})).await;
    p.gateways[1].expect("STREAM_DELETE").await;
    assert_eq!(refusal(&late).await, close::AUTHENTICATION_FAILED);
    // Or they left the channel. From outside, a stream and nothing look the same.
    let owner = Screen::new(create(&mut p, 0).await, VideoUse::Screen, &network);
    let late = watch(&mut p, 1, 0).await;
    p.update(1, None, false, false).await;
    p.gateways[1].expect("STREAM_DELETE").await;
    assert_eq!(refusal(&late).await, close::AUTHENTICATION_FAILED);
    for owner in [0, 2] {
        let asked = json!({"stream_key": key(&p, owner)});
        p.gateways[1].send(20, asked).await;
        assert_eq!(p.gateways[1].expect("STREAM_DELETE").await["reason"], "unauthorized");
    }
    // With the way of someone else.
    let theirs = watch(&mut p, 2, 0).await;
    let mut stolen = theirs.clone();
    stolen.access.user = Snowflake(p.people[3].id.parse().unwrap());
    assert_eq!(refusal(&stolen).await, close::AUTHENTICATION_FAILED);

    // Someone who watches shows nothing there, and is not heard.
    let liar = Screen::new(theirs, VideoUse::Screen, &network);
    let viewer = Screen::new(watch(&mut p, 3, 0).await, VideoUse::Watch, &network);
    let _false = Camera::film(&liar, Making::Clip, &[SIZE]);
    liar.handle.publish(&[SIZE]);
    liar.handle.sender().speaking(SpeakingFlags::SCREEN);
    owner.handle.publish(&[SIZE]);
    let _film = Camera::film(&owner, Making::Clip, &[SIZE]);
    viewer.until("the liar", |s| s.people.iter().any(|x| x.user.0 == liar.user && x.state == PersonState::Ready)).await;
    viewer.want(owner.user, 100, 0);
    viewer.want(liar.user, 100, 0);
    for i in 0..50 {
        liar.handle.sender().sound(i * 960, &[0xFC, 1, 2, 3]);
        sleep(Duration::from_millis(5)).await;
    }
    viewer.sees(owner.user, 40).await;
    assert!(viewer.seen(liar.user).is_empty() && viewer.eye.sounds.load(Relaxed) == 0);
    assert!(viewer.state.lock().people.iter().all(|x| x.user.0 != liar.user || x.video.is_none()));
    p.server.stop().await;
}

/// What one screen at 4 Mb/s and 10 people who watch it cost the server.
/// `cargo test -p turbocord-server --test server measure_ten_viewers -- --ignored --nocapture`, with
/// `SERVER_PROGRAM` naming a program built for release.
#[cfg(target_os = "linux")]
#[ignore = "a measure, for a quiet machine"]
#[tokio::test(flavor = "multi_thread")]
async fn measure_ten_viewers() {
    const SECONDS: u64 = 20;
    const VIEWERS: usize = 10;
    let mut p = {
        let server = TestServer::with(|c| c.voice.enabled = false);
        for i in 0..=VIEWERS {
            server.admin.add_user(&format!("user{i}"), PASSWORD, false).unwrap();
        }
        server
    };
    let program = crate::program::Program::start(&p, &[]);
    p.url = program.url.clone();
    sleep(Duration::from_secs(1)).await;
    let mut people = Vec::new();
    for i in 0..=VIEWERS {
        people.push(p.login_from(&format!("user{i}"), &format!("10.0.0.{i}")).await);
    }
    let (guild, text) = people[0].guild("Home").await;
    for guest in &people[1..] {
        people[0].invite(&text, guest).await;
    }
    let voice = voice_channel(&people[0], &guild, "Voice").await;
    let mut gateways = Vec::new();
    for one in &people {
        gateways.push(one.connect().await);
    }
    let port: u16 = program.url.rsplit(':').next().unwrap().parse().unwrap();
    let mut p = Party { server: p, people, gateways, guild, voice };
    gather(&mut p).await;
    let format = VideoFormat { width: 1920, height: 1080, framerate: 30, bitrate: 4_000_000 };
    let owner = Screen::at(create(&mut p, 0).await, VideoUse::Screen, port);
    owner.handle.publish(&[format]);
    let mut viewers = Vec::new();
    for i in 1..=VIEWERS {
        viewers.push(Screen::at(watch(&mut p, i, 0).await, VideoUse::Watch, port));
    }
    let film = Camera::film(&owner, Making::Shape, &[format]);
    for viewer in &viewers {
        viewer.until("ready", |s| s.people.iter().any(|x| x.video.is_some())).await;
    }
    println!("{VIEWERS} viewers, nobody looks: {:.1} MB", program.memory("VmRSS"));
    let rate = |a: (u64, u64), b: (u64, u64)| [b.0 - a.0, b.1 - a.1].map(|n| n as f64 / SECONDS as f64);
    let quiet = program.spent("voice");
    sleep(Duration::from_secs(SECONDS)).await;
    let [whole, threads] = rate(quiet, program.spent("voice"));
    println!("nobody looks: {whole:.2} % of a core, of which packets {threads:.2} %");
    viewers.iter().for_each(|viewer| viewer.want(owner.user, 100, 0));
    owner.until("the best rate", |s| s.rates.last().is_some_and(|(_, rate)| *rate > 3_600_000)).await;
    sleep(Duration::from_secs(2)).await;
    let bytes = || viewers.iter().map(|viewer| viewer.handle.measures().bytes_received).sum::<u64>();
    let (before, received, start) = (program.spent("voice"), bytes(), Instant::now());
    sleep(Duration::from_secs(SECONDS)).await;
    let elapsed = start.elapsed().as_secs_f64();
    let [whole, threads] = rate(before, program.spent("voice"));
    println!(
        "all look: {whole:.2} % of a core, of which packets {threads:.2} %; {:.1} MB, {:.1} at most; {:.1} Mb/s received",
        program.memory("VmRSS"),
        program.memory("VmHWM"),
        (bytes() - received) as f64 * 8. / elapsed / 1e6
    );
    for viewer in &viewers {
        let seen = viewer.seen(owner.user);
        let (skipped, longest) = check(&seen, &film, 0);
        println!("{} pictures, {skipped} skipped, at most {longest:?} without one", seen.len());
    }
}

/// Next to another implementation of the encryption, which watches then shares. `OTHER_CLIENT` is a
/// program that takes how to connect as its only argument, in JSON, and prints what it saw.
#[ignore = "needs another implementation"]
#[tokio::test(flavor = "multi_thread")]
async fn another_implementation_shares_and_watches() {
    let program = std::env::var("OTHER_CLIENT").expect("OTHER_CLIENT");
    let (mut p, port) = party(3, |_| {}).await;
    let network = line(&p, port).await;
    gather(&mut p).await;
    let run = |target: &Target, share: bool, seconds: u32| {
        let clip = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/clip.h264");
        let access = &target.access;
        let how = json!({
            "user": access.user.0, "session": access.session.expose(), "token": access.token.expose(),
            "endpoint": access.endpoint, "server": target.server.0, "group": target.group,
            "share": share, "seconds": seconds, "clip": clip,
        });
        let mut words = program.split(' ');
        let mut command = tokio::process::Command::new(words.next().unwrap());
        command.args(words).arg(how.to_string()).stdout(std::process::Stdio::piped()).spawn().unwrap()
    };
    let owner = Screen::new(create(&mut p, 0).await, VideoUse::Screen, &network);
    owner.handle.publish(&[SIZE]);
    owner.handle.sender().speaking(SpeakingFlags::SCREEN);
    let film = Camera::film(&owner, Making::Clip, &[SIZE]);
    let other = run(&watch(&mut p, 1, 0).await, false, 8);
    let ours = Screen::new(watch(&mut p, 2, 0).await, VideoUse::Watch, &network);
    ours.want(owner.user, 100, 0);
    for i in 0..300 {
        owner.handle.sender().sound(i * 960, &[0xFC, 1, 2, 3]);
        sleep(Duration::from_millis(20)).await;
    }
    let seen: Value = serde_json::from_slice(&other.wait_with_output().await.unwrap().stdout).unwrap();
    println!("the other one watched: {seen}");
    assert!(seen["same"].as_u64() > Some(100) && seen["other"] == json!(0) && seen["unreadable"] == json!(0));
    assert!(seen["sound"].as_u64() > Some(100) && seen["badsound"] == json!(0));
    let kinds = seen["kinds"].as_array().unwrap();
    assert!(
        kinds.iter().all(|kind| [101, 102, 120].contains(&kind.as_u64().unwrap())),
        "not the types it chose: {kinds:?}"
    );
    assert_eq!(check(&ours.seen(owner.user), &film, 0).0, 0);

    let shared = create(&mut p, 1).await;
    let other = run(&shared, true, 8);
    let viewer = Screen::new(watch(&mut p, 0, 1).await, VideoUse::Watch, &network);
    viewer.want(shared.access.user.0, 100, 0);
    viewer.sees(shared.access.user.0, 100).await;
    let pictures = clip();
    let seen = viewer.seen(shared.access.user.0);
    assert!(seen[0].whole && seen.iter().all(|picture| pictures.contains(&picture.data)));
    println!("we watched {} of its pictures; {}", seen.len(), {
        let out = other.wait_with_output().await.unwrap().stdout;
        String::from_utf8(out).unwrap()
    });
    p.server.stop().await;
}
