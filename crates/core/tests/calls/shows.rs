//! Screens and cameras of whole calls: captured by an invented computer, sent by the real client and
//! the real server, and "decoded" by another one. Each picture tells its number.

use super::*;
use std::sync::atomic::AtomicUsize;
use turbocord_core::{
    VideoFeed,
    audio::{share::Heard, synthetic::share},
    state::{Share, ShareSound, VideoEnd, VideoId, VideoStatus},
    video::{
        self, Backend, Codecs, Controls, Host, Image, Offers, Recording, Settings, Source, Viewer, ViewerEvent,
        Watching,
        synthetic::{self, Hand, number},
    },
};

/// The sound of the shared screens.
const FILM: f32 = 1700.0;

const NO_CODEC: video::Error = video::Error::NoCodec(video::Missing::NotDownloaded);

/// Draws what is shown, and tells what the application does with it.
#[derive(Clone, Default)]
pub struct Eyes(Arc<Seen>);

#[derive(Default)]
struct Seen {
    hand: Mutex<Hand>,
    /// What the captures were last told, the screen first.
    controls: Mutex<[Controls; 2]>,
    captures: AtomicUsize,
    /// Videos being decoded now: those with a size.
    decoded: AtomicUsize,
    /// This computer cannot decode yet.
    without_codec: AtomicBool,
}

struct Computer(synthetic::Synthetic, Arc<Seen>);

impl Eyes {
    pub fn give(&self, config: &mut CoreConfig) {
        let (computer, hand) = synthetic::Synthetic::new();
        *self.0.hand.lock() = hand;
        config.video = Arc::new(Computer(computer, self.0.clone()));
        config.shared_sounds = Arc::new(|_, bitrate, listener| share(FILM, bitrate, listener));
    }

    fn hand(&self) -> Hand {
        self.0.hand.lock().clone()
    }

    fn controls(&self, camera: bool) -> Controls {
        self.0.controls.lock()[usize::from(camera)]
    }

    fn captures(&self) -> usize {
        self.0.captures.load(Relaxed)
    }

    fn decoded(&self) -> usize {
        self.0.decoded.load(Relaxed)
    }
}

struct Counted<T>(T, Arc<Seen>, usize);

impl Recording for Counted<Box<dyn Recording>> {
    fn control(&self, controls: Controls) {
        self.1.controls.lock()[self.2] = controls;
        self.0.control(controls);
    }

    fn ask_keyframe(&self, layer: u8) {
        self.0.ask_keyframe(layer);
    }
}

impl<T> Drop for Counted<T> {
    fn drop(&mut self) {
        self.1.captures.fetch_sub(1, Relaxed);
    }
}

struct Decoding(Box<dyn Watching>, Arc<Seen>, AtomicBool);

impl Watching for Decoding {
    fn push(&self, picture: video::Received<'_>) {
        self.0.push(picture);
    }

    fn show(&self, size: Option<(u32, u32)>) {
        let before = self.2.swap(size.is_some(), Relaxed);
        match (before, size.is_some()) {
            (false, true) => _ = self.1.decoded.fetch_add(1, Relaxed),
            (true, false) => _ = self.1.decoded.fetch_sub(1, Relaxed),
            _ => {}
        }
        self.0.show(size);
    }
}

impl Drop for Decoding {
    fn drop(&mut self) {
        self.show(None);
    }
}

impl Backend for Computer {
    fn offers(&self) -> video::Result<Offers> {
        self.0.offers()
    }

    fn preview(&self, source: &Source, size: (u32, u32)) -> video::Result<Image> {
        self.0.preview(source, size)
    }

    fn codecs(&self) -> Codecs {
        self.0.codecs()
    }

    fn record(
        &self,
        source: Source,
        settings: Settings,
        controls: Controls,
        host: Box<dyn Host>,
    ) -> video::Result<Box<dyn Recording>> {
        let camera = usize::from(source.is_camera());
        self.1.controls.lock()[camera] = controls;
        self.1.captures.fetch_add(1, Relaxed);
        Ok(Box::new(Counted(self.0.record(source, settings, controls, host)?, self.1.clone(), camera)))
    }

    fn watch(&self, mut viewer: Box<dyn Viewer>) -> video::Result<Box<dyn Watching>> {
        if self.1.without_codec.load(Relaxed) {
            viewer.event(ViewerEvent::Failed(NO_CODEC));
        }
        Ok(Box::new(Decoding(self.0.watch(viewer)?, self.1.clone(), AtomicBool::new(false))))
    }
}

/// What a view draws, one picture after the other.
struct View {
    feed: VideoFeed,
    last: Option<Image>,
}

impl View {
    fn new(person: &Person, of: Key, screen: bool, size: (u32, u32)) -> Self {
        Self { feed: person.core.video(VideoId { person: of, screen }, size).unwrap(), last: None }
    }

    /// Waits for pictures newer than the last one, while everybody draws.
    async fn goes_on(&mut self, drawing: &[&Person], count: u32) {
        for _ in 0..count {
            let before = self.last.as_ref().and_then(number);
            let next = async {
                loop {
                    let image = self.feed.next().await.expect("the video is over");
                    if number(&image) != before {
                        return image;
                    }
                }
            };
            self.last = Some(while_drawing(drawing, &format!("a picture after {before:?}"), next).await);
        }
    }

    async fn ends(mut self) {
        let over = async { while self.feed.next().await.is_some() {} };
        tokio::time::timeout(Duration::from_secs(20), over).await.expect("the video goes on");
    }

    fn size(&self) -> (u32, u32) {
        self.last.as_ref().map(|image| (image.width, image.height)).unwrap()
    }
}

/// Everybody's screens and cameras give thirty pictures a second, until something happens.
async fn while_drawing<T>(people: &[&Person], what: &str, until: impl Future<Output = T>) -> T {
    let hands: Vec<_> = people.iter().map(|person| person.eyes.hand()).collect();
    let draw = async {
        // Half a minute: a slow machine draws fewer, not less long.
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(40) {
            hands.iter().for_each(|hand| _ = hand.draw());
            sleep(Duration::from_millis(33)).await;
        }
    };
    tokio::select! {
        done = until => done,
        () = draw => {
            let seen: Vec<_> = people.iter().map(|person| person.core.read(|s| s.videos.clone())).collect();
            panic!("it never happened: {what}, {seen:?}")
        }
    }
}

impl Person {
    fn share(&self, sound: bool) {
        let source = Source::Screen(video::SourceId("screen".into()));
        let settings = self.core.read(|s| s.settings.video.screen());
        let sound = sound.then_some(Heard::Computer);
        let channel = self.call().unwrap().channel;
        self.core.start_sharing(Share { channel, source, name: "Screen".into(), settings, sound }).unwrap();
    }

    fn turn_camera(&self, on: bool) {
        let settings = self.core.read(|s| s.settings.video.camera());
        self.core.turn_camera(on.then_some((Source::Camera(None), settings))).unwrap();
    }

    /// Waits while everybody draws.
    async fn sees(&self, drawing: &[&Person], what: &str, check: impl Fn(&State) -> bool) {
        while_drawing(drawing, what, self.until(what, check)).await;
    }

    async fn shares(&self) {
        self.sees(&[self], "a shared screen", |s| {
            s.videos.screen.as_ref().is_some_and(|sent| sent.status == VideoStatus::Live)
        })
        .await;
    }

    async fn watches(&self, drawing: &[&Person], of: &Person) {
        let person = self.key(of.me());
        self.sees(drawing, "something to watch", |s| s.watching_refused(person).is_none()).await;
        self.core.watch(person).unwrap();
        let live = |s: &State| s.videos.watched.get(&person).is_some_and(|w| w.status == VideoStatus::Live);
        self.sees(drawing, "a stream", live).await;
    }

    fn video_ended(&self) -> Option<VideoEnd> {
        self.ended();
        let mut notices = self.notices.lock();
        let at = notices.iter().position(|n| matches!(n, Notice::VideoEnded { .. }))?;
        let Notice::VideoEnded { why, .. } = notices.remove(at) else { return None };
        Some(why)
    }

    async fn loses_video(&self, why: VideoEnd) {
        for _ in 0..3000 {
            if let Some(ended) = self.video_ended() {
                return assert_eq!(ended, why);
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("never told: {why:?}, {:?}", self.core.read(|s| s.videos.clone()));
    }

    async fn eventually(&self, what: &str, check: impl Fn(&Eyes) -> bool) {
        for _ in 0..2000 {
            if check(&self.eyes) {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("never happened: {what}, {:?}", self.eyes.0.controls.lock());
    }
}

async fn in_a_lounge(world: &World) -> (Person, Person, Snowflake) {
    let (alice, bob) = (world.owner(TONES[0]).await, world.guest("bob", TONES[1]).await);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    alice.join(alice.key(lounge)).await;
    bob.join(bob.key(lounge)).await;
    alice.with(&[bob.me()]).await;
    (alice, bob, lounge)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_screen_is_watched_with_its_sound_and_costs_nothing_when_hidden() {
    let world = World::start().await;
    let (alice, bob, _) = in_a_lounge(&world).await;
    let carol = world.guest("carol", TONES[2]).await;
    let lounge = alice.call().unwrap().channel.id;
    let us = alice.key(alice.me());
    assert!(bob.core.watch(bob.key(alice.me())).is_err(), "nothing is shared");
    assert_eq!((alice.eyes.captures(), alice.core.read(|s| s.videos.shows_something())), (0, false));

    let offers = alice.core.video_offers().await.unwrap();
    assert_eq!((offers.screens.len(), offers.windows.len(), offers.cameras.len()), (1, 1, 1));
    let preview = alice.core.video_preview(offers.windows[0].source.clone(), (200, 200)).await.unwrap();
    assert_eq!((preview.width, preview.height), (200, 112));
    assert!(matches!(alice.core.video_codecs().await.unwrap().encode, video::Codec::System(_)));

    alice.share(true);
    alice.shares().await;
    let sent = alice.core.read(|s| s.videos.screen.clone()).unwrap();
    assert_eq!((sent.formats[0].width, sent.formats[0].height, sent.sound), (1280, 720, ShareSound::On));
    // Seen from outside of the call too, and nothing is encoded for nobody.
    carol.until("live", |s| s.voice_state(carol.key(lounge), alice.me()).is_some_and(|v| v.self_stream)).await;
    alice.eventually("nobody looks", |eyes| eyes.controls(false).wanted == [false; 2]).await;

    let person = bob.key(alice.me());
    bob.watches(&[&alice], &alice).await;
    alice.until("a viewer", |s| s.videos.screen.as_ref().unwrap().viewers.contains(&bob.me())).await;
    // Joined and not on screen: heard, and not received.
    bob.hears_film(true).await;
    assert_eq!((bob.eyes.decoded(), alice.eyes.controls(false).wanted), (0, [false; 2]));
    assert!(!bob.call().unwrap().people[&alice.me()].speaking || alice.level(TONES[1]) > SILENT);

    let mut view = View::new(&bob, person, true, (640, 640));
    view.goes_on(&[&alice], 20).await;
    assert_eq!((view.size(), bob.eyes.decoded()), ((640, 360), 1));
    assert_eq!(bob.core.read(|s| s.videos.watched[&person].size), Some((1280, 720)));

    // Its own volume, apart from the voice.
    bob.core.hear_person(PersonSound { person, volume: 1.0, muted: false, stream: 0.0 });
    bob.hears_film(false).await;
    bob.hears_at(TONES[0], -12.0).await;
    bob.core.hear_person(PersonSound { person, volume: 1.0, muted: true, stream: 1.0 });
    bob.hears_film(true).await;
    bob.core.hear_person(PersonSound { person, volume: 1.0, muted: false, stream: 1.0 });

    // Hidden, then shown again, larger.
    view.feed.resize(None);
    alice.eventually("nobody looks", |eyes| eyes.controls(false).wanted == [false; 2]).await;
    assert_eq!(bob.eyes.decoded(), 0);
    view.feed.resize(Some((1280, 720)));
    while view.last.is_none() || view.size() != (1280, 720) {
        view.goes_on(&[&alice], 1).await;
    }
    view.goes_on(&[&alice], 5).await;

    // Without a codec, it is said, the sound goes on, and it can be tried again.
    bob.eyes.0.without_codec.store(true, Relaxed);
    let hidden = View::new(&bob, person, true, (1280, 720));
    view.ends().await;
    let video = VideoId { person, screen: true };
    // A decoder that was there still serves.
    hidden.feed.resize(None);
    bob.eventually("nothing decoded", |eyes| eyes.decoded() == 0).await;
    hidden.feed.resize(Some((640, 360)));
    bob.until("failed", |s| s.videos.failed.get(&video) == Some(&NO_CODEC)).await;
    assert_eq!(bob.eyes.decoded(), 0);
    alice.eventually("nobody looks", |eyes| eyes.controls(false).wanted == [false; 2]).await;
    bob.hears_film(true).await;
    bob.eyes.0.without_codec.store(false, Relaxed);
    let mut view = View::new(&bob, person, true, (640, 360));
    hidden.ends().await;
    view.goes_on(&[&alice], 5).await;
    assert!(bob.core.read(|s| s.videos.failed.is_empty()));

    // Another view takes over from this one, and oneself can look at what is shared.
    let mut other = View::new(&bob, person, true, (320, 180));
    view.ends().await;
    other.goes_on(&[&alice], 5).await;
    let mut mirror = View::new(&alice, us, true, (320, 180));
    mirror.goes_on(&[&alice], 5).await;
    assert_eq!(alice.eyes.decoded(), 0, "ours is not decoded");
    drop(mirror);
    alice.eventually("no preview", |eyes| eyes.controls(false).preview.is_none()).await;

    // Another source, in the same stream.
    let source = Source::Window(video::SourceId("window".into()));
    let settings = alice.core.read(|s| s.settings.video.screen());
    let channel = alice.call().unwrap().channel;
    alice.core.start_sharing(Share { channel, source, name: "Editor".into(), settings, sound: None }).unwrap();
    let size = |s: &State| s.videos.watched.get(&person).and_then(|w| w.size);
    bob.sees(&[&alice], "the window", |s| size(s) == Some((960, 540))).await;
    other.goes_on(&[&alice], 5).await;
    bob.hears_film(false).await;
    assert_eq!(alice.eyes.captures(), 1);

    alice.core.stop_sharing();
    other.ends().await;
    bob.loses_video(VideoEnd::NothingShared).await;
    bob.until("nothing", |s| s.videos.watched.is_empty()).await;
    alice.eventually("closed", |eyes| eyes.captures() == 0).await;
    carol.until("not live", |s| s.voice_state(carol.key(lounge), alice.me()).is_some_and(|v| !v.self_stream)).await;
    assert_eq!((alice.video_ended(), alice.core.read(|s| s.videos.screen.clone())), (None, None));

    // The call was never disturbed, and takes everything with it.
    bob.hears(&[TONES[0]]).await;
    alice.share(false);
    alice.shares().await;
    alice.core.leave_call();
    alice.eventually("closed", |eyes| eyes.captures() == 0).await;
    assert_eq!(alice.video_ended(), None);
}

impl Person {
    async fn hears_film(&self, heard: bool) {
        for _ in 0..200 {
            if (self.level(FILM) > HEARD) == heard {
                return;
            }
            sleep(Duration::from_millis(100)).await;
        }
        panic!("the film at {}, expected: {heard}", self.level(FILM));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cameras_of_a_private_call_with_a_screen_beside() {
    let world = World::start().await;
    let (alice, bob) = (world.owner(TONES[0]).await, world.guest("bob", TONES[1]).await);
    for (one, two) in [(&alice, &bob), (&bob, &alice)] {
        one.core.add_friend(one.key(two.me())).await.unwrap();
    }
    let channel = alice.core.private_channel(alice.id, vec![bob.me()]).await.unwrap().id;
    alice.core.start_call(alice.key(channel)).await.unwrap();
    bob.until("called", |s| !s.incoming().is_empty()).await;
    bob.join(bob.key(channel)).await;
    alice.with(&[bob.me()]).await;

    alice.turn_camera(true);
    let (hers, his) = (bob.key(alice.me()), alice.key(bob.me()));
    bob.sees(&[&alice], "her camera", |s| s.videos.cameras.contains_key(&hers)).await;
    bob.until("shown to others", |s| s.voice_state(bob.key(channel), alice.me()).is_some_and(|v| v.self_video)).await;
    let mut face = View::new(&bob, hers, false, (960, 540));
    face.goes_on(&[&alice], 10).await;
    assert_eq!(face.size(), (960, 540));
    // In a small tile, the small quality is enough: the best one is not even encoded.
    face.feed.resize(Some((160, 90)));
    let small = |eyes: &Eyes| eyes.controls(true).wanted == [false, true];
    while_drawing(&[&alice], "the small one", alice.eventually("the small one", small)).await;
    face.goes_on(&[&alice], 10).await;

    bob.turn_camera(true);
    alice.sees(&[&bob], "his camera", |s| s.videos.cameras.contains_key(&his)).await;
    let mut back = View::new(&alice, his, false, (960, 540));
    back.goes_on(&[&alice, &bob], 5).await;

    // A screen beside: everybody may share in a private call.
    bob.share(false);
    alice.watches(&[&alice, &bob], &bob).await;
    let mut screen = View::new(&alice, his, true, (640, 360));
    screen.goes_on(&[&alice, &bob], 5).await;
    back.goes_on(&[&alice, &bob], 5).await;
    assert_eq!((alice.eyes.decoded(), bob.eyes.captures()), (2, 2));

    // Trying a camera shows it to nobody.
    let mut test = bob.core.try_camera(None, (320, 180)).unwrap();
    let image = while_drawing(&[&bob], "the test of the camera", test.next()).await.unwrap();
    assert_eq!((image.width, bob.eyes.captures()), (320, 3));
    drop(test);
    assert_eq!(bob.eyes.captures(), 2);

    // A camera that is pulled out, and a source that nobody chose.
    alice.eyes.hand().stop(video::Error::Lost);
    alice.loses_video(VideoEnd::Failed(video::Error::Lost)).await;
    face.ends().await;
    bob.until("no camera", |s| s.voice_state(bob.key(channel), alice.me()).is_some_and(|v| !v.self_video)).await;
    alice.share(false);
    alice.eyes.hand().stop(video::Error::Cancelled);
    alice.until("nothing shared", |s| s.videos.screen.is_none()).await;
    assert_eq!(alice.video_ended(), None);

    bob.turn_camera(false);
    back.ends().await;
    bob.core.leave_call();
    screen.ends().await;
    bob.eventually("closed", |eyes| eyes.captures() == 0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_comes_back_with_its_server() {
    let mut world = World::start().await;
    let (alice, bob, _) = in_a_lounge(&world).await;
    let person = bob.key(alice.me());
    alice.share(true);
    alice.turn_camera(true);
    alice.shares().await;
    bob.watches(&[&alice], &alice).await;
    let mut view = View::new(&bob, person, true, (640, 360));
    view.goes_on(&[&alice], 5).await;

    world.stop().await;
    let cut = |s: &State| s.videos.watched[&person].status == VideoStatus::Reconnecting;
    bob.until("cut", cut).await;
    alice.until("cut", |s| s.videos.screen.as_ref().unwrap().status == VideoStatus::Reconnecting).await;
    world.run();
    let live = |s: &State| s.videos.watched.get(&person).is_some_and(|w| w.status == VideoStatus::Live);
    bob.sees(&[&alice], "live again", live).await;
    view.goes_on(&[&alice], 10).await;
    bob.hears_film(true).await;
    // The camera too, without a word.
    bob.sees(&[&alice], "the camera", |s| s.videos.cameras.contains_key(&person)).await;
    assert_eq!((alice.video_ended(), bob.video_ended()), (None, None));

    // The line of the viewer gets narrow: they still see something, and so do we know.
    world.network.narrow(500_000, 0);
    alice.sees(&[&alice], "slow", |s| s.videos.screen.as_ref().is_some_and(|sent| sent.slow)).await;
    // Once nobody looks, nobody is said to see less.
    view.feed.resize(None);
    alice.sees(&[&alice], "not slow", |s| s.videos.screen.as_ref().is_some_and(|sent| !sent.slow)).await;
    view.feed.resize(Some((640, 360)));
    world.network.narrow(0, 0);
    view.goes_on(&[&alice], 5).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_server_refuses_is_said() {
    let world = World::start_with(|config| config.voice.streams_per_channel = 1).await;
    let (alice, bob, lounge) = in_a_lounge(&world).await;
    let elsewhere = alice.new_voice_channel(world.guild, "Elsewhere").await;
    alice.share(false);
    alice.shares().await;
    bob.share(false);
    while_drawing(&[&bob], "the end", bob.loses_video(VideoEnd::Full)).await;
    assert!(bob.eyes.captures() == 0 && bob.call().is_some());
    alice.core.stop_sharing();
    alice.until("nothing", |s| s.videos.screen.is_none()).await;

    // Stopped, and shared again at once.
    bob.share(false);
    bob.shares().await;
    bob.core.stop_sharing();
    bob.share(false);
    bob.shares().await;
    bob.turn_camera(true);
    bob.sees(&[&bob], "the camera", |s| s.videos.camera.as_ref().is_some_and(|c| c.status == VideoStatus::Live)).await;

    // Moved by someone, among other people: nothing goes on by itself.
    let there = MemberEdit { channel_id: Some(Some(elsewhere)), ..Default::default() };
    alice.core.edit_member(alice.key(world.guild), bob.me(), there, String::new()).await.unwrap();
    bob.loses_video(VideoEnd::NoCall).await;
    bob.loses_video(VideoEnd::NoCall).await;
    bob.eventually("closed", |eyes| eyes.captures() == 0).await;
    bob.until("moved", |s| s.call.as_ref().is_some_and(|c| c.channel.id == elsewhere && c.since.is_some())).await;

    // Without the permission any more.
    bob.join(bob.key(lounge)).await;
    bob.share(false);
    bob.shares().await;
    bob.turn_camera(true);
    bob.sees(&[&bob], "the camera", |s| s.voice_state(bob.key(lounge), bob.me()).is_some_and(|v| v.self_video)).await;
    let everyone = alice.key(world.guild);
    let role = alice.core.read(|s| s.guild(everyone).unwrap().info.roles[0].clone());
    let permissions = Some(role.permissions - Permissions::STREAM);
    alice.core.edit_role(everyone, role.id, RoleEdit { permissions, ..Default::default() }).await.unwrap();
    bob.loses_video(VideoEnd::Forbidden).await;
    bob.loses_video(VideoEnd::Forbidden).await;
    assert!(bob.eyes.captures() == 0 && bob.call().is_some());
    let refused = bob.core.turn_camera(Some((Source::Camera(None), Settings::default()))).unwrap_err();
    assert!(matches!(refused, Error::Video(VideoEnd::Forbidden)));
}

/// Going elsewhere, or being moved, while one chooses what to share.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_chosen_for_some_people_is_not_shown_to_others() {
    let world = World::start().await;
    let (alice, bob, lounge) = in_a_lounge(&world).await;
    let elsewhere = alice.new_voice_channel(world.guild, "Elsewhere").await;
    bob.until("the other channel", |s| s.channel(bob.key(elsewhere)).is_some()).await;
    // What is shown is still the lounge. A busy computer may already be elsewhere: that is another
    // story, where both are for the people of the new channel.
    let mut tries = 0;
    loop {
        bob.core.join_call(bob.key(elsewhere)).unwrap();
        bob.share(false);
        bob.turn_camera(true);
        if bob.call().is_some_and(|call| call.channel.id == lounge) {
            break;
        }
        tries += 1;
        assert!(tries < 20, "always too late");
        bob.core.stop_sharing();
        bob.turn_camera(false);
        bob.join(bob.key(lounge)).await;
        while bob.video_ended().is_some() {}
    }
    bob.until("there", |s| s.call.as_ref().is_some_and(|c| c.channel.id == elsewhere && c.since.is_some())).await;
    sleep(Duration::from_secs(1)).await;
    let videos = bob.core.read(|s| s.videos.clone());
    assert!(videos.screen.is_none() && videos.camera.is_none(), "{videos:?}");
    assert_eq!(bob.eyes.captures(), 0);
    bob.loses_video(VideoEnd::NoCall).await;
    bob.loses_video(VideoEnd::NoCall).await;
    // The choice was still open.
    let (source, settings) = (Source::Chooser, bob.core.read(|s| s.settings.video.screen()));
    let share = Share { channel: bob.key(lounge), source, name: String::new(), settings, sound: None };
    assert!(matches!(bob.core.start_sharing(share), Err(Error::Video(VideoEnd::NoCall))));
}

/// A click for the people of one channel, read once we left it for another one.
#[tokio::test(flavor = "multi_thread")]
async fn a_click_is_for_those_who_were_there() {
    let world = World::start().await;
    let alice = world.owner(TONES[0]).await;
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    let garden = alice.new_voice_channel(world.guild, "Garden").await;
    let (source, settings) = (Source::Screen(video::SourceId("screen".into())), Settings::default());
    let share = Share { channel: alice.key(lounge), source, name: "Screen".into(), settings, sound: None };
    for _ in 0..10 {
        alice.join(alice.key(lounge)).await;
        alice.core.join_call(alice.key(garden)).unwrap();
        let asked = alice.core.start_sharing(share.clone()).is_ok();
        // Otherwise the call was already known to be in the garden: too fast for this test.
        if asked && alice.core.read(|s| s.call.as_ref().is_some_and(|call| call.channel.id == lounge)) {
            alice.loses_video(VideoEnd::NoCall).await;
            assert_eq!(alice.eyes.captures(), 0);
        }
        alice.core.stop_sharing();
        alice.join(alice.key(garden)).await;
    }
}
