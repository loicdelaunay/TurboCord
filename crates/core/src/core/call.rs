//! The call: at most one, whatever the number of accounts. Asks the main gateway for a place, then
//! joins the voice connection of the client and the sound engine, and keeps them going.
//!
//! One task owns all of it and takes orders one at a time: those of the user, what the gateways say
//! about us, and what the engine tells. It does not know whether there is a window.

use super::{
    Core, Inner,
    shows::{Ask, Shows, StreamName, StreamSignal},
};
use crate::{
    Change, Error, InstanceId, Key, Notice, PersonSound, Result,
    clock::now_ms,
    devtools::Probe,
    disk::File,
    state::{Call, CallEnd, CallStatus, Connection, InCall, Sound, State, VideoEnd},
};
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep_until},
};
use turbocord_audio::{
    self as audio, Backend, Clip, Controls, Cue, Devices, Encoded, Engine, Host, Levels, Received, Source, Track,
};
use turbocord_client::voice::{
    self, Access, Options, Reason, Receive, Sender, SoundFrame, SpeakingFlags, Status, Target, VideoFormat, VideoFrame,
    VideoUse, VoiceEvent, VoiceHandle, Want,
};
use turbocord_model::{
    ChannelKind, Event, Secret, Snowflake, VoiceState,
    gateway::{StreamKey, UpdateVoiceState, VoiceServerUpdate},
    voice::close,
};
use turbocord_video::Watching;

/// For the main gateway to answer. A full channel gets no answer at all.
pub(super) const ANSWER: Duration = Duration::from_secs(10);
/// For its answer to what we no longer want, before asking for something else. Answers do not say
/// what they answer: two questions at once would be mixed up.
const ECHO: Duration = Duration::from_secs(2);
/// For what it already sent to arrive.
const IN_FLIGHT: Duration = Duration::from_millis(500);
/// For it to say where we were moved, once the voice server let go of us.
pub(super) const MOVE: Duration = Duration::from_secs(5);
/// For another voice server, once told that the former one went away.
pub(super) const REPLACEMENT: Duration = Duration::from_secs(60);
/// Without a connection for that long, we have left.
const LOST: Duration = Duration::from_secs(300);
/// How many times in a row a lost session is asked for again.
pub(super) const MOST_AGAIN: u32 = 3;
/// A connection that lasted this long was a good one: the next failure is a new one.
pub(super) const STABLE: Duration = Duration::from_secs(30);
/// Of the last sound, before the devices close.
const FAREWELL: Duration = Duration::from_millis(900);
/// Some sound servers never answer.
const DEVICES: Duration = Duration::from_secs(5);

/// Opens the devices of the computer, or others in tests.
pub type Backends = Arc<dyn Fn() -> Box<dyn Backend> + Send + Sync>;

pub(super) enum Order {
    Join {
        channel: Key,
        /// `None` in a private conversation.
        guild: Option<Key>,
        /// Calls the others once we are there.
        ring: bool,
    },
    /// Answers once it is done.
    Leave(Option<oneshot::Sender<()>>),
    /// The settings changed, or whether we are muted, or who calls whom.
    Refresh,
    /// The key to talk is held, or not any more.
    Talk(bool),
    Test(bool),
    Gateway(InstanceId, Signal),
    /// From the engine of that number.
    Engine(u64, audio::Event),
    /// About videos.
    Show(Ask),
    /// Something to listen to for ourselves, or nothing any more.
    Listen(Option<Arc<Track>>),
    /// A sound that someone plays in the call of an instance, and how loud.
    Effect(InstanceId, Arc<Clip>, f32),
}

/// What the main gateway of an instance says that matters to a call.
pub(super) enum Signal {
    /// A new session, under that name: we are in no channel.
    Session(Secret),
    /// The same session is back.
    Resumed,
    /// Our own place, on this device or another one.
    Place(Box<VoiceState>),
    Server(VoiceServerUpdate),
    /// About a shared screen.
    Stream(StreamSignal),
    /// The place of someone else, or what they show.
    People,
    /// Channels changed.
    Channels,
    /// The user went offline, or removed the account.
    Closed,
}

impl Signal {
    /// `me` is only known once the first session started.
    pub fn of(event: &Event, me: Option<Snowflake>) -> Option<Self> {
        Some(match event {
            Event::Ready(ready) => Self::Session(Secret::new(ready.session_id.clone())),
            Event::VoiceStateUpdate(state) if Some(state.user_id) == me => Self::Place(Box::new(state.clone())),
            Event::VoiceStateUpdate(_) => Self::People,
            Event::VoiceServerUpdate(update) => Self::Server(update.clone()),
            Event::GuildDelete(_) | Event::ChannelDelete(_) | Event::ChannelUpdate(_) => Self::Channels,
            event => Self::Stream(StreamSignal::of(event)?),
        })
    }
}

/// What others may look at, without asking the task.
#[derive(Default)]
pub(super) struct Live {
    engine: Option<Arc<Engine>>,
    line: Option<Arc<VoiceHandle>>,
    streams: Vec<Arc<VoiceHandle>>,
}

impl Live {
    /// The network changed, or the computer woke up.
    pub fn poke(&self) {
        self.line.iter().chain(&self.streams).for_each(|line| line.poke());
    }
}

/// For the developer mode.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CallMeasures {
    pub network: Option<voice::Measures>,
    pub sound: Option<audio::Measures>,
}

impl Core {
    /// Joins a voice channel or the call of a conversation, leaving the one where we were, on any
    /// instance. Also answers a call that rings. Returns at once: what follows is in [`State::call`],
    /// or a [`Notice::CallEnded`].
    pub fn join_call(&self, channel: Key) -> Result<()> {
        self.join(channel, false)
    }

    /// Calls the people of a private conversation: joins its call, and has it ring at them. When
    /// there is a call already, only joins it.
    pub async fn start_call(&self, channel: Key) -> Result<()> {
        if self.read(|state| state.private_call(channel).is_some()) {
            return self.join(channel, false);
        }
        // Before anything is heard: a server says no in silence afterwards.
        let info = self.request(channel.instance, move |rest| async move { rest.call_info(channel.id).await }).await?;
        if !info.ringable {
            return Err(CallEnd::CannotCall.into());
        }
        self.join(channel, true)
    }

    /// Calls someone again, or everybody who is not there. We have to be in the call.
    pub async fn ring(&self, channel: Key, person: Option<Snowflake>) -> Result<()> {
        let people = person.map(|person| vec![person]);
        self.request(channel.instance, move |rest| async move { rest.ring(channel.id, people.as_deref()).await }).await
    }

    /// Stops calling someone.
    pub async fn stop_ringing(&self, channel: Key, person: Snowflake) -> Result<()> {
        self.request(channel.instance, move |rest| async move { rest.stop_ringing(channel.id, &[person]).await }).await
    }

    /// Refuses a call that rings here, and on our other devices.
    pub async fn refuse_call(&self, channel: Key) -> Result<()> {
        let me = self.0.update(|state, fx| {
            state.refuse(channel, fx);
            state.instance(channel.instance).map(|i| i.me.id)
        });
        // At once, whatever the server says.
        self.0.order(Order::Refresh);
        self.stop_ringing(channel, me.ok_or(Error::UnknownInstance)?).await
    }

    fn join(&self, channel: Key, ring: bool) -> Result<()> {
        let guild = self.read(|state| {
            let instance = state.instance(channel.instance).ok_or(Error::UnknownInstance)?;
            if instance.connection != Connection::Online {
                return Err(Error::LoggedOut);
            }
            // Already there: the task sees to it. What is shown may be behind what was just asked,
            // such as leaving.
            let there = state.call.as_ref().is_some_and(|call| call.channel == channel);
            match state.call_refused(channel) {
                Some(why) if !there => Err(why.into()),
                _ if instance.private_channels.contains_key(&channel.id) => Ok(None),
                _ => state.guild_of(channel).map(Some).ok_or(Error::NotFound),
            }
        })?;
        self.0.order(Order::Join { channel, guild, ring });
        Ok(())
    }

    pub fn leave_call(&self) {
        self.0.order(Order::Leave(None));
    }

    /// Closes our microphone, in this call and the next ones. Speaking again means hearing again.
    pub fn mute_self(&self, muted: bool) {
        self.switch(|saved| (muted, saved.1 && muted));
    }

    /// Hears nobody any more, and closes the microphone meanwhile.
    pub fn deafen_self(&self, deafened: bool) {
        self.switch(|saved| (saved.0, deafened));
    }

    fn switch(&self, change: impl FnOnce((bool, bool)) -> (bool, bool)) {
        {
            let saved = &mut self.0.state.write().saved;
            let before = (saved.muted, saved.deafened);
            (saved.muted, saved.deafened) = change(before);
            if before == (saved.muted, saved.deafened) {
                return;
            }
        }
        self.0.disk.changed(File::State);
        self.0.changes.send([Change::Call], []);
        self.0.order(Order::Refresh);
    }

    /// How we hear someone, now and in the next calls on that instance.
    pub fn hear_person(&self, sound: PersonSound) {
        self.update_settings(|settings| settings.voice.hear(sound));
    }

    /// The key to talk is held, or not any more. Only matters when the settings ask for one.
    pub fn push_to_talk(&self, held: bool) {
        self.0.order(Order::Talk(held));
    }

    /// Lets us hear our own microphone. During a call, nobody else hears it meanwhile.
    pub fn test_microphone(&self, on: bool) {
        self.0.order(Order::Test(on));
    }

    /// To be asked while it is displayed, at the pace of the display. `None` outside of a call or a test.
    pub fn sound_levels(&self) -> Option<Levels> {
        self.0.live.lock().engine.as_ref().map(|engine| engine.levels())
    }

    pub fn call_measures(&self) -> CallMeasures {
        let live = self.0.live.lock();
        CallMeasures {
            network: live.line.as_ref().map(|line| line.measures()),
            sound: live.engine.as_ref().map(|engine| engine.measures()),
        }
    }

    /// The microphones and speakers of this computer, to choose one in the settings.
    pub async fn sound_devices(&self) -> Result<Devices> {
        let (backends, (answer, answered)) = (self.0.backends.clone(), oneshot::channel());
        // One at a time, or the settings, which ask again and again, would leave hundreds behind.
        let turn = self.0.asking_devices.clone().lock_owned();
        let turn = self.run(async move { tokio::time::timeout(DEVICES, turn).await }).await?;
        let Ok(turn) = turn else { return Err(audio::Error::NoAnswer.into()) };
        // A thread of its own, to be left behind if the sound server never answers.
        std::thread::Builder::new().name("sound-devices".into()).spawn(move || {
            let found = backends().devices();
            drop(turn);
            let _ = answer.send(found);
        })?;
        let wait = self.run(async move { tokio::time::timeout(DEVICES, answered).await }).await?;
        let devices = wait.ok().and_then(|answer| answer.ok());
        Ok(devices.unwrap_or(Err(audio::Error::NoAnswer))?)
    }
}

impl Inner {
    pub(super) fn order(&self, order: Order) {
        // Refused once everything is closing.
        let _ = self.calls.send(order);
    }

    /// Leaves the call, and waits for the server to be told.
    pub(super) async fn hang_up(&self) {
        let (done, left) = oneshot::channel();
        self.order(Order::Leave(Some(done)));
        let _ = tokio::time::timeout(Duration::from_secs(1), left).await;
    }
}

/// Runs for as long as the application, and does nothing without a call.
pub(super) async fn run(inner: Weak<Inner>, mut orders: mpsc::UnboundedReceiver<Order>) {
    let mut calls = Calls {
        inner,
        sessions: HashMap::new(),
        here: None,
        asked: HashMap::new(),
        sound: None,
        numbers: 0,
        devices: Sound::default(),
        heard: BTreeSet::new(),
        talking: false,
        testing: false,
        listening: None,
        ringing_until: None,
        shows: Shows::default(),
    };
    loop {
        let deadline = calls.deadline();
        let events = calls.here.as_mut().and_then(|here| here.line.as_mut()).map(|line| &mut line.events);
        let wake = tokio::select! {
            order = orders.recv() => match order {
                Some(order) => Wake::Order(order),
                None => return,
            },
            event = next(events) => Wake::Line(event),
            (stream, event) = calls.shows.next() => Wake::Stream(stream, event),
            () = sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => Wake::Time,
        };
        let Some(inner) = calls.inner.upgrade() else { return };
        let mut done = None;
        match wake {
            Wake::Order(Order::Leave(answer)) => {
                calls.end(&inner, None, true);
                done = answer;
            }
            Wake::Order(order) => calls.order(&inner, order),
            Wake::Line(Some(event)) => calls.line_event(&inner, event),
            // It always says why it ends: this is for a runtime that is closing.
            Wake::Line(None) => calls.closed(&inner, Reason::Unreachable),
            Wake::Stream(stream, event) => calls.stream_event(&inner, stream, event),
            Wake::Time => calls.time(&inner),
        }
        calls.settle(&inner);
        calls.show(&inner);
        if let Some(done) = done {
            let _ = done.send(());
        }
    }
}

enum Wake {
    Order(Order),
    Line(Option<VoiceEvent>),
    Stream(StreamName, Option<VoiceEvent>),
    Time,
}

async fn next(events: Option<&mut mpsc::Receiver<VoiceEvent>>) -> Option<VoiceEvent> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

pub(super) struct Calls {
    inner: Weak<Inner>,
    /// How each main gateway names our connection: it tells our places from those of other devices.
    pub(super) sessions: HashMap<InstanceId, Secret>,
    pub(super) here: Option<Here>,
    /// What each main gateway was last asked and has not answered yet, by when it should have. No
    /// channel is to leave.
    asked: HashMap<InstanceId, (Option<Snowflake>, Instant)>,
    pub(super) sound: Option<Running>,
    /// Numbers the engines, the captures and the decoders.
    pub(super) numbers: u64,
    devices: Sound,
    /// Those whom the engine plays now.
    heard: BTreeSet<Snowflake>,
    talking: bool,
    testing: bool,
    /// What we listen to, apart from the call.
    listening: Option<Arc<Track>>,
    /// When what rings here has rung for too long.
    ringing_until: Option<Instant>,
    pub(super) shows: Shows,
}

/// The call, from the moment it is wanted.
pub(super) struct Here {
    /// As shown.
    pub call: Call,
    /// Our place, once the server confirmed it.
    place: Option<VoiceState>,
    /// Not allowed to talk, and to hear, as last said by the server. Still true while it is away.
    silenced: (bool, bool),
    pub line: Option<Line>,
    /// Where to connect, received before our place.
    offer: Option<Offer>,
    /// By when the main gateway must have said something, and what it means otherwise.
    expected: Option<(Instant, CallEnd)>,
    /// To be asked once the main gateway is back, or has answered something else.
    unasked: bool,
    /// How many times it was asked for again, without a good connection since.
    again: u32,
    /// Without a connection since.
    lost: Option<Instant>,
    /// Muted, deafened, and whether our camera is on, as last told to the server.
    told: (bool, bool, bool),
    /// The others are to be called once we are there.
    ring: bool,
}

struct Offer {
    token: Secret,
    endpoint: String,
}

/// A voice connection.
pub(super) struct Line {
    pub handle: Arc<VoiceHandle>,
    pub events: mpsc::Receiver<VoiceEvent>,
    pub ears: Arc<Ears>,
    pub connected: Option<Instant>,
    /// Of our video, as last said there.
    pub published: Vec<VideoFormat>,
    /// The cameras on screen, and how.
    pub seen: BTreeMap<Snowflake, Want>,
}

impl Line {
    pub fn new(handle: VoiceHandle, events: mpsc::Receiver<VoiceEvent>, ears: Arc<Ears>) -> Self {
        let handle = Arc::new(handle);
        Self { handle, events, ears, connected: None, published: Vec::new(), seen: BTreeMap::new() }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.ears.closed.store(true, Ordering::Relaxed);
    }
}

/// The sound engine, and what it was last told.
pub(super) struct Running {
    number: u64,
    pub engine: Arc<Engine>,
    /// Where our frames go.
    mouth: Arc<Mutex<Option<Sender>>>,
    settings: audio::Settings,
    controls: Controls,
    /// Numbers of people only mean something on one instance.
    instance: Option<InstanceId>,
    volumes: BTreeMap<Source, f32>,
    /// Nothing needs it any more: it only finishes the last sound.
    until: Option<Instant>,
}

/// Gives the engine and the decoders what the network receives.
pub(super) struct Ears {
    pub playback: audio::Playback,
    /// Writes down what is said. Only for the call itself, not for what goes with a screen.
    pub scribe: Option<super::scribe::Shared>,
    /// Some frames may still come from a connection that was replaced.
    pub closed: AtomicBool,
    /// Who decodes the videos on screen.
    pub pictures: Mutex<HashMap<Snowflake, Arc<dyn Watching>>>,
}

impl Receive for Ears {
    fn sound(&self, frame: SoundFrame<'_>) {
        if !self.closed.load(Ordering::Relaxed) {
            if let Some(scribe) = self.scribe.as_ref().filter(|_| !frame.screen) {
                scribe.hear(frame.user, frame.timestamp, frame.data);
            }
            self.playback.push(Received {
                source: Source { person: frame.user.0, screen: frame.screen },
                ssrc: frame.ssrc,
                sequence: frame.sequence,
                timestamp: frame.timestamp,
                data: frame.data,
            });
        }
    }

    fn video(&self, frame: VideoFrame<'_>) {
        let watching = self.pictures.lock().get(&frame.user).cloned();
        if let Some(watching) = watching {
            let VideoFrame { user: _, timestamp, keyframe, data } = frame;
            watching.push(turbocord_video::Received { timestamp, keyframe, data });
        }
    }
}

/// What the engine calls, from its thread.
struct Mouth {
    number: u64,
    sender: Arc<Mutex<Option<Sender>>>,
    /// Weak: the engine must not keep the application open.
    orders: mpsc::WeakUnboundedSender<Order>,
    scribe: super::scribe::Shared,
    /// Who we are in that call.
    me: Option<Snowflake>,
}

impl Host for Mouth {
    fn encoded(&mut self, frame: Encoded<'_>) {
        if let Some(me) = self.me {
            self.scribe.hear(me, frame.timestamp, frame.data);
        }
        if let Some(sender) = &*self.sender.lock() {
            sender.sound(frame.timestamp, frame.data);
        }
    }

    fn event(&mut self, event: audio::Event) {
        if let Some(orders) = self.orders.upgrade() {
            let _ = orders.send(Order::Engine(self.number, event));
        }
    }
}

impl Here {
    fn new(channel: Key, guild: Option<Key>) -> Self {
        Self {
            call: Call {
                channel,
                guild,
                status: CallStatus::Joining,
                since: None,
                encrypted: None,
                code: None,
                people: BTreeMap::new(),
                speaking: false,
            },
            place: None,
            silenced: (false, false),
            line: None,
            offer: None,
            expected: None,
            unasked: false,
            again: 0,
            lost: Some(Instant::now()),
            told: (false, false, false),
            ring: false,
        }
    }

    /// Whether a server is given for our call, rather than for a former one.
    fn is_led_by(&self, update: &VoiceServerUpdate) -> bool {
        match self.call.guild {
            Some(guild) => update.guild_id == Some(guild.id),
            None => update.guild_id.is_none() && update.channel_id.is_none_or(|c| c == self.call.channel.id),
        }
    }

    /// Whether the server knows that we are there, and nothing else is being asked.
    pub fn is_placed(&self) -> bool {
        self.place.is_some() && !self.unasked && self.expected.is_none()
    }

    /// Names what someone shares in this call.
    pub fn stream_key(&self, user: Snowflake) -> StreamKey {
        StreamKey { guild: self.call.guild.map(|guild| guild.id), channel: self.call.channel.id, user }
    }

    /// Why someone put us out: in a private call there are no moderators.
    fn dismissed(&self) -> CallEnd {
        if self.call.guild.is_some() { CallEnd::Disconnected } else { CallEnd::Over }
    }

    /// The connection is over, and another one is to come.
    fn cut(&mut self) {
        self.line = None;
        self.lost.get_or_insert_with(Instant::now);
        self.call.status = if self.call.since.is_some() { CallStatus::Reconnecting } else { CallStatus::Joining };
    }
}

impl Calls {
    fn deadline(&mut self) -> Option<Instant> {
        let videos = self.shows.deadline();
        let here = self.here.as_ref();
        let expected = here.and_then(|here| here.expected.as_ref()).map(|(at, _)| *at);
        let lost = here.and_then(|here| here.lost).map(|since| since + LOST);
        let farewell = self.sound.as_ref().and_then(|sound| sound.until);
        let echo = here.filter(|here| here.unasked).and_then(|here| self.asked.get(&here.call.channel.instance));
        [expected, lost, farewell, echo.map(|(_, until)| *until), self.ringing_until, videos]
            .into_iter()
            .flatten()
            .min()
    }

    fn time(&mut self, inner: &Arc<Inner>) {
        let now = Instant::now();
        if self.sound.as_ref().is_some_and(|sound| sound.until.is_some_and(|until| until <= now)) {
            self.silence(inner);
        }
        self.show_time(inner);
        let Some(here) = &mut self.here else { return };
        let instance = here.call.channel.instance;
        if here.unasked && self.asked.get(&instance).is_some_and(|(_, until)| *until <= now) {
            self.asked.remove(&instance);
            return self.ask(inner);
        }
        if let Some((_, why)) = here.expected.take_if(|(at, _)| *at <= now) {
            let why = match why {
                CallEnd::NoAnswer => inner.state.read().call_refused(here.call.channel).unwrap_or(CallEnd::NoAnswer),
                why => why,
            };
            self.end(inner, Some(why), true);
        } else if here.lost.is_some_and(|since| since + LOST <= now) {
            self.end(inner, Some(CallEnd::Lost), true);
        }
    }

    fn order(&mut self, inner: &Arc<Inner>, order: Order) {
        match order {
            Order::Join { channel, guild, ring } => self.join(inner, channel, guild, ring),
            Order::Leave(_) | Order::Refresh => {}
            Order::Talk(held) => self.talking = held,
            Order::Test(on) => self.testing = on,
            Order::Gateway(instance, signal) => self.signal(inner, instance, signal),
            Order::Engine(number, event) => {
                if self.sound.as_ref().is_some_and(|sound| sound.number == number) {
                    self.engine_event(event);
                }
            }
            Order::Show(ask) => self.show_order(inner, ask),
            Order::Listen(track) => self.listen(track),
            Order::Effect(instance, clip, volume) => {
                let here = self.here.as_ref().is_some_and(|here| here.call.channel.instance == instance);
                if let Some(sound) = self.sound.as_ref().filter(|_| here) {
                    sound.engine.effect(clip, volume);
                }
            }
        }
    }

    fn engine_event(&mut self, event: audio::Event) {
        let call = self.here.as_mut().map(|here| &mut here.call);
        match event {
            audio::Event::Input(state) => self.devices.microphone = state,
            audio::Event::Output(state) => self.devices.speakers = state,
            audio::Event::Speaking { source: None, on } => {
                if let Some(call) = call {
                    call.speaking = on;
                }
            }
            // Another one may have taken its place since.
            audio::Event::Listened => {
                if self.listening.take_if(|track| track.is_over()).is_some()
                    && let Some(sound) = self.sound.as_mut().filter(|_| self.here.is_none())
                {
                    // The speakers still have its last moment.
                    sound.until = Some(Instant::now() + FAREWELL);
                }
            }
            // The sound of a screen is not someone who speaks.
            audio::Event::Speaking { source: Some(source), .. } if source.screen => {}
            audio::Event::Speaking { source: Some(source), on } => {
                let user = Snowflake(source.person);
                if on {
                    self.heard.insert(user);
                } else {
                    self.heard.remove(&user);
                }
                if let Some(person) = call.and_then(|call| call.people.get_mut(&user)) {
                    person.speaking = on;
                }
            }
        }
    }

    fn listen(&mut self, track: Option<Arc<Track>>) {
        let same = |former: &Arc<Track>| track.as_ref().is_some_and(|track| Arc::ptr_eq(former, track));
        if let Some(former) = self.listening.as_ref().filter(|former| !same(former)) {
            former.stop();
        }
        self.listening = track.filter(|track| !track.is_over());
        // Without an engine, it is given once there is one.
        if let Some(sound) = &self.sound {
            sound.engine.listen(self.listening.clone());
        }
    }

    // ---- The main gateway ----

    fn join(&mut self, inner: &Arc<Inner>, channel: Key, guild: Option<Key>, ring: bool) {
        if self.here.as_ref().is_some_and(|here| here.call.channel == channel) {
            return;
        }
        self.end_videos(inner, None);
        if let Some(former) = self.here.take() {
            self.forget_people(&former.call);
            if former.call.channel.instance != channel.instance {
                self.leave(inner, &former);
            }
        }
        self.here = Some(Here { ring, ..Here::new(channel, guild) });
        self.ask(inner);
    }

    /// Asks for the place we want, now or as soon as it can be.
    fn ask(&mut self, inner: &Arc<Inner>) {
        let Some(here) = &mut self.here else { return };
        let (instance, now) = (here.call.channel.instance, Instant::now());
        let online = inner.state.read().instance(instance).is_some_and(|i| i.connection == Connection::Online);
        here.unasked = !online || self.asked.get(&instance).is_some_and(|(_, until)| *until > now);
        here.expected = None;
        if !here.unasked {
            here.expected = Some((now + ANSWER, CallEnd::NoAnswer));
            self.asked.insert(instance, (Some(here.call.channel.id), now + ECHO));
            self.announce(inner);
        }
    }

    /// Tells the server that we are not there any more.
    fn leave(&mut self, inner: &Arc<Inner>, former: &Here) {
        let (instance, now) = (former.call.channel.instance, Instant::now());
        // Otherwise it has nothing to answer.
        if former.place.is_some() || self.asked.get(&instance).is_some_and(|(_, until)| *until > now) {
            self.asked.insert(instance, (None, now + ECHO));
        }
        Self::tell(inner, instance, UpdateVoiceState::default());
    }

    /// Whether the main gateway just answered what it was last asked.
    fn answered(&mut self, instance: InstanceId, signal: &Signal) -> bool {
        let Some((channel, _)) = self.asked.get(&instance) else { return false };
        let answered = match signal {
            Signal::Session(_) | Signal::Closed => true,
            Signal::Server(_) => channel.is_some(),
            Signal::Place(state) => {
                let ours = self.sessions.get(&instance).is_some_and(|s| s.expose() == state.session_id);
                ours && channel.is_none() && state.channel_id.is_none()
            }
            Signal::Resumed | Signal::Channels | Signal::Stream(_) | Signal::People => false,
        };
        if answered {
            self.asked.remove(&instance);
        }
        answered
    }

    /// Tells the server where we are, and whether we are muted.
    fn announce(&mut self, inner: &Arc<Inner>) {
        let Some(here) = &mut self.here else { return };
        here.told = switches(&inner.state.read(), &self.shows);
        let state = UpdateVoiceState {
            guild_id: here.call.guild.map(|guild| guild.id),
            channel_id: Some(here.call.channel.id),
            self_mute: here.told.0,
            self_deaf: here.told.1,
            self_video: here.told.2,
        };
        Self::tell(inner, here.call.channel.instance, state);
    }

    fn tell(inner: &Arc<Inner>, instance: InstanceId, state: UpdateVoiceState) {
        if let Some(link) = inner.links.lock().get(&instance) {
            link.gateway.set_voice_state(state);
        }
    }

    fn signal(&mut self, inner: &Arc<Inner>, instance: InstanceId, signal: Signal) {
        if let Signal::Session(session) = &signal {
            self.sessions.insert(instance, session.clone());
        }
        let answered = self.answered(instance, &signal);
        let Some(here) = self.here.as_mut().filter(|here| here.call.channel.instance == instance) else { return };
        if here.unasked && matches!(signal, Signal::Place(_) | Signal::Server(_)) {
            // About what we wanted before.
            if answered {
                self.ask(inner);
            }
            return;
        }
        match signal {
            Signal::Session(_) => {
                // The server forgot our place. The sound goes on until it says where to connect.
                here.place = None;
                here.offer = None;
                self.shows.forgotten();
                self.look_for_channel(inner);
                self.ask(inner);
            }
            Signal::Resumed if here.unasked => self.ask(inner),
            Signal::Resumed => {}
            Signal::Place(state) => self.placed(inner, *state),
            Signal::Server(update) if here.is_led_by(&update) => {
                let Some(endpoint) = update.endpoint else {
                    // Another one is being found.
                    here.cut();
                    here.offer = None;
                    here.expected = Some((Instant::now() + REPLACEMENT, CallEnd::Lost));
                    return;
                };
                here.offer = Some(Offer { token: update.token, endpoint });
                self.connect(inner);
            }
            Signal::Server(_) => {}
            Signal::Stream(signal) => self.stream_signal(inner, instance, signal),
            // What waits for them is looked at after each order.
            Signal::People => {}
            Signal::Channels => self.look_for_channel(inner),
            Signal::Closed => self.end(inner, None, false),
        }
    }

    /// Whether the channel or the conversation of the call is still there.
    fn look_for_channel(&mut self, inner: &Arc<Inner>) {
        let Some(here) = &self.here else { return };
        let channel = here.call.channel;
        let there = inner.state.read().instance(channel.instance).is_some_and(|i| i.has_channel(channel.id));
        if !there {
            let why = if here.call.guild.is_some() { CallEnd::Gone } else { CallEnd::Over };
            self.end(inner, Some(why), false);
        }
    }

    /// The server says where our account is.
    fn placed(&mut self, inner: &Arc<Inner>, state: VoiceState) {
        let Some(here) = &mut self.here else { return };
        if state.guild_id != here.call.guild.map(|guild| guild.id) {
            return;
        }
        let ours = self.sessions.get(&here.call.channel.instance).is_some_and(|s| s.expose() == state.session_id);
        // Until our place is confirmed, what comes is about where we were before asking.
        let confirmed = here.place.is_some();
        match state.channel_id {
            // Named after the other device too when it left this guild for another one.
            _ if !ours && confirmed => self.end(inner, Some(CallEnd::Elsewhere), false),
            _ if !ours => {}
            Some(channel) if channel == here.call.channel.id => {
                here.silenced = silenced(&state);
                let hidden = here.told.2 && !state.self_video;
                here.place = Some(state);
                // An answer to what was said before our camera was on looks the same.
                if hidden && let Some(why) = inner.state.read().sharing_refused() {
                    self.stop_camera(inner, why);
                }
                self.connect(inner);
            }
            // Moved by someone. The server to connect to comes next.
            Some(channel) if confirmed => {
                let (channel, guild) = (here.call.channel.with(channel), here.call.guild);
                let moved = Here {
                    silenced: silenced(&state),
                    place: Some(state),
                    expected: Some((Instant::now() + ANSWER, CallEnd::NoAnswer)),
                    told: here.told,
                    ..Here::new(channel, guild)
                };
                // Other people are there: it takes another click to show them something.
                self.end_videos(inner, Some(VideoEnd::NoCall));
                let Some(here) = &mut self.here else { return };
                let former = std::mem::replace(here, moved);
                self.forget_people(&former.call);
            }
            None if confirmed => {
                let channel = here.call.channel;
                let why = inner.state.read().call_refused(channel).filter(|why| *why != CallEnd::Full);
                let why = why.unwrap_or(here.dismissed());
                self.end(inner, Some(why), false);
            }
            _ => {}
        }
    }

    /// Ends the call, and says why unless it was asked. `leaving` tells the server too.
    fn end(&mut self, inner: &Arc<Inner>, why: Option<CallEnd>, leaving: bool) {
        self.end_videos(inner, None);
        let Some(here) = self.here.take() else { return };
        let channel = here.call.channel;
        self.forget_people(&here.call);
        if leaving {
            self.leave(inner, &here);
        }
        if let Some(why) = why {
            tracing::info!(%why, "call over");
            inner.changes.send([], [Notice::CallEnded { channel, why }]);
        }
        self.play(inner, Cue::Disconnected);
    }

    // ---- The voice connection ----

    /// Connects where the server said, once it confirmed our place.
    fn connect(&mut self, inner: &Arc<Inner>) {
        let Some(here) = self.here.as_mut().filter(|here| here.place.is_some() && here.offer.is_some()) else { return };
        let instance = here.call.channel.instance;
        let known = {
            let state = inner.state.read();
            state.instance(instance).map(|i| (i.config.endpoints.clone(), i.me.id))
        };
        let Some(((endpoints, user), session)) = known.zip(self.sessions.get(&instance).cloned()) else { return };
        let Some(sound) = &self.sound else { return };
        let Some(Offer { token, endpoint }) = here.offer.take() else { return };
        here.expected = None;
        here.unasked = false;
        if here.line.is_some() {
            here.cut();
        }
        // The new connection only tells who is there: not that nobody is.
        for user in std::mem::take(&mut here.call.people).keys() {
            sound.forget(*user, false);
        }
        here.call.code = None;
        let ears = Arc::new(Ears {
            playback: sound.engine.playback(),
            scribe: Some(inner.scribe.clone()),
            closed: AtomicBool::new(false),
            pictures: Mutex::default(),
        });
        let (channel, access) = (here.call.channel.id, Access { user, session, token, endpoint });
        let stage = inner.state.read().channel(here.call.channel).is_some_and(|c| c.kind == ChannelKind::Stage);
        let target = match here.call.guild {
            Some(guild) => Target { stage, ..Target::guild(guild.id, channel, access) },
            None => Target::call(channel, access),
        };
        let options = Options {
            // Said once and for all: a camera may come later, ours or not.
            video: VideoUse::Camera,
            inspector: Some(Arc::new(Probe { tools: inner.tools.clone(), instance })),
            ..Options::new(ears.clone())
        };
        let (handle, events) = voice::connect(&inner.rt, &endpoints, target, options);
        handle.sender().speaking(SpeakingFlags::MICROPHONE);
        for person in &inner.state.read().settings.voice.people {
            if person.muted && person.person.instance == instance {
                handle.want(person.person.id, SILENT);
            }
        }
        *sound.mouth.lock() = Some(handle.sender());
        self.shows.joined(handle.sender());
        here.line = Some(Line::new(handle, events, ears));
    }

    fn line_event(&mut self, inner: &Arc<Inner>, event: VoiceEvent) {
        let Some(here) = &mut self.here else { return };
        match event {
            VoiceEvent::Status(Status::Connected { encrypted, .. }) => {
                if let Some(line) = &mut here.line {
                    line.connected = Some(Instant::now());
                }
                here.lost = None;
                here.call.status = CallStatus::Connected;
                here.call.encrypted = Some(encrypted);
                if here.call.since.is_none() {
                    here.call.since = Some(now_ms());
                    self.play(inner, Cue::Joined);
                }
            }
            VoiceEvent::Status(Status::Connecting) => {}
            VoiceEvent::Status(Status::Reconnecting) => {
                here.lost.get_or_insert_with(Instant::now);
                here.call.status = CallStatus::Reconnecting;
            }
            VoiceEvent::People(people) => {
                self.shows.line_event(VoiceEvent::People(people.clone()));
                let known = std::mem::take(&mut here.call.people);
                let now = people.iter().map(|person| {
                    (person.user, InCall { state: person.state, speaking: self.heard.contains(&person.user) })
                });
                here.call.people = now.collect();
                let gone: Vec<_> = known.keys().filter(|u| !here.call.people.contains_key(u)).copied().collect();
                let came = here.call.people.keys().any(|user| !known.contains_key(user));
                // Those who were there before us did not just come.
                let settled = here.line.as_ref().is_some_and(|line| line.connected.is_some_and(is_past));
                if let Some(sound) = &self.sound {
                    gone.iter().for_each(|user| sound.forget(*user, false));
                }
                if settled && came {
                    self.play(inner, Cue::Joined);
                } else if settled && !gone.is_empty() {
                    self.play(inner, Cue::Left);
                }
            }
            VoiceEvent::Code(code) => here.call.code = code,
            VoiceEvent::Closed(reason) => self.closed(inner, reason),
            // Who speaks is told by the engine, from what is heard.
            VoiceEvent::Speaking { .. } => {}
            event @ (VoiceEvent::KeyframeWanted { .. } | VoiceEvent::Bitrate(_) | VoiceEvent::Wanted(_)) => {
                self.shows.line_event(event);
            }
        }
    }

    /// The voice connection ended for good.
    fn closed(&mut self, inner: &Arc<Inner>, reason: Reason) {
        let Some(here) = &mut self.here else { return };
        let stable = here.line.as_ref().and_then(|line| line.connected).is_some_and(|at| at.elapsed() > STABLE);
        if stable {
            here.again = 0;
        }
        here.cut();
        // Another server is about to be given.
        if here.expected.is_some() || here.unasked {
            return;
        }
        let why = match reason {
            Reason::SessionLost if here.again < MOST_AGAIN => {
                here.again += 1;
                return self.ask(inner);
            }
            // A token serves once: refused means that a former attempt used it, or that another one
            // is on its way. Asking at once would make that one worthless too, and so on.
            Reason::Refused(close::AUTHENTICATION_FAILED) if here.again < MOST_AGAIN => {
                here.again += 1;
                here.unasked = true;
                let channel = here.call.channel;
                self.asked.insert(channel.instance, (Some(channel.id), Instant::now() + IN_FLIGHT));
                return;
            }
            Reason::Disconnected => {
                here.expected = Some((Instant::now() + MOVE, here.dismissed()));
                return;
            }
            Reason::Unreachable => {
                let instance = here.call.channel.instance;
                let online = inner.state.read().instance(instance).is_some_and(|i| i.connection == Connection::Online);
                if !online {
                    // The whole server is away, or the network.
                    here.unasked = true;
                    return;
                }
                CallEnd::Lost
            }
            Reason::Requested | Reason::SessionLost => CallEnd::Lost,
            Reason::Ended if here.call.guild.is_none() => CallEnd::Over,
            Reason::Ended => CallEnd::Gone,
            Reason::Refused(code) => CallEnd::Refused(code),
            Reason::Unencrypted => CallEnd::Unencrypted,
            Reason::Incompatible | Reason::Misplaced => CallEnd::Incompatible,
            Reason::NoRoute => CallEnd::NoRoute,
        };
        self.end(inner, Some(why), true);
    }

    // ---- The sound ----

    /// Has the engine, the connection and the server follow what is wanted now.
    fn settle(&mut self, inner: &Arc<Inner>) {
        self.settle_shows(inner);
        self.ringing_until = inner.update(|state, fx| state.expire_rings(fx)).map(Instant::from_std);
        self.call_others(inner);
        let (settings, muted, bitrate, volumes, silent, ring) = {
            let state = inner.state.read();
            let settings = &state.settings.voice;
            let channel = self.here.as_ref().map(|here| here.call.channel);
            let theirs = || settings.people.iter().filter(|p| channel.is_some_and(|c| c.instance == p.person.instance));
            (
                settings.sound.clone(),
                switches(&state, &self.shows),
                channel.and_then(|channel| state.channel(channel)).and_then(|channel| channel.bitrate),
                theirs()
                    .flat_map(|p| {
                        [(false, p.volume), (true, p.stream)].map(|(screen, v)| (source(p.person.id, screen), v))
                    })
                    .collect::<BTreeMap<_, _>>(),
                theirs().filter(|p| p.muted).map(|p| p.person.id).collect::<Vec<_>>(),
                state.telephone(),
            )
        };
        // Not while the main gateway is away: only the last word would leave, and the server takes one
        // that changes nothing for someone who wants to connect again.
        let online = |here: &Here| {
            let instance = here.call.channel.instance;
            inner.state.read().instance(instance).is_some_and(|i| i.connection == Connection::Online)
        };
        if self.here.as_ref().is_some_and(|here| here.place.is_some() && here.told != muted && online(here)) {
            let before = self.here.as_ref().map(|here| (here.told.0, here.told.1));
            self.announce(inner);
            if before != Some((muted.0, muted.1)) {
                let cue = if muted.0 { Cue::Muted } else { Cue::Unmuted };
                self.play(inner, cue);
            }
        }
        self.devices.testing = self.testing;
        if self.here.is_none() && !self.testing && ring.is_none() && self.listening.is_none() {
            // Kept for its last sound, if any.
            if self.sound.as_ref().is_some_and(|sound| sound.until.is_none()) {
                self.silence(inner);
            }
            return;
        }
        let instance = self.here.as_ref().map(|here| here.call.channel.instance);
        // It only rang so far: nobody was heard.
        if let Some(sound) = self.sound.as_mut().filter(|sound| sound.instance.is_none() && !self.testing) {
            sound.instance = instance;
        }
        // Another instance names other people with the same numbers.
        if self.sound.as_ref().is_some_and(|sound| instance.is_some() && sound.instance != instance) {
            self.silence(inner);
        }
        let mut controls = Controls { talking: self.talking, monitor: self.testing, ring, ..Controls::default() };
        controls.deafened = true;
        if let Some(here) = &self.here {
            // What the server silences is not even captured.
            controls.muted = here.call.since.is_none() || muted.0 || here.silenced.0;
            controls.deafened = muted.1 || here.silenced.1;
            controls.bitrate = bitrate.unwrap_or(controls.bitrate);
        }
        if self.sound.is_none() && !self.start(inner, &settings, controls, instance) {
            return;
        }
        let Some(sound) = &mut self.sound else { return };
        sound.until = None;
        if sound.settings != settings {
            sound.engine.configure(settings.clone());
            sound.settings = settings;
        }
        if sound.controls != controls {
            sound.engine.control(controls);
            sound.controls = controls;
        }
        for (source, volume) in &volumes {
            if sound.volumes.get(source) != Some(volume) {
                sound.engine.set_volume(*source, *volume);
            }
        }
        for source in sound.volumes.keys().filter(|source| !volumes.contains_key(source)) {
            sound.engine.set_volume(*source, 1.0);
        }
        sound.volumes = volumes;
        if let Some(here) = &self.here
            && let Some(line) = &here.line
        {
            for user in here.call.people.keys() {
                let seen = line.seen.get(user).copied().unwrap_or_default();
                line.handle.want(*user, Want { sound: !silent.contains(user), ..seen });
            }
        }
        // It may have been waiting for the engine.
        self.connect(inner);
    }

    /// Has it ring at the others, once we are there and the server says that there is a call.
    fn call_others(&mut self, inner: &Arc<Inner>) {
        let Some(here) = self.here.as_mut().filter(|here| here.ring && here.place.is_some()) else { return };
        let channel = here.call.channel;
        if inner.state.read().private_call(channel).is_none() {
            return;
        }
        here.ring = false;
        let Ok(rest) = inner.rest(channel.instance) else { return };
        let weak = Arc::downgrade(inner);
        inner.rt.spawn(async move {
            let Err(error) = rest.ring(channel.id, None).await else { return };
            tracing::info!(%error, "nobody was called");
            if let Some(inner) = weak.upgrade() {
                inner.changes.send([], [Notice::NobodyCalled { channel }]);
            }
        });
    }

    fn start(
        &mut self,
        inner: &Arc<Inner>,
        settings: &audio::Settings,
        controls: Controls,
        instance: Option<InstanceId>,
    ) -> bool {
        self.numbers += 1;
        let (number, mouth) = (self.numbers, Arc::<Mutex<Option<Sender>>>::default());
        let me = instance.and_then(|id| inner.state.read().instance(id).map(|i| i.me.id));
        let (sender, orders) = (mouth.clone(), inner.calls.downgrade());
        let host = Mouth { number, sender, orders, scribe: inner.scribe.clone(), me };
        match Engine::start((inner.backends)(), settings.clone(), controls, Box::new(host)) {
            Ok(engine) => {
                engine.listen(self.listening.clone());
                self.sound = Some(Running {
                    number,
                    engine: Arc::new(engine),
                    mouth,
                    settings: settings.clone(),
                    controls,
                    instance,
                    volumes: BTreeMap::new(),
                    until: None,
                });
                true
            }
            Err(error) => {
                tracing::error!(%error, "no sound engine");
                self.testing = false;
                self.listen(None);
                self.end(inner, Some(CallEnd::NoSound(error)), true);
                false
            }
        }
    }

    /// Closes the devices.
    fn silence(&mut self, inner: &Arc<Inner>) {
        self.sound = None;
        self.heard.clear();
        inner.live.lock().engine = None;
        self.devices = Sound { testing: self.testing, ..Sound::default() };
    }

    /// Plays a short sound. The last one of a call keeps the speakers open until it is over.
    fn play(&mut self, inner: &Arc<Inner>, cue: Cue) {
        let Some(sound) = self.sound.as_mut().filter(|_| inner.state.read().settings.voice.cues) else { return };
        sound.engine.play(cue);
        if self.here.is_none() {
            *sound.mouth.lock() = None;
            sound.controls = Controls { deafened: true, ..Controls::default() };
            sound.engine.control(sound.controls);
            sound.until = Some(Instant::now() + FAREWELL);
        }
    }

    fn forget_people(&self, call: &Call) {
        if let Some(sound) = &self.sound {
            *sound.mouth.lock() = None;
            call.people.keys().for_each(|user| sound.forget(*user, false));
        }
    }

    // ---- What is shown ----

    fn show(&mut self, inner: &Arc<Inner>) {
        {
            let live = &mut *inner.live.lock();
            live.engine = self.sound.as_ref().map(|sound| sound.engine.clone());
            live.line = self.here.as_ref().and_then(|here| here.line.as_ref()).map(|line| line.handle.clone());
            live.streams = self.shows.handles().cloned().collect();
        }
        let call = self.here.as_ref().map(|here| &here.call);
        let videos = self.shows.videos(call.map(|call| call.channel.instance));
        inner.update(|state, fx| {
            if state.call.as_ref() != call || state.sound != self.devices || state.videos != videos {
                // Without a window, only that there is a call matters, and that we show something.
                let begins = state.call.is_some() != call.is_some()
                    || state.videos.shows_something() != videos.shows_something();
                if state.view.visible || begins {
                    fx.changes.insert(Change::Call);
                }
                state.call = call.cloned();
                state.sound = self.devices.clone();
                state.videos = videos;
            }
        });
    }
}

/// The voice of someone, or the sound of the screen that they share.
fn source(user: Snowflake, screen: bool) -> Source {
    Source { person: user.0, screen }
}

impl Running {
    pub fn forget(&self, user: Snowflake, screen: bool) {
        self.engine.playback().forget(source(user, screen));
    }
}

/// Nothing of someone.
const SILENT: Want = Want { sound: false, video: 0, pixels: 0 };

/// Whether the server is to be told that we are muted, deafened, and that our camera is on.
fn switches(state: &State, shows: &Shows) -> (bool, bool, bool) {
    (state.saved.muted || state.saved.deafened, state.saved.deafened, shows.has_camera())
}

/// Whether the server lets nobody hear us, and us hear nobody.
fn silenced(state: &VoiceState) -> (bool, bool) {
    // On a stage, someone invited to speak has not accepted yet: nobody opens our microphone for us.
    (state.mute || state.suppress || state.request_to_speak_timestamp.is_some(), state.deaf)
}

/// Long enough after connecting for those who were there to have been named.
fn is_past(connected: Instant) -> bool {
    connected.elapsed() > Duration::from_secs(1)
}
