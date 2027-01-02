//! Videos of the call, held by its task: what we capture, the streams that we send and watch, each
//! with a connection of its own, and who decodes what is on screen.
//!
//! Nothing here outlives the call, and nothing follows us to another channel: other people are there.

use super::{
    Inner,
    call::{ANSWER, Calls, Ears, Line, MOST_AGAIN, MOVE, Order, REPLACEMENT, STABLE, Signal},
    video::{Feeds, Look},
};
use crate::{
    InstanceId, Key, Notice,
    devtools::Probe,
    state::{CallStatus, Connection, Sent, Share, ShareSound, VideoEnd, VideoId, VideoStatus, Videos, Watched},
};
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    future::poll_fn,
    sync::{Arc, atomic::AtomicBool},
    task::Poll,
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    time::Instant,
};
use turbocord_audio::{
    self as audio,
    share::{BITRATE, Heard, Listener, Why},
};
use turbocord_client::{
    StreamRequest,
    voice::{
        self, Access, Options, Picture, Reason, Sender, SpeakingFlags, Status, Target, VideoFormat, VideoUse,
        VoiceEvent, Want,
    },
};
use turbocord_model::{
    ChannelKind, Event, Secret, Snowflake,
    gateway::{Stream as Told, StreamDelete, StreamEnd, StreamKey, StreamServerUpdate},
    voice::close,
};
use turbocord_video::{
    self as pictures, Controls, Encoded, Format, Host, Image, MAX_LAYERS, Recording, Settings, Source, Viewer,
    ViewerEvent, Watching,
};

/// Without a connection for that long, a stream is over. The call goes on.
const LOST: Duration = Duration::from_secs(90);
/// Before the connection tells what it carries.
const FIRST_RATE: u32 = 1_000_000;
/// Below, and below half of what a video would take, the network is called slow.
const SLOW: u32 = 800_000;
/// Each video of the others takes a process. More than that many at once would not be looked at.
const MOST_DECODED: usize = 25;

/// What the task of the call is asked about videos.
pub(super) enum Ask {
    /// For the people of its channel: we may be elsewhere by the time it is read.
    Share(Box<Share>),
    StopSharing,
    /// With the channel where it is to be seen.
    Camera(Option<(Key, Source, Settings)>),
    Watch(Key),
    StopWatching(Key),
    /// What is on screen changed.
    Look,
    /// Lets go of the codec. Answers once it is done.
    Release(oneshot::Sender<()>),
    /// The codec came, or went.
    Retry,
    /// From the capture of that number.
    Captured(u64, pictures::Event),
    /// The sound that goes with it began, or cannot.
    Recorded(u64, Result<Box<dyn Send>, Why>),
    Viewer(u64, ViewerEvent),
}

/// What the main gateway says of streams.
pub(super) enum StreamSignal {
    Create(Told),
    Server(StreamServerUpdate),
    Update(Told),
    Delete(StreamDelete),
}

impl StreamSignal {
    pub fn of(event: &Event) -> Option<Self> {
        Some(match event {
            Event::StreamCreate(told) => Self::Create(told.clone()),
            Event::StreamServerUpdate(update) => Self::Server(update.clone()),
            Event::StreamUpdate(told) => Self::Update(told.clone()),
            Event::StreamDelete(over) => Self::Delete(over.clone()),
            _ => return None,
        })
    }

    fn key(&self) -> StreamKey {
        match self {
            Self::Create(told) | Self::Update(told) => told.stream_key,
            Self::Server(update) => update.stream_key,
            Self::Delete(over) => over.stream_key,
        }
    }
}

#[derive(Default)]
pub(super) struct Shows {
    /// The channel that all of this is about.
    channel: Option<Key>,
    screen: Option<Ours>,
    camera: Option<Ours>,
    /// By whoever shares. Those that we asked to watch.
    streams: BTreeMap<Snowflake, Theirs>,
    /// What the others offer in the call itself, with its size.
    offered: BTreeMap<Snowflake, Option<(u32, u32)>>,
    /// Those who turned theirs off since, for their views to end.
    over: Vec<Snowflake>,
    /// Of the cameras on screen.
    cameras: BTreeMap<Snowflake, Decoder>,
    /// What cannot be shown, for as long as the same view looks at it.
    failed: BTreeMap<VideoId, (Option<Look>, pictures::Error)>,
    /// How many times each stream was asked for without an answer yet. Answers do not say what they
    /// answer: only the last one counts.
    owed: BTreeMap<StreamKey, u32>,
    /// The codec is being removed.
    released: bool,
}

/// Something that we show.
struct Ours {
    number: u64,
    sent: Sent,
    recording: Box<dyn Recording>,
    controls: Controls,
    /// The most to send, whatever the network says.
    limit: u32,
    /// Where the pictures go, and the sound of a screen.
    sender: Arc<Mutex<Option<Sender>>>,
    /// What the network carries, once it is known.
    rate: Option<u32>,
    wanted: [bool; MAX_LAYERS],
    /// Unused by a camera, which goes with the voices.
    stream: Stream,
    /// The sound to record once somebody can hear it.
    heard: Option<Heard>,
    sound: Option<Box<dyn Send>>,
}

/// The stream of someone else.
struct Theirs {
    size: Option<(u32, u32)>,
    paused: bool,
    viewers: BTreeSet<Snowflake>,
    stream: Stream,
    decoder: Option<Decoder>,
}

/// The connection of a stream, from the moment it is wanted.
struct Stream {
    status: VideoStatus,
    line: Option<Line>,
    /// Its server and its channel, as last given.
    place: Option<(Snowflake, Snowflake)>,
    /// By when something must have been said, and what it means otherwise.
    expected: Option<(Instant, VideoEnd)>,
    /// To be asked of the main gateway as soon as it can be.
    unasked: bool,
    /// How many times it was asked for again, without a good connection since.
    again: u32,
    /// Without a connection since. Nothing is late before the first request.
    lost: Option<Instant>,
}

struct Decoder {
    number: u64,
    watching: Arc<dyn Watching>,
}

/// One of our videos, or one that we watch.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Screen,
    Camera,
    Stream(Snowflake),
}

impl Default for Stream {
    fn default() -> Self {
        Self {
            status: VideoStatus::Starting,
            line: None,
            place: None,
            expected: None,
            unasked: false,
            again: 0,
            lost: None,
        }
    }
}

impl Stream {
    fn deadline(&self) -> Option<Instant> {
        let expected = self.expected.as_ref().map(|(at, _)| *at);
        [expected, self.lost.map(|since| since + LOST)].into_iter().flatten().min()
    }

    /// The connection is over, and another one is to come.
    fn cut(&mut self) {
        self.line = None;
        self.lost.get_or_insert_with(Instant::now);
        if self.status == VideoStatus::Live {
            self.status = VideoStatus::Reconnecting;
        }
    }

    fn ask_again(&mut self) {
        self.cut();
        (self.unasked, self.expected, self.place) = (true, None, None);
    }

    /// Whether the server heard of it. Before, the user may still be choosing what to share.
    fn is_asked(&self) -> bool {
        self.lost.is_some() || self.line.is_some()
    }

    fn is_live(&self) -> bool {
        self.status == VideoStatus::Live
    }
}

/// Is given what we capture, from its thread.
struct Lens {
    number: u64,
    video: VideoId,
    sender: Arc<Mutex<Option<Sender>>>,
    feeds: Arc<Feeds>,
    /// Weak: a capture must not keep the application open.
    orders: mpsc::WeakUnboundedSender<Order>,
}

impl Host for Lens {
    fn encoded(&mut self, picture: Encoded<'_>) {
        let Encoded { layer, timestamp, keyframe, data } = picture;
        if let Some(sender) = &*self.sender.lock() {
            sender.video(layer, Picture { timestamp, keyframe, data });
        }
    }

    fn preview(&mut self, image: Image) {
        self.feeds.put(self.video, image);
    }

    fn event(&mut self, event: pictures::Event) {
        tell(&self.orders, Ask::Captured(self.number, event));
    }
}

/// The same for the sound of a screen.
struct Loud {
    number: u64,
    sender: Arc<Mutex<Option<Sender>>>,
    orders: mpsc::WeakUnboundedSender<Order>,
}

impl Listener for Loud {
    fn encoded(&mut self, frame: audio::Encoded<'_>) {
        if let Some(sender) = &*self.sender.lock() {
            sender.sound(frame.timestamp, frame.data);
        }
    }

    fn failed(&mut self, error: audio::Error) {
        tell(&self.orders, Ask::Recorded(self.number, Err(error.into())));
    }
}

/// Takes the pictures of someone from their decoder to the view.
struct Pane {
    number: u64,
    video: VideoId,
    feeds: Arc<Feeds>,
    orders: mpsc::WeakUnboundedSender<Order>,
}

impl Viewer for Pane {
    fn image(&mut self, image: Image) {
        self.feeds.put(self.video, image);
    }

    fn event(&mut self, event: ViewerEvent) {
        tell(&self.orders, Ask::Viewer(self.number, event));
    }
}

fn tell(orders: &mpsc::WeakUnboundedSender<Order>, ask: Ask) {
    if let Some(orders) = orders.upgrade() {
        let _ = orders.send(Order::Show(ask));
    }
}

/// Those who do not tell their size say 0.
fn known(size: (u32, u32)) -> Option<(u32, u32)> {
    Some(size).filter(|size| size.0 > 0 && size.1 > 0)
}

/// Enough for pictures of that size, in bits per second: no more is asked of the network.
fn budget(settings: &Settings) -> u32 {
    let points = u64::from(settings.width) * u64::from(settings.height) * u64::from(settings.framerate);
    (points * 9 / 100).clamp(FIRST_RATE.into(), u32::MAX.into()) as u32
}

impl Shows {
    fn streams(&mut self) -> impl Iterator<Item = (Which, &mut Stream)> {
        let ours = self.screen.iter_mut().map(|ours| (Which::Screen, &mut ours.stream));
        ours.chain(self.streams.iter_mut().map(|(user, theirs)| (Which::Stream(*user), &mut theirs.stream)))
    }

    fn stream(&mut self, which: Which) -> Option<&mut Stream> {
        self.streams().find(|(known, _)| *known == which).map(|(_, stream)| stream)
    }

    /// The next event of any stream. Never without one.
    pub async fn next(&mut self) -> (StreamName, Option<VoiceEvent>) {
        poll_fn(|cx| {
            for (which, stream) in self.streams() {
                let Some(line) = &mut stream.line else { continue };
                if let Poll::Ready(event) = line.events.poll_recv(cx) {
                    return Poll::Ready((StreamName(which), event));
                }
            }
            Poll::Pending
        })
        .await
    }

    pub fn deadline(&mut self) -> Option<Instant> {
        self.streams().filter_map(|(_, stream)| stream.deadline()).min()
    }

    /// Whether the others are to be told that our camera is on.
    pub fn has_camera(&self) -> bool {
        self.camera.as_ref().is_some_and(|camera| !camera.sent.formats.is_empty())
    }

    /// The main gateway began another session: it forgot everything.
    pub fn forgotten(&mut self) {
        self.owed.clear();
        for (_, stream) in self.streams() {
            if stream.is_asked() {
                stream.ask_again();
            }
        }
    }

    /// The connection of the call was made again: nothing is known of it.
    pub fn joined(&mut self, sender: Sender) {
        if let Some(camera) = &mut self.camera {
            *camera.sender.lock() = Some(sender);
            (camera.rate, camera.wanted) = (None, [true; MAX_LAYERS]);
        }
    }

    /// What the connection of the call says of our camera, and who has one.
    pub fn line_event(&mut self, event: VoiceEvent) {
        if let VoiceEvent::People(people) = event {
            let offered = people.iter().filter_map(|person| Some((person.user, known(person.video?)))).collect();
            let before = std::mem::replace(&mut self.offered, offered);
            self.over.extend(before.into_keys().filter(|user| !self.offered.contains_key(user)));
        } else if let Some(camera) = &mut self.camera {
            camera.network(event);
        }
    }

    pub fn handles(&self) -> impl Iterator<Item = &Arc<voice::VoiceHandle>> {
        let ours = self.screen.iter().map(|ours| &ours.stream);
        ours.chain(self.streams.values().map(|theirs| &theirs.stream))
            .filter_map(|stream| stream.line.as_ref())
            .map(|line| &line.handle)
    }

    fn capture(&mut self, number: u64) -> Option<(Which, &mut Ours)> {
        let screen = self.screen.as_mut().map(|ours| (Which::Screen, ours));
        let camera = self.camera.as_mut().map(|ours| (Which::Camera, ours));
        [screen, camera].into_iter().flatten().find(|(_, ours)| ours.number == number)
    }

    /// Whose video a decoder shows.
    fn decoder(&self, number: u64) -> Option<(Snowflake, bool)> {
        let camera = self.cameras.iter().find(|(_, decoder)| decoder.number == number).map(|(user, _)| (*user, false));
        let screen = |theirs: &Theirs| theirs.decoder.as_ref().is_some_and(|decoder| decoder.number == number);
        camera.or_else(|| self.streams.iter().find(|(_, theirs)| screen(theirs)).map(|(user, _)| (*user, true)))
    }

    /// As shown.
    pub fn videos(&self, instance: Option<InstanceId>) -> Videos {
        let Some(instance) = instance else { return Videos::default() };
        let key = |user: &Snowflake| Key::new(instance, *user);
        let sent = |ours: &Ours| {
            // Without anybody who looks, the last rate stays as it was, and nobody sees less.
            let slow = ours.wanted.contains(&true) && ours.rate.is_some_and(|rate| rate < SLOW.min(ours.limit / 2));
            Sent { slow: slow && ours.sent.status == VideoStatus::Live, ..ours.sent.clone() }
        };
        let watched = |theirs: &Theirs| Watched {
            status: theirs.stream.status,
            size: theirs.size,
            paused: theirs.paused,
            viewers: theirs.viewers.clone(),
        };
        Videos {
            screen: self.screen.as_ref().map(sent),
            camera: self.camera.as_ref().map(sent),
            watched: self.streams.iter().map(|(user, theirs)| (key(user), watched(theirs))).collect(),
            cameras: self.offered.iter().map(|(user, size)| (key(user), *size)).collect(),
            failed: self.failed.iter().map(|(video, (_, error))| (*video, error.clone())).collect(),
        }
    }
}

/// Which stream an event is about: only for this module to read.
#[derive(Clone, Copy)]
pub(super) struct StreamName(Which);

impl Ours {
    fn network(&mut self, event: VoiceEvent) {
        match event {
            VoiceEvent::KeyframeWanted { layer } => self.recording.ask_keyframe(layer),
            VoiceEvent::Bitrate(rate) => self.rate = Some(rate),
            VoiceEvent::Wanted(wanted) => self.wanted = wanted,
            _ => {}
        }
    }

    /// Has the capture follow the network, and those who look. `line` is there once connected.
    fn follow(&mut self, line: Option<&mut Line>, preview: Option<(u32, u32)>) {
        let controls = Controls {
            bitrate: self.rate.unwrap_or(FIRST_RATE).min(self.limit),
            wanted: if line.is_some() { self.wanted } else { [false; MAX_LAYERS] },
            preview,
        };
        if self.controls != controls {
            self.controls = controls;
            self.recording.control(controls);
        }
        if let Some(line) = line {
            line.publish(&self.sent.formats);
        }
    }
}

impl Line {
    fn publish(&mut self, formats: &[Format]) {
        let format =
            |f: &Format| VideoFormat { width: f.width, height: f.height, framerate: f.framerate, bitrate: f.bitrate };
        let formats: Vec<_> = formats.iter().map(format).collect();
        if self.published != formats {
            self.handle.publish(&formats);
            self.published = formats;
        }
    }
}

impl Calls {
    pub(super) fn show_order(&mut self, inner: &Arc<Inner>, ask: Ask) {
        let channel = self.here.as_ref().map(|here| here.call.channel);
        let instance = channel.map(|channel| channel.instance);
        match ask {
            // We went elsewhere, or were moved, since it was chosen: other people are there.
            Ask::Share(share) if Some(share.channel) != channel => Self::misplaced(inner, share.channel, true),
            Ask::Camera(Some((asked, ..))) if Some(asked) != channel => Self::misplaced(inner, asked, false),
            Ask::Share(share) => self.share(inner, *share),
            Ask::StopSharing => self.end_video(inner, Which::Screen, None, true),
            Ask::Camera(None) => self.end_video(inner, Which::Camera, None, true),
            Ask::Camera(Some((_, source, settings))) => self.turn_on(inner, source, settings),
            Ask::Watch(person) if Some(person.instance) == instance => {
                let stream = Stream { unasked: true, lost: Some(Instant::now()), ..Stream::default() };
                let theirs = || Theirs { size: None, paused: false, viewers: BTreeSet::new(), stream, decoder: None };
                self.shows.streams.entry(person.id).or_insert_with(theirs);
            }
            Ask::StopWatching(person) if Some(person.instance) == instance => {
                self.end_video(inner, Which::Stream(person.id), None, true);
            }
            Ask::Watch(_) | Ask::StopWatching(_) | Ask::Look => {}
            Ask::Release(done) => {
                self.shows.released = true;
                self.end_video(inner, Which::Screen, None, true);
                self.end_video(inner, Which::Camera, None, true);
                self.look(inner);
                let _ = done.send(());
            }
            Ask::Retry => {
                self.shows.released = false;
                self.shows.failed.clear();
            }
            Ask::Captured(number, event) => self.captured(inner, number, event),
            Ask::Recorded(number, sound) => match (self.shows.capture(number), sound) {
                (Some((_, ours)), Ok(sound)) => ours.sound = Some(sound),
                (Some((_, ours)), Err(why)) => {
                    tracing::info!(%why, "a screen goes without its sound");
                    ours.sent.sound = ShareSound::Impossible(why);
                    hush(inner, ours.sound.take());
                }
                // It was stopped meanwhile.
                (None, sound) => hush(inner, sound.ok()),
            },
            Ask::Viewer(number, event) => self.viewer_event(inner, number, event),
        }
    }

    // ---- What we show ----

    fn misplaced(inner: &Arc<Inner>, channel: Key, screen: bool) {
        let me = inner.state.read().instance(channel.instance).map(|i| i.key(i.me.id));
        let video = me.map(|person| VideoId { person, screen });
        inner.changes.send([], video.map(|video| Notice::VideoEnded { video, why: VideoEnd::NoCall }));
    }

    fn share(&mut self, inner: &Arc<Inner>, share: Share) {
        let Share { channel: _, source, name, settings, sound } = share;
        // The stream goes on with something else in it.
        let former = self.shows.screen.take();
        let Some(mut ours) = self.record(inner, source, name, settings) else {
            self.shows.screen = former;
            return self.end_video(inner, Which::Screen, None, true);
        };
        if let Some(former) = former {
            hush(inner, former.sound);
            ours.stream = former.stream;
            ours.sent.status = ours.stream.status;
            ours.sent.viewers = former.sent.viewers;
            (ours.rate, ours.wanted) = (former.rate, former.wanted);
            *former.sender.lock() = None;
            *ours.sender.lock() = ours.stream.line.as_ref().map(|line| line.handle.sender());
        }
        ours.heard = sound;
        ours.sent.sound = if sound.is_some() { ShareSound::On } else { ShareSound::Off };
        self.shows.screen = Some(ours);
        self.record_sound(inner);
    }

    fn turn_on(&mut self, inner: &Arc<Inner>, source: Source, settings: Settings) {
        // First: many cameras only serve one at a time.
        let former = self.shows.camera.take().map(|former| (former.rate, former.wanted));
        let Some(mut ours) = self.record(inner, source, String::new(), settings) else {
            return self.end_video(inner, Which::Camera, None, true);
        };
        (ours.rate, ours.wanted) = former.unwrap_or((None, [true; MAX_LAYERS]));
        let line = self.here.as_ref().and_then(|here| here.line.as_ref());
        *ours.sender.lock() = line.map(|line| line.handle.sender());
        self.shows.camera = Some(ours);
    }

    /// Opens a source. Says why when it cannot be.
    fn record(&mut self, inner: &Arc<Inner>, source: Source, name: String, asked: Settings) -> Option<Ours> {
        let here = self.here.as_ref()?;
        let (instance, channel) = (here.call.channel.instance, here.call.channel.id);
        let (person, settings, most) = {
            let state = inner.state.read();
            let known = state.instance(instance)?;
            let limits = known.video_limits(source.is_camera(), channel);
            (known.key(known.me.id), known.allowed_video(&source, asked, channel), limits.bitrate)
        };
        self.numbers += 1;
        let (number, video) = (self.numbers, VideoId { person, screen: !source.is_camera() });
        let (sender, limit) = (Arc::<Mutex<Option<Sender>>>::default(), budget(&settings).min(most));
        let controls = Controls { bitrate: FIRST_RATE.min(limit), wanted: [false; MAX_LAYERS], preview: None };
        let lens =
            Lens { number, video, sender: sender.clone(), feeds: inner.feeds.clone(), orders: inner.calls.downgrade() };
        match inner.video.record(source.clone(), settings, controls, Box::new(lens)) {
            Ok(recording) => Some(Ours {
                number,
                sent: Sent {
                    source,
                    name,
                    status: VideoStatus::Starting,
                    formats: Vec::new(),
                    viewers: BTreeSet::new(),
                    sound: ShareSound::Off,
                    slow: false,
                },
                recording,
                controls,
                limit,
                sender,
                rate: None,
                wanted: [true; MAX_LAYERS],
                stream: Stream::default(),
                heard: None,
                sound: None,
            }),
            Err(error) => {
                inner.changes.send([], [Notice::VideoEnded { video, why: error.into() }]);
                None
            }
        }
    }

    fn captured(&mut self, inner: &Arc<Inner>, number: u64, event: pictures::Event) {
        let Some((which, ours)) = self.shows.capture(number) else { return };
        match event {
            pictures::Event::Formats(formats) => {
                ours.sent.formats = formats;
                // Only now: nobody is told of a screen that the user did not choose in the end.
                if which == Which::Screen && !ours.stream.is_asked() {
                    ours.stream.ask_again();
                }
            }
            pictures::Event::Stopped(error) => {
                let why = Some(error).filter(|error| *error != pictures::Error::Cancelled).map(VideoEnd::from);
                self.end_video(inner, which, why, true);
            }
        }
    }

    /// Records the sound that goes with our screen, once somebody can hear it.
    fn record_sound(&mut self, inner: &Arc<Inner>) {
        let Some(ours) = self.shows.screen.as_mut().filter(|ours| ours.stream.is_live()) else { return };
        let Some(heard) = ours.heard.take() else { return };
        let (number, orders, record) = (ours.number, inner.calls.downgrade(), inner.shared_sounds.clone());
        let loud = Loud { number, sender: ours.sender.clone(), orders: orders.clone() };
        // It may take a second, or never answer.
        let spawned = std::thread::Builder::new().name("shared-sound".into()).spawn(move || {
            let sound = record(heard, BITRATE, Box::new(loud));
            tell(&orders, Ask::Recorded(number, sound));
        });
        if let Err(error) = spawned {
            ours.sent.sound = ShareSound::Impossible(audio::Error::Other(error.to_string()).into());
        }
    }

    // ---- The end of one ----

    /// `leaving` tells the server too.
    fn end_video(&mut self, inner: &Arc<Inner>, which: Which, why: Option<VideoEnd>, leaving: bool) {
        let Some(here) = &mut self.here else { return };
        let instance = here.call.channel.instance;
        let Some(me) = inner.state.read().instance(instance).map(|i| i.me.id) else { return };
        let user = if let Which::Stream(user) = which { user } else { me };
        let video = VideoId { person: Key::new(instance, user), screen: which != Which::Camera };
        let asked = match which {
            Which::Camera => {
                if let Some(line) = &mut here.line {
                    line.publish(&[]);
                }
                let Some(ours) = self.shows.camera.take() else { return };
                *ours.sender.lock() = None;
                false
            }
            Which::Screen => {
                let Some(ours) = self.shows.screen.take() else { return };
                *ours.sender.lock() = None;
                hush(inner, ours.sound);
                ours.stream.is_asked()
            }
            Which::Stream(_) => {
                if self.shows.streams.remove(&user).is_none() {
                    return;
                }
                if let Some(sound) = &self.sound {
                    sound.forget(user, true);
                }
                true
            }
        };
        self.shows.failed.remove(&video);
        inner.feeds.close(video);
        if asked && leaving {
            let key = here.stream_key(user);
            self.ask_gateway(inner, instance, StreamRequest::Stop(key));
        }
        if let Some(why) = why {
            tracing::info!(%why, screen = video.screen, "video over");
            inner.changes.send([], [Notice::VideoEnded { video, why }]);
        }
    }

    /// The call is over, or goes on elsewhere. The server knows. `why` when it was not asked for.
    pub(super) fn end_videos(&mut self, inner: &Arc<Inner>, why: Option<VideoEnd>) {
        for which in [Which::Screen, Which::Camera] {
            self.end_video(inner, which, why.clone(), false);
        }
        let shows = std::mem::take(&mut self.shows);
        self.shows.released = shows.released;
        inner.feeds.close_all();
        hush(inner, shows.screen.and_then(|ours| ours.sound));
        if let Some(sound) = &self.sound {
            shows.streams.keys().for_each(|user| sound.forget(*user, true));
        }
    }

    fn ask_gateway(&self, inner: &Arc<Inner>, instance: InstanceId, request: StreamRequest) {
        if let Some(link) = inner.links.lock().get(&instance) {
            link.gateway.stream(request);
        }
    }

    // ---- The main gateway ----

    pub(super) fn stream_signal(&mut self, inner: &Arc<Inner>, instance: InstanceId, signal: StreamSignal) {
        let key = signal.key();
        let Some(here) = self.here.as_ref().filter(|here| here.call.channel.instance == instance) else { return };
        if here.stream_key(key.user) != key {
            return;
        }
        let ours = inner.state.read().instance(instance).is_some_and(|i| i.me.id == key.user);
        let which = if ours { Which::Screen } else { Which::Stream(key.user) };
        match signal {
            StreamSignal::Create(told) => {
                if let Some(stream) = self.shows.stream(which) {
                    stream.place = told.rtc_server_id.map(|server| (server, told.rtc_channel_id.unwrap_or_default()));
                }
                self.stream_told(which, &told);
            }
            StreamSignal::Update(told) => self.stream_told(which, &told),
            StreamSignal::Server(update) => {
                if self.stream_answered(key) {
                    self.connect_stream(inner, which, update);
                }
            }
            StreamSignal::Delete(over) => {
                if self.shows.stream(which).is_none_or(|stream| !stream.is_asked()) {
                    return;
                }
                let asked = self.shows.owed.contains_key(&key);
                // Of what we stopped just before asking again.
                let echo = if ours { StreamEnd::StreamEnded } else { StreamEnd::UserRequested };
                if (asked && over.reason == echo) || (asked && !self.stream_answered(key)) {
                    return;
                }
                if over.unavailable {
                    if let Some(stream) = self.shows.stream(which) {
                        stream.cut();
                        stream.expected = Some((Instant::now() + REPLACEMENT, VideoEnd::Lost));
                    }
                    return;
                }
                let why = match over.reason {
                    StreamEnd::UserRequested if !ours => None,
                    StreamEnd::UserRequested | StreamEnd::StreamEnded if ours => Some(VideoEnd::Lost),
                    StreamEnd::StreamEnded => Some(VideoEnd::NothingShared),
                    StreamEnd::StreamFull => Some(VideoEnd::Full),
                    StreamEnd::Unauthorized => Some(VideoEnd::Forbidden),
                    StreamEnd::InvalidChannel => Some(VideoEnd::NoCall),
                    _ => Some(VideoEnd::Refused),
                };
                self.end_video(inner, which, why, false);
            }
        }
    }

    /// We may not show ourselves any more.
    pub(super) fn stop_camera(&mut self, inner: &Arc<Inner>, why: VideoEnd) {
        self.end_video(inner, Which::Camera, Some(why), false);
    }

    /// Counts an answer. Returns whether it is the last one awaited.
    fn stream_answered(&mut self, key: StreamKey) -> bool {
        match self.shows.owed.get_mut(&key) {
            Some(owed) if *owed > 1 => {
                *owed -= 1;
                false
            }
            _ => {
                self.shows.owed.remove(&key);
                true
            }
        }
    }

    fn stream_told(&mut self, which: Which, told: &Told) {
        let viewers = told.viewer_ids.iter().copied().collect();
        match which {
            Which::Stream(user) => {
                if let Some(theirs) = self.shows.streams.get_mut(&user) {
                    (theirs.viewers, theirs.paused) = (viewers, told.paused);
                }
            }
            _ => {
                if let Some(ours) = &mut self.shows.screen {
                    ours.sent.viewers = viewers;
                }
            }
        }
    }

    /// Asks for the streams that are not, once the server knows that we are in the call.
    fn ask_streams(&mut self, inner: &Arc<Inner>) {
        let Some(here) = self.here.as_ref().filter(|here| here.is_placed()) else { return };
        let channel = here.call.channel;
        let ready = {
            let state = inner.state.read();
            let Some(instance) = state.instance(channel.instance) else { return };
            if instance.connection != Connection::Online {
                return;
            }
            let shared = |which| match which {
                Which::Stream(user) => state.voice_state(channel, user).is_some_and(|v| v.self_stream),
                _ => true,
            };
            let me = instance.me.id;
            let unasked = self.shows.streams().filter(|(which, stream)| stream.unasked && shared(*which));
            unasked
                .map(|(which, _)| (which, if let Which::Stream(user) = which { user } else { me }))
                .collect::<Vec<_>>()
        };
        for (which, user) in ready {
            let Some(here) = &self.here else { return };
            let key = here.stream_key(user);
            let request = match which {
                Which::Stream(_) => StreamRequest::Watch(key),
                _ => StreamRequest::Create { guild: key.guild, channel: key.channel },
            };
            if let Some(stream) = self.shows.stream(which) {
                stream.unasked = false;
                stream.expected = Some((Instant::now() + ANSWER, VideoEnd::NoAnswer));
            }
            *self.shows.owed.entry(key).or_default() += 1;
            self.ask_gateway(inner, channel.instance, request);
        }
    }

    // ---- Their connections ----

    fn connect_stream(&mut self, inner: &Arc<Inner>, which: Which, update: StreamServerUpdate) {
        let Some(here) = self.here.as_ref().map(|here| here.call.channel) else { return };
        let instance = here.instance;
        let (known, stage) = {
            let state = inner.state.read();
            let stage = state.channel(here).is_some_and(|c| c.kind == ChannelKind::Stage);
            (state.instance(instance).map(|i| (i.config.endpoints.clone(), i.me.id)), stage)
        };
        let Some(((endpoints, user), session)) = known.zip(self.sessions.get(&instance).cloned()) else { return };
        let Some(playback) = self.sound.as_ref().map(|sound| sound.engine.playback()) else { return };
        let Some(stream) = self.shows.stream(which) else { return };
        let Some(endpoint) = update.endpoint else {
            // Another server is being found.
            stream.cut();
            stream.expected = Some((Instant::now() + REPLACEMENT, VideoEnd::Lost));
            return;
        };
        let Some((server, channel)) = stream.place else {
            return self.end_video(inner, which, Some(VideoEnd::Refused), true);
        };
        stream.expected = None;
        if stream.line.is_some() {
            stream.cut();
        }
        let access = Access { user, session: Secret::new(session.expose()), token: update.token, endpoint };
        let ears =
            Arc::new(Ears { playback, scribe: None, closed: AtomicBool::new(false), pictures: Mutex::default() });
        let options = Options {
            video: if which == Which::Screen { VideoUse::Screen } else { VideoUse::Watch },
            inspector: Some(Arc::new(Probe { tools: inner.tools.clone(), instance })),
            ..Options::new(ears.clone())
        };
        let target = Target { stage, ..Target::stream(server, channel, access) };
        let (handle, events) = voice::connect(&inner.rt, &endpoints, target, options);
        let sender = handle.sender();
        stream.line = Some(Line::new(handle, events, ears));
        if let Some(ours) = self.shows.screen.as_mut().filter(|_| which == Which::Screen) {
            sender.speaking(SpeakingFlags::SCREEN);
            *ours.sender.lock() = Some(sender);
            (ours.rate, ours.wanted) = (None, [true; MAX_LAYERS]);
        }
    }

    pub(super) fn stream_event(&mut self, inner: &Arc<Inner>, name: StreamName, event: Option<VoiceEvent>) {
        let which = name.0;
        let Some(stream) = self.shows.stream(which) else { return };
        match event {
            Some(VoiceEvent::Status(Status::Connected { .. })) => {
                stream.status = VideoStatus::Live;
                stream.lost = None;
                if let Some(line) = &mut stream.line {
                    line.connected = Some(Instant::now());
                }
                self.record_sound(inner);
            }
            Some(VoiceEvent::Status(Status::Reconnecting)) => {
                stream.lost.get_or_insert_with(Instant::now);
                if stream.is_live() {
                    stream.status = VideoStatus::Reconnecting;
                }
            }
            Some(VoiceEvent::People(people)) => {
                if let Which::Stream(user) = which
                    && let Some(theirs) = self.shows.streams.get_mut(&user)
                    && let Some(size) = people.iter().find(|person| person.user == user).and_then(|p| p.video)
                {
                    theirs.size = known(size);
                }
            }
            // It always says why it ends: this is for a runtime that is closing.
            None => self.stream_closed(inner, which, Reason::Unreachable),
            Some(VoiceEvent::Closed(reason)) => self.stream_closed(inner, which, reason),
            Some(event) => {
                if let Some(ours) = self.shows.screen.as_mut().filter(|_| which == Which::Screen) {
                    ours.network(event);
                }
            }
        }
    }

    /// The connection of a stream ended for good. The call may be fine.
    fn stream_closed(&mut self, inner: &Arc<Inner>, which: Which, reason: Reason) {
        let Some(stream) = self.shows.stream(which) else { return };
        if stream.line.as_ref().and_then(|line| line.connected).is_some_and(|at| at.elapsed() > STABLE) {
            stream.again = 0;
        }
        stream.cut();
        // Another way in is about to be given.
        if stream.expected.is_some() || stream.unasked {
            return;
        }
        let again =
            matches!(reason, Reason::SessionLost | Reason::Unreachable | Reason::Refused(close::AUTHENTICATION_FAILED));
        let why = match reason {
            _ if again && stream.again < MOST_AGAIN => {
                stream.again += 1;
                return stream.ask_again();
            }
            // The main gateway says why, or begins another session.
            Reason::Ended | Reason::Disconnected | Reason::Requested => {
                stream.expected = Some((Instant::now() + MOVE, VideoEnd::Lost));
                return;
            }
            Reason::SessionLost | Reason::Unreachable | Reason::NoRoute => VideoEnd::Lost,
            Reason::Refused(_) | Reason::Unencrypted | Reason::Incompatible | Reason::Misplaced => VideoEnd::Refused,
        };
        self.end_video(inner, which, Some(why), true);
    }

    pub(super) fn show_time(&mut self, inner: &Arc<Inner>) {
        let now = Instant::now();
        let over = |stream: &Stream| {
            let expected = stream.expected.as_ref().filter(|(at, _)| *at <= now).map(|(_, why)| why.clone());
            expected.or(stream.lost.filter(|since| *since + LOST <= now).map(|_| VideoEnd::Lost))
        };
        let late: Vec<_> = self.shows.streams().filter_map(|(which, stream)| Some((which, over(stream)?))).collect();
        for (which, why) in late {
            // Nobody answers what was asked: the next answer is about something else.
            self.shows.owed.clear();
            self.end_video(inner, which, Some(why), true);
        }
    }

    // ---- What is on screen ----

    fn viewer_event(&mut self, inner: &Arc<Inner>, number: u64, event: ViewerEvent) {
        let Some((user, screen)) = self.shows.decoder(number) else { return };
        let Some(here) = &self.here else { return };
        match event {
            ViewerEvent::KeyframeWanted => {
                let stream = self.shows.streams.get(&user).and_then(|theirs| theirs.stream.line.as_ref());
                if let Some(line) = if screen { stream } else { here.line.as_ref() } {
                    line.handle.ask_keyframe(user);
                }
            }
            ViewerEvent::Failed(error) => {
                tracing::info!(%error, "a video cannot be shown");
                let video = VideoId { person: here.call.channel.with(user), screen };
                self.shows.failed.insert(video, (inner.feeds.look(video), error));
            }
        }
    }

    /// Has the captures, the connections and the decoders follow what is wanted now.
    pub(super) fn settle_shows(&mut self, inner: &Arc<Inner>) {
        let channel = self.here.as_ref().map(|here| here.call.channel);
        if self.shows.channel != channel {
            if self.shows.channel.is_some() {
                self.end_videos(inner, None);
            }
            self.shows.channel = channel;
        }
        if channel.is_none() {
            return;
        }
        self.ask_streams(inner);
        self.look(inner);
    }

    fn look(&mut self, inner: &Arc<Inner>) {
        let Some(here) = &mut self.here else { return };
        let shows = &mut self.shows;
        let instance = here.call.channel.instance;
        let me = inner.state.read().instance(instance).map(|i| i.me.id).unwrap_or_default();
        let name = |user: Snowflake, screen: bool| VideoId { person: Key::new(instance, user), screen };
        let connected = here.call.status == CallStatus::Connected;

        // Ours.
        if let Some(camera) = &mut shows.camera {
            camera.sent.status = match here.call.status {
                _ if camera.sent.formats.is_empty() => VideoStatus::Starting,
                CallStatus::Connected => VideoStatus::Live,
                _ => VideoStatus::Reconnecting,
            };
            let preview = inner.feeds.look(name(me, false)).and_then(|look| look.size);
            camera.follow(here.line.as_mut().filter(|_| connected), preview);
        }
        if let Some(mut screen) = shows.screen.take() {
            let preview = inner.feeds.look(name(me, true)).and_then(|look| look.size);
            screen.sent.status = screen.stream.status;
            let mut stream = std::mem::take(&mut screen.stream);
            let live = stream.is_live();
            screen.follow(stream.line.as_mut().filter(|_| live), preview);
            screen.stream = stream;
            shows.screen = Some(screen);
        }

        for user in shows.over.drain(..) {
            inner.feeds.close(name(user, false));
        }

        // Those of the others. A view that looks again tries again.
        shows.failed.retain(|video, (looked, _)| {
            let there = match video.screen {
                true => shows.streams.contains_key(&video.person.id),
                false => shows.offered.contains_key(&video.person.id),
            };
            there && inner.feeds.look(*video).is_none_or(|look| Some(&look) == looked.as_ref())
        });
        let mut room = if shows.released { 0 } else { MOST_DECODED };
        let (failed, numbers) = (&shows.failed, &mut self.numbers);
        let mut follow = |decoder: Option<Decoder>, video: VideoId| {
            let size = inner.feeds.look(video).and_then(|look| look.size);
            let size = size.filter(|_| room > 0 && !failed.contains_key(&video))?;
            room -= 1;
            let decoder = match decoder {
                Some(decoder) => decoder,
                None => {
                    *numbers += 1;
                    let (feeds, orders) = (inner.feeds.clone(), inner.calls.downgrade());
                    let pane = Box::new(Pane { number: *numbers, video, feeds, orders: orders.clone() });
                    match inner.video.watch(pane) {
                        Ok(watching) => Decoder { number: *numbers, watching: watching.into() },
                        Err(error) => {
                            tracing::warn!(%error, "no decoder");
                            return None;
                        }
                    }
                }
            };
            decoder.watching.show(Some(size));
            Some((decoder, Want { sound: true, video: 100, pixels: size.0.saturating_mul(size.1) }))
        };
        for (user, theirs) in &mut shows.streams {
            let shown = follow(theirs.decoder.take(), name(*user, true));
            let (decoder, want) = shown.map_or((None, Want::default()), |(decoder, want)| (Some(decoder), want));
            if let Some(line) = &theirs.stream.line {
                let given = decoder.iter().map(|decoder: &Decoder| (*user, decoder.watching.clone())).collect();
                line.ears.give(given);
                line.handle.want(*user, want);
            }
            theirs.decoder = decoder;
        }
        let mut cameras = std::mem::take(&mut shows.cameras);
        let mut seen = BTreeMap::new();
        for user in shows.offered.keys() {
            if let Some((decoder, want)) = follow(cameras.remove(user), name(*user, false)) {
                shows.cameras.insert(*user, decoder);
                seen.insert(*user, want);
            }
        }
        if let Some(line) = &mut here.line {
            line.ears.give(shows.cameras.iter().map(|(user, d)| (*user, d.watching.clone())).collect());
            line.seen = seen;
        }
    }
}

impl Ears {
    /// Who decodes the videos of each person from now on. The others are dropped.
    fn give(&self, pictures: HashMap<Snowflake, Arc<dyn Watching>>) {
        let former = {
            let known = &mut *self.pictures.lock();
            if known.is_empty() && pictures.is_empty() {
                return;
            }
            std::mem::replace(known, pictures)
        };
        drop(former);
    }
}

/// Closes a device, which may take a moment.
fn hush(inner: &Arc<Inner>, sound: Option<Box<dyn Send>>) {
    if let Some(sound) = sound {
        inner.rt.spawn_blocking(move || drop(sound));
    }
}

impl Signal {
    /// Whether it matters without a call. The task is not woken for the others.
    pub fn is_for_a_call(&self) -> bool {
        matches!(self, Self::Stream(_) | Self::People)
    }
}
