//! Whole calls: several applications, the real server, and a microphone that hears one tone for
//! each person. Nothing leaves this computer, and no sound card is needed.
//!
//! These tests take the time that the sound takes. Their limits are wide: the narrow ones are in
//! `turbocord-audio`, with a simulated clock.

mod live;
mod network;
mod pretend;
mod private;
mod shows;

use network::Network;
use parking_lot::Mutex;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    sync::oneshot,
    task::JoinHandle,
    time::{Instant, sleep},
};
use turbocord_core::{
    ChangeReceiver, Core, CoreConfig, Error, InstanceId, Key, LoginStep, MemoryStore, NoHooks, Notice, PersonSound,
    State, Wanted,
    audio::{
        DeviceState,
        synthetic::{Ear, Synthetic},
    },
    client::{
        ChannelEdit, MemberEdit, Password, RoleEdit, auth,
        voice::{PersonState, Route},
    },
    state::{Call, CallEnd, CallStatus, Connection},
};
use turbocord_model::{ChannelKind, Permissions, Snowflake, VoiceState};
use turbocord_server::{Server, admin::Admin, config::Config};

const PASSWORD: &str = "correct horse battery";
/// One for each person, far enough from one another.
const TONES: [f32; 4] = [440.0, 620.0, 880.0, 1250.0];
/// What tells a tone that is there from one that is not. It is sent at -12 decibels.
const HEARD: f32 = -18.0;
const SILENT: f32 = -45.0;

struct World {
    dir: tempfile::TempDir,
    config: Config,
    network: Network,
    running: Option<Running>,
    guild: Snowflake,
}

struct Running {
    admin: Admin,
    stop: oneshot::Sender<()>,
    done: JoinHandle<()>,
}

/// One application, with a sound card of its own.
struct Person {
    core: Core,
    changes: Mutex<ChangeReceiver>,
    notices: Mutex<Vec<Notice>>,
    ears: Arc<Mutex<Vec<Ear>>>,
    /// Their screen, their camera, and what decodes the videos of the others.
    eyes: shows::Eyes,
    /// Their first account.
    id: InstanceId,
    /// Of the system, which outlives the application.
    keyring: Arc<MemoryStore>,
}

impl World {
    async fn start() -> Self {
        Self::start_with(|_| {}).await
    }

    async fn start_with(change: impl FnOnce(&mut Config)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut world = Self::open(dir, false).await;
        change(&mut world.config);
        world.run();
        let admin = &world.running.as_ref().unwrap().admin;
        let owner = admin.add_user("alice", PASSWORD, true).unwrap();
        world.guild = admin.create_guild(owner, "Home").unwrap();
        world
    }

    async fn open(dir: tempfile::TempDir, run: bool) -> Self {
        let web = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let network = Network::start(web.port()).await;
        let config = Config {
            data_dir: dir.path().join("server"),
            bind: Some(web),
            public_url: Some(format!("http://127.0.0.1:{}", network.port)),
            ..Default::default()
        };
        let mut world = Self { dir, config, network, running: None, guild: Snowflake(0) };
        if run {
            world.run();
        }
        world
    }

    fn run(&mut self) {
        let voice = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        self.config.voice.port = Some(voice);
        self.network.lead_to(voice);
        let server = Server::bind(self.config.clone()).unwrap();
        let (admin, (stop, stopped)) = (server.admin(), oneshot::channel::<()>());
        let done = tokio::spawn(async move {
            let over = async move { _ = stopped.await };
            server.run(over).await.unwrap();
        });
        self.running = Some(Running { admin, stop, done });
    }

    /// Stops the server. What it saved remains.
    async fn stop(&mut self) {
        let Running { admin, stop, done } = self.running.take().unwrap();
        drop(admin);
        stop.send(()).unwrap();
        done.await.unwrap();
    }

    fn admin(&self) -> &Admin {
        &self.running.as_ref().unwrap().admin
    }

    /// Opens an application whose microphone hears that tone.
    async fn person(&self, name: &str, tone: f32) -> Person {
        self.application(name, tone, Arc::default()).await
    }

    async fn application(&self, name: &str, tone: f32, keyring: Arc<MemoryStore>) -> Person {
        let ears = Arc::<Mutex<Vec<Ear>>>::default();
        let mut config = CoreConfig::new(self.dir.path().join(name), "en-US");
        config.runtime = Some(tokio::runtime::Handle::current());
        config.secrets = keyring.clone();
        let opened = ears.clone();
        config.backends = Arc::new(move || {
            let (devices, ear) = Synthetic::new(Some(tone));
            opened.lock().push(ear);
            Box::new(devices)
        });
        let eyes = shows::Eyes::default();
        eyes.give(&mut config);
        let (core, changes) = Core::start(config, Arc::new(NoHooks)).await.unwrap();
        core.update_settings(|settings| settings.voice.sound = Synthetic::settings());
        let (changes, notices) = (Mutex::new(changes), Mutex::default());
        Person { core, changes, notices, ears, eyes, id: InstanceId(0), keyring }
    }

    async fn owner(&self, tone: f32) -> Person {
        self.log_in(self.person("alice", tone).await, "alice").await
    }

    async fn log_in(&self, mut person: Person, user: &str) -> Person {
        person.id = person.join_server(self, user).await;
        person
    }

    /// Someone new, who joins the guild.
    async fn guest(&self, name: &str, tone: f32) -> Person {
        let mut person = self.person(name, tone).await;
        let invite = self.admin().invite(1, 60, Some(self.guild)).unwrap();
        let registration = auth::Registration {
            username: name.into(),
            password: Password::new(PASSWORD),
            email: None,
            invite: Some(invite),
            date_of_birth: None,
            consent: true,
        };
        let session = person.core.log_in(person.discover(self).await).unwrap();
        person.id = session.register(registration).await.unwrap();
        person.ready(person.id).await;
        person
    }
}

impl Person {
    async fn discover(&self, world: &World) -> turbocord_core::client::Endpoints {
        self.core.discover(&format!("127.0.0.1:{}", world.network.port)).await.unwrap()
    }

    /// Logs in on one more server.
    async fn join_server(&self, world: &World, user: &str) -> InstanceId {
        let session = self.core.log_in(self.discover(world).await).unwrap();
        let step = session.password(user, PASSWORD).await.unwrap();
        let LoginStep::Done(id) = step else { panic!("{step:?}") };
        self.ready(id).await;
        id
    }

    async fn ready(&self, id: InstanceId) {
        self.until("ready", |s| s.instance(id).is_some_and(|i| i.ready && !i.guilds.is_empty())).await;
    }

    fn key(&self, id: Snowflake) -> Key {
        Key::new(self.id, id)
    }

    fn me(&self) -> Snowflake {
        self.core.read(|s| s.instance(self.id).unwrap().me.id)
    }

    async fn until(&self, what: &str, check: impl Fn(&State) -> bool) {
        for _ in 0..3000 {
            if self.core.read(&check) {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("never happened: {what}, {:?}, {:?}", self.call(), self.ended());
    }

    async fn new_voice_channel(&self, guild: Snowflake, name: &str) -> Snowflake {
        let edit = ChannelEdit { name: Some(name.into()), kind: Some(ChannelKind::Voice), ..Default::default() };
        self.core.create_channel(self.key(guild), edit).await.unwrap().id
    }

    async fn join(&self, channel: Key) {
        self.until("the channel", |s| s.channel(channel).is_some()).await;
        self.core.join_call(channel).unwrap();
        self.until("connected", |s| {
            s.call.as_ref().is_some_and(|c| c.channel == channel && c.status == CallStatus::Connected)
        })
        .await;
    }

    fn call(&self) -> Option<Call> {
        self.core.read(|s| s.call.clone())
    }

    /// Waits until exactly these people can be heard.
    async fn with(&self, people: &[Snowflake]) {
        self.until("everybody in the call", |s| {
            s.call.as_ref().is_some_and(|c| {
                c.status == CallStatus::Connected
                    && c.people.len() == people.len()
                    && people.iter().all(|p| c.people.get(p).is_some_and(|p| p.state == PersonState::Ready))
            })
        })
        .await;
    }

    /// Waits for the packets to go that way, with an answer.
    async fn goes_by(&self, route: Route) {
        let expected = Some(route);
        for _ in 0..3000 {
            let connected = self.call().is_some_and(|call| call.status == CallStatus::Connected);
            if connected && self.core.call_measures().network.is_some_and(|network| network.route == expected) {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("never by {route:?}: {:?}, {:?}", self.call(), self.core.call_measures().network);
    }

    /// Of the last sound card opened: a test of the settings may have opened others.
    fn ear(&self) -> Ear {
        self.ears.lock().last().expect("no call yet").clone()
    }

    fn level(&self, tone: f32) -> f32 {
        // Closed, the speakers only remember.
        if self.ear().open().1 { self.ear().level(tone, Duration::from_millis(400)) } else { -100.0 }
    }

    /// Waits for these tones and no other to come out of the speakers.
    async fn hears(&self, tones: &[f32]) {
        let mut levels = [0.0; TONES.len()];
        for _ in 0..200 {
            levels = TONES.map(|tone| self.level(tone));
            let right = |(tone, level): (&f32, &f32)| {
                if tones.contains(tone) { *level > HEARD } else { *level < SILENT }
            };
            if TONES.iter().zip(&levels).all(right) {
                return;
            }
            sleep(Duration::from_millis(100)).await;
        }
        panic!("hears {levels:?}, expected {tones:?}, in {:?}", self.call());
    }

    /// Checks that it stays so for a while. A busy computer may drop a moment of a tone, but never
    /// invents one.
    async fn keeps_hearing(&self, tones: &[f32]) {
        self.hears(tones).await;
        let mut faint = 0;
        for _ in 0..6 {
            sleep(Duration::from_millis(100)).await;
            for tone in TONES {
                let heard = self.level(tone) > HEARD;
                assert!(!heard || tones.contains(&tone), "{tone} Hz at {}", self.level(tone));
                faint += u32::from(!heard && tones.contains(&tone));
            }
        }
        assert!(faint <= 3, "faint {faint} times");
    }

    /// Waits for a tone to be as loud as that, in decibels.
    async fn hears_at(&self, tone: f32, expected: f32) {
        for _ in 0..100 {
            if (self.level(tone) - expected).abs() < 1.5 {
                return;
            }
            sleep(Duration::from_millis(100)).await;
        }
        panic!("{tone} Hz at {}, expected {expected}", self.level(tone));
    }

    fn ended(&self) -> Option<CallEnd> {
        let mut notices = self.notices.lock();
        if let Some(changes) = self.changes.lock().try_recv() {
            notices.extend(changes.notices);
        }
        notices.iter().rev().find_map(|n| if let Notice::CallEnded { why, .. } = n { Some(why.clone()) } else { None })
    }

    async fn ends(&self, expected: CallEnd) {
        self.until("the end of the call", |s| s.call.is_none()).await;
        assert_eq!(self.ended(), Some(expected));
        self.notices.lock().clear();
        self.closes_devices().await;
    }

    async fn closes_devices(&self) {
        for _ in 0..300 {
            if self.ear().open() == (false, false) && self.core.sound_levels().is_none() {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("the devices are still open: {:?}", self.ear().open());
    }

    /// Our own state, as the server shows it.
    fn place(&self) -> Option<VoiceState> {
        let me = self.me();
        self.core.read(|s| s.instance(self.id)?.guilds.values().find_map(|g| g.voice.get(&me).cloned()))
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn everybody_hears_the_others_and_not_themselves() {
    let world = World::start().await;
    let [a, b, c, _] = TONES;
    let (alice, bob, carol) = (world.owner(a).await, world.guest("bob", b).await, world.guest("carol", c).await);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    let before = turbocord_core::clock::now_ms();
    // The list of devices opens none, and asks for no call.
    assert_eq!(alice.core.sound_devices().await.unwrap().inputs.len(), 1);
    assert_eq!(alice.ear().open(), (false, false));

    alice.join(alice.key(lounge)).await;
    assert!(!alice.core.read(|s| s.sound.testing));
    bob.join(bob.key(lounge)).await;
    // The window can be closed.
    bob.core.view(|view| view.visible = false);
    carol.join(carol.key(lounge)).await;
    alice.with(&[bob.me(), carol.me()]).await;
    bob.with(&[alice.me(), carol.me()]).await;
    carol.with(&[alice.me(), bob.me()]).await;
    alice.keeps_hearing(&[b, c]).await;
    bob.keeps_hearing(&[a, c]).await;
    carol.keeps_hearing(&[a, b]).await;

    // What is shown.
    let calls = [&alice, &bob, &carol].map(|p| p.call().unwrap());
    for call in &calls {
        assert_eq!((call.encrypted, call.speaking), (Some(true), true));
        assert_eq!(call.code.as_ref().map(String::len), calls[0].code.as_ref().map(String::len));
        assert!(call.people.values().all(|p| p.speaking), "{:?}", call.people);
        let since = call.since.unwrap();
        assert!((before..=turbocord_core::clock::now_ms()).contains(&since));
    }
    assert!(calls[0].code.is_some() && calls.iter().all(|call| call.code == calls[0].code));
    assert!(matches!(alice.core.read(|s| s.sound.microphone.clone()), DeviceState::Open(_)));
    let measures = alice.core.call_measures();
    assert!(measures.network.unwrap().packets_received > 50 && measures.sound.unwrap().heard > 48_000);
    let there = |s: &State| s.guild(alice.key(world.guild)).unwrap().voice.len();
    alice.until("everybody listed", |s| there(s) == 3).await;

    // Joining where we are changes nothing.
    alice.core.join_call(alice.key(lounge)).unwrap();
    assert_eq!(alice.call().unwrap().since, calls[0].since);

    // Volumes, for one person and not the others.
    let person = alice.key(bob.me());
    alice.core.hear_person(PersonSound { person, volume: 2.0, muted: false, stream: 1.0 });
    alice.hears_at(b, -6.0).await;
    alice.hears_at(c, -12.0).await;
    alice.core.hear_person(PersonSound { person, volume: 9.0, muted: false, stream: 1.0 });
    assert_eq!(alice.core.read(|s| s.settings.voice.heard(person).volume), 4.0);
    alice.core.hear_person(PersonSound { person, volume: 1.0, muted: true, stream: 1.0 });
    alice.keeps_hearing(&[c]).await;
    carol.keeps_hearing(&[a, b]).await;
    alice.core.hear_person(PersonSound { person, volume: 1.0, muted: false, stream: 1.0 });
    assert!(alice.core.read(|s| s.settings.voice.people.is_empty()));
    alice.keeps_hearing(&[b, c]).await;

    // Muted, the microphone is closed, and everybody sees it.
    alice.core.mute_self(true);
    bob.hears(&[c]).await;
    bob.until("alice muted", |s| s.guild(bob.key(world.guild)).unwrap().voice[&alice.me()].self_mute).await;
    assert_eq!(alice.ear().open(), (false, true));
    alice.keeps_hearing(&[b, c]).await;
    // Deafened, so are the speakers. Speaking again means hearing again.
    alice.core.deafen_self(true);
    alice.hears(&[]).await;
    bob.until("alice deafened", |s| s.guild(bob.key(world.guild)).unwrap().voice[&alice.me()].self_deaf).await;
    alice.core.mute_self(false);
    alice.keeps_hearing(&[b, c]).await;
    bob.keeps_hearing(&[a, c]).await;
    let kept = alice.call().unwrap();
    assert_eq!((kept.since, kept.status), (calls[0].since, CallStatus::Connected));

    // Hearing oneself is for oneself.
    alice.core.test_microphone(true);
    alice.hears(&[a, b, c]).await;
    bob.hears(&[c]).await;
    alice.core.test_microphone(false);
    bob.hears(&[a, c]).await;

    // Leaving.
    carol.core.leave_call();
    alice.with(&[bob.me()]).await;
    alice.keeps_hearing(&[b]).await;
    carol.closes_devices().await;
    assert_eq!((carol.call(), carol.ended()), (None, None));
    assert_ne!(alice.call().unwrap().code, calls[0].code);
    bob.core.shutdown().await;
    alice.with(&[]).await;
    alice.until("bob gone from the list too", |s| there(s) == 1).await;
    // The account taken away from the application ends the call too.
    alice.core.disconnect(alice.id);
    alice.closes_devices().await;
    assert_eq!((alice.call(), alice.ended()), (None, None));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_said_is_given_to_be_written() {
    let world = World::start().await;
    let [a, b, c, _] = TONES;
    let (alice, bob, carol) = (world.owner(a).await, world.guest("bob", b).await, world.guest("carol", c).await);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    for person in [&alice, &bob, &carol] {
        person.join(person.key(lounge)).await;
    }
    alice.keeps_hearing(&[b, c]).await;
    // However low we set them: only someone we muted is not written, as their sound does not even come.
    let now = alice.core.read(|s| s.settings.voice.heard(alice.key(bob.me())));
    let volume = PersonSound { volume: 0.0, ..now };
    alice.core.hear_person(volume);
    let start = turbocord_core::clock::now_ms();
    let mut said = alice.core.write_down(Wanted::Some([bob.me()].into()));
    // Much more than what is asked below: a slow computer gives less of it.
    sleep(Duration::from_secs(3)).await;
    bob.ear().hush(true);
    let sentence = tokio::time::timeout(Duration::from_secs(10), said.recv()).await;
    let sentence = sentence.unwrap_or_else(|_| panic!("nothing: {:?}", alice.call())).unwrap();
    assert_eq!(sentence.person, bob.me().0);
    assert!((start..start + 3000).contains(&sentence.from), "{} after {start}", sentence.from);
    assert!(sentence.sound.len() > 12_000, "{}", sentence.sound.len());
    let loud = sentence.sound.iter().fold(0f32, |most, s| most.max(s.abs()));
    assert!(loud > 0.05, "{loud}");

    // Everybody, ourselves included. What was being said when it stops is given too.
    let mut everybody = alice.core.write_down(Wanted::Everybody);
    assert!(said.recv().await.is_none(), "the former one is over");
    sleep(Duration::from_secs(3)).await;
    drop(alice.core.write_down(Wanted::Nobody));
    let mut heard = std::collections::BTreeSet::new();
    while let Some(sentence) = everybody.recv().await {
        heard.insert(Snowflake(sentence.person));
    }
    assert_eq!(heard, [alice.me(), carol.me()].into());
}

#[tokio::test(flavor = "multi_thread")]
async fn holding_a_key_to_talk_and_testing_alone() {
    let world = World::start().await;
    let [a, b, ..] = TONES;
    let (alice, bob) = (world.owner(a).await, world.guest("bob", b).await);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    // Without a call, only for oneself, whether muted or not.
    alice.core.mute_self(true);
    alice.core.test_microphone(true);
    alice.until("the test", |s| s.sound.testing && matches!(s.sound.microphone, DeviceState::Open(_))).await;
    alice.hears(&[a]).await;
    let levels = alice.core.sound_levels().unwrap();
    assert!(levels.microphone.is_none_or(|level| level > HEARD));
    alice.core.test_microphone(false);
    alice.closes_devices().await;
    alice.core.mute_self(false);

    alice.core.update_settings(|settings| {
        settings.voice.sound.activation = turbocord_core::audio::Activation::PushToTalk { release: 100 };
    });
    alice.join(alice.key(lounge)).await;
    bob.join(bob.key(lounge)).await;
    bob.with(&[alice.me()]).await;
    alice.keeps_hearing(&[b]).await;
    bob.keeps_hearing(&[]).await;
    alice.core.push_to_talk(true);
    bob.keeps_hearing(&[a]).await;
    assert!(alice.call().unwrap().speaking);
    alice.core.push_to_talk(false);
    bob.keeps_hearing(&[]).await;
    assert!(!alice.call().unwrap().speaking);
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_moderators_and_permissions() {
    let world = World::start().await;
    let [a, b, c, _] = TONES;
    let (alice, bob, carol) = (world.owner(a).await, world.guest("bob", b).await, world.guest("carol", c).await);
    let guild = alice.key(world.guild);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    let attic = alice.new_voice_channel(world.guild, "Attic").await;
    alice.join(alice.key(lounge)).await;
    bob.join(bob.key(lounge)).await;
    carol.join(carol.key(attic)).await;
    alice.hears(&[b]).await;
    carol.hears(&[]).await;

    // Of one's own will: never in two places.
    let since = bob.call().unwrap().since;
    bob.join(bob.key(attic)).await;
    bob.keeps_hearing(&[c]).await;
    carol.hears(&[b]).await;
    alice.keeps_hearing(&[]).await;
    assert!(bob.call().unwrap().since > since, "another call");
    // Changing one's mind before the answer, more than once.
    bob.core.join_call(bob.key(lounge)).unwrap();
    bob.core.join_call(bob.key(attic)).unwrap();
    bob.core.leave_call();
    bob.core.join_call(bob.key(attic)).unwrap();
    bob.join(bob.key(lounge)).await;
    bob.keeps_hearing(&[a]).await;
    // Said at once, what is shown being still the call that is left.
    let since = bob.call().unwrap().since;
    bob.core.leave_call();
    bob.core.join_call(bob.key(lounge)).unwrap();
    bob.until("another call", |s| s.call.as_ref().is_some_and(|call| call.since > since)).await;
    bob.with(&[alice.me()]).await;
    assert_eq!(bob.ended(), None);

    // By a moderator.
    let edit = |edit: MemberEdit, who: Snowflake| alice.core.edit_member(guild, who, edit, String::new());
    edit(MemberEdit { channel_id: Some(Some(attic)), ..Default::default() }, bob.me()).await.unwrap();
    bob.until("moved", |s| s.call.as_ref().is_some_and(|call| call.channel.id == attic)).await;
    bob.with(&[carol.me()]).await;
    bob.keeps_hearing(&[c]).await;
    carol.keeps_hearing(&[b]).await;
    edit(MemberEdit { mute: Some(true), ..Default::default() }, bob.me()).await.unwrap();
    carol.keeps_hearing(&[]).await;
    assert_eq!(bob.ear().open(), (false, true), "not even captured");
    bob.hears(&[c]).await;
    edit(MemberEdit { mute: Some(false), deaf: Some(true), ..Default::default() }, bob.me()).await.unwrap();
    carol.keeps_hearing(&[b]).await;
    bob.hears(&[]).await;
    edit(MemberEdit { deaf: Some(false), ..Default::default() }, bob.me()).await.unwrap();
    bob.hears(&[c]).await;
    edit(MemberEdit { channel_id: Some(None), ..Default::default() }, bob.me()).await.unwrap();
    bob.ends(CallEnd::Disconnected).await;
    carol.keeps_hearing(&[]).await;

    // A permission removed while talking.
    bob.join(bob.key(attic)).await;
    carol.hears(&[b]).await;
    let everyone = |permissions| RoleEdit { permissions: Some(permissions), ..Default::default() };
    let usual = Permissions::VIEW_CHANNEL | Permissions::CONNECT | Permissions::USE_VAD;
    alice.core.edit_role(guild, world.guild, everyone(usual)).await.unwrap();
    carol.keeps_hearing(&[]).await;
    assert_eq!(bob.ear().open(), (false, true));
    assert!(bob.place().unwrap().suppress);
    alice.core.edit_role(guild, world.guild, everyone(usual | Permissions::SPEAK)).await.unwrap();
    carol.keeps_hearing(&[b]).await;
    alice.core.edit_role(guild, world.guild, everyone(Permissions::VIEW_CHANNEL)).await.unwrap();
    bob.ends(CallEnd::Forbidden).await;
    carol.ends(CallEnd::Forbidden).await;
    assert!(matches!(bob.core.join_call(bob.key(attic)), Err(Error::Call(CallEnd::Forbidden))));
    alice.core.edit_role(guild, world.guild, everyone(usual | Permissions::SPEAK)).await.unwrap();
    bob.until("allowed", |s| s.call_refused(bob.key(attic)).is_none()).await;

    // No place left.
    let edit = ChannelEdit { user_limit: Some(1), ..Default::default() };
    alice.core.edit_channel(alice.key(attic), edit).await.unwrap();
    bob.join(bob.key(attic)).await;
    carol.until("full", |s| s.call_refused(carol.key(attic)) == Some(CallEnd::Full)).await;
    assert!(matches!(carol.core.join_call(carol.key(attic)), Err(Error::Call(CallEnd::Full))));

    // The channel, then the guild, are taken away.
    alice.core.delete_channel(alice.key(attic)).await.unwrap();
    bob.ends(CallEnd::Gone).await;
    bob.join(bob.key(lounge)).await;
    alice.with(&[bob.me()]).await;
    alice.core.kick(guild, bob.me(), String::new()).await.unwrap();
    bob.ends(CallEnd::Gone).await;
    alice.with(&[]).await;
    assert!(matches!(bob.core.join_call(bob.key(lounge)), Err(Error::Call(CallEnd::Gone))));
}

#[tokio::test(flavor = "multi_thread")]
async fn four_people_on_a_poor_network() {
    let world = World::start().await;
    let [a, b, c, d] = TONES;
    let people = [
        world.owner(a).await,
        world.guest("bob", b).await,
        world.guest("carol", c).await,
        world.guest("dave", d).await,
    ];
    let lounge = people[0].new_voice_channel(world.guild, "Lounge").await;
    world.network.disturb(5, 30);
    for person in &people {
        person.join(person.key(lounge)).await;
    }
    for (index, person) in people.iter().enumerate() {
        let others: Vec<_> = (0..4).filter(|i| *i != index).collect();
        person.with(&others.iter().map(|i| people[*i].me()).collect::<Vec<_>>()).await;
        person.hears(&others.iter().map(|i| TONES[*i]).collect::<Vec<_>>()).await;
    }
    sleep(Duration::from_secs(4)).await;
    for person in &people {
        let measures = person.core.call_measures();
        let (network, sound) = (measures.network.unwrap(), measures.sound.unwrap());
        let lost = network.packets_lost as f64 / (network.packets_received + network.packets_lost) as f64;
        // Lost twice: on the way there, and on the way back.
        assert!((0.05..0.16).contains(&lost), "{lost}");
        // Those that came before their key, when someone arrived.
        assert!(network.unreadable < 20, "{}", network.unreadable);
        let invented = sound.invented as f64 / sound.heard as f64;
        // Opus says nothing again for a steady tone: each loss is filled. Twice as much if this
        // computer itself was late.
        let most = if sound.missed > 0 { 0.6 } else { 0.3 };
        assert!(invented < most, "{invented}, late {} times", sound.missed);
        person
            .until("everybody shown as speaking", |s| {
                s.call.as_ref().unwrap().people.values().all(|p| p.speaking && p.state == PersonState::Ready)
            })
            .await;
    }
}

/// A network that only knows the web, for one of the two and from the start.
#[tokio::test(flavor = "multi_thread")]
async fn without_udp_the_sound_goes_through_the_web() {
    let world = World::start().await;
    let [a, b, c, _] = TONES;
    let (alice, bob) = (world.owner(a).await, world.guest("bob", b).await);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    alice.join(alice.key(lounge)).await;
    alice.goes_by(Route::Udp).await;
    world.network.block_packets(true);
    let start = Instant::now();
    bob.join(bob.key(lounge)).await;
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
    bob.goes_by(Route::Tunnel).await;
    // Hers was open: it takes a few seconds to see that it does not hold any more.
    alice.goes_by(Route::Tunnel).await;
    for (person, other, tone) in [(&alice, &bob, b), (&bob, &alice, a)] {
        person.with(&[other.me()]).await;
        person.keeps_hearing(&[tone]).await;
        assert_eq!(person.call().unwrap().encrypted, Some(true));
    }
    // The same rights: silenced by a moderator, by oneself, then moved.
    let edit = |edit: MemberEdit| alice.core.edit_member(alice.key(world.guild), bob.me(), edit, String::new());
    edit(MemberEdit { mute: Some(true), ..Default::default() }).await.unwrap();
    alice.keeps_hearing(&[]).await;
    edit(MemberEdit { mute: Some(false), ..Default::default() }).await.unwrap();
    alice.keeps_hearing(&[b]).await;
    let attic = alice.new_voice_channel(world.guild, "Attic").await;
    edit(MemberEdit { channel_id: Some(Some(attic)), ..Default::default() }).await.unwrap();
    bob.until("moved", |s| s.call.as_ref().is_some_and(|call| call.channel.id == attic)).await;
    alice.keeps_hearing(&[]).await;
    let carol = world.guest("carol", c).await;
    carol.join(carol.key(attic)).await;
    bob.with(&[carol.me()]).await;
    bob.keeps_hearing(&[c]).await;
    carol.keeps_hearing(&[b]).await;
    bob.goes_by(Route::Tunnel).await;
    bob.core.leave_call();
    carol.with(&[]).await;
}

/// UDP stops in the middle of a call, then the web too for a while, then everything passes again.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_goes_on_when_udp_stops() {
    let world = World::start().await;
    let [a, b, ..] = TONES;
    let (alice, bob) = (world.owner(a).await, world.guest("bob", b).await);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    alice.join(alice.key(lounge)).await;
    bob.join(bob.key(lounge)).await;
    // Muted, she sends nothing that would tell where she is.
    alice.core.mute_self(true);
    alice.keeps_hearing(&[b]).await;
    let (since, code) = (alice.call().unwrap().since, alice.call().unwrap().code);

    world.network.block_packets(true);
    let start = Instant::now();
    alice.goes_by(Route::Tunnel).await;
    bob.goes_by(Route::Tunnel).await;
    alice.hears(&[b]).await;
    // Seen in five seconds at most.
    assert!(start.elapsed() < Duration::from_secs(12), "{:?}", start.elapsed());
    alice.keeps_hearing(&[b]).await;
    alice.core.mute_self(false);
    bob.keeps_hearing(&[a]).await;
    let call = alice.call().unwrap();
    assert_eq!((call.since, call.code), (since, code), "the same call, the same connection");

    // The tunnel itself is cut.
    world.network.cut(true);
    alice.until("cut", |s| s.call.as_ref().is_some_and(|c| c.status == CallStatus::Reconnecting)).await;
    sleep(Duration::from_secs(1)).await;
    world.network.cut(false);
    alice.goes_by(Route::Tunnel).await;
    for (person, other, tone) in [(&alice, &bob, b), (&bob, &alice, a)] {
        person.with(&[other.me()]).await;
        person.keeps_hearing(&[tone]).await;
    }

    // Another network, as the computer notices when it wakes up. The sound does not stop.
    world.network.block_packets(false);
    alice.core.network_changed();
    alice.goes_by(Route::Udp).await;
    alice.keeps_hearing(&[b]).await;
    bob.keeps_hearing(&[a]).await;
    assert_eq!((alice.call().unwrap().since, alice.ended(), bob.ended()), (since, None, None));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_network_then_a_restarted_server() {
    let mut world = World::start().await;
    let [a, b, ..] = TONES;
    let (alice, bob) = (world.owner(a).await, world.guest("bob", b).await);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    alice.join(alice.key(lounge)).await;
    bob.join(bob.key(lounge)).await;
    alice.keeps_hearing(&[b]).await;
    bob.keeps_hearing(&[a]).await;
    let since = alice.call().unwrap().since;

    world.network.cut(true);
    alice.until("cut", |s| s.call.as_ref().is_some_and(|c| c.status == CallStatus::Reconnecting)).await;
    bob.hears(&[]).await;
    // Changed twice while nobody can be told: there is nothing to tell afterwards.
    bob.core.mute_self(true);
    sleep(Duration::from_millis(100)).await;
    bob.core.mute_self(false);
    let forwarded = world.network.forwarded();
    sleep(Duration::from_secs(2)).await;
    assert_eq!(world.network.forwarded(), forwarded);
    world.network.cut(false);
    for (person, other, tone) in [(&alice, &bob, b), (&bob, &alice, a)] {
        person.with(&[other.me()]).await;
        person.keeps_hearing(&[tone]).await;
        assert_eq!(person.ended(), None);
        person
            .until("both shown as speaking", |s| {
                let call = s.call.as_ref().unwrap();
                call.speaking && call.people.values().all(|p| p.speaking)
            })
            .await;
    }
    assert_eq!(alice.call().unwrap().since, since, "the same call");

    // A restart ends the sessions, those of the main gateway included.
    world.stop().await;
    alice.until("offline", |s| s.instance(alice.id).unwrap().connection != Connection::Online).await;
    sleep(Duration::from_secs(1)).await;
    assert_eq!(alice.call().unwrap().status, CallStatus::Reconnecting);
    world.run();
    for (person, other, tone) in [(&alice, &bob, b), (&bob, &alice, a)] {
        person.with(&[other.me()]).await;
        person.keeps_hearing(&[tone]).await;
        assert_eq!(person.ended(), None);
    }
    assert_eq!(alice.call().unwrap().since, since);
    let there = |s: &State| s.guild(alice.key(world.guild)).unwrap().voice.len();
    alice.until("both shown", |s| there(s) == 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_device_takes_the_call_over() {
    let world = World::start().await;
    let [a, b, c, _] = TONES;
    let (desk, bob) = (world.owner(a).await, world.guest("bob", b).await);
    let laptop = world.log_in(world.person("laptop", c).await, "alice").await;
    let lounge = desk.new_voice_channel(world.guild, "Lounge").await;
    desk.join(desk.key(lounge)).await;
    bob.join(bob.key(lounge)).await;
    bob.hears(&[a]).await;
    laptop.join(laptop.key(lounge)).await;
    desk.ends(CallEnd::Elsewhere).await;
    laptop.keeps_hearing(&[b]).await;
    bob.keeps_hearing(&[c]).await;
    // Nor does it matter which guild the other device goes to.
    let elsewhere = desk.core.create_guild(desk.id, "Elsewhere".into(), None).await.unwrap().id;
    let cellar = desk.new_voice_channel(elsewhere, "Cellar").await;
    desk.join(desk.key(cellar)).await;
    laptop.ends(CallEnd::Elsewhere).await;
    laptop.join(laptop.key(lounge)).await;
    desk.ends(CallEnd::Elsewhere).await;
    bob.keeps_hearing(&[c]).await;
    // The former device has no say in it any more.
    desk.core.leave_call();
    desk.core.mute_self(true);
    bob.keeps_hearing(&[c]).await;
}

/// Two servers with the same identifiers for everything: one is a copy of the other.
#[tokio::test(flavor = "multi_thread")]
async fn two_servers_with_the_same_numbers() {
    let mut first = World::start().await;
    let [a, b, c, _] = TONES;
    let alice = first.owner(a).await;
    let lounge = alice.new_voice_channel(first.guild, "Lounge").await;
    drop(first.guest("bob", b).await);
    first.stop().await;
    let mut second = World::open(tempfile::tempdir().unwrap(), false).await;
    copy(&first.config.data_dir, &second.config.data_dir);
    second.guild = first.guild;
    first.run();
    second.run();

    // Bob is there twice, once on each, and not with the same voice.
    let bob = first.log_in(first.person("bob-1", b).await, "bob").await;
    let twin = second.log_in(second.person("bob-2", c).await, "bob").await;
    assert_eq!(bob.me(), twin.me());
    bob.join(bob.key(lounge)).await;
    twin.join(twin.key(lounge)).await;

    alice.until("back", |s| s.instance(alice.id).unwrap().connection == Connection::Online).await;
    let other = alice.join_server(&second, "alice").await;
    assert_ne!(other, alice.id);
    let (here, there) = (alice.key(lounge), Key::new(other, lounge));
    alice.core.hear_person(PersonSound { person: here.with(bob.me()), volume: 0.5, muted: false, stream: 1.0 });
    alice.join(here).await;
    alice.with(&[bob.me()]).await;
    alice.hears_at(b, -18.0).await;
    bob.keeps_hearing(&[a]).await;
    twin.keeps_hearing(&[]).await;

    // Joining there leaves here, and the volume chosen here stays here.
    alice.join(there).await;
    alice.keeps_hearing(&[c]).await;
    alice.hears_at(c, -12.0).await;
    twin.keeps_hearing(&[a]).await;
    bob.keeps_hearing(&[]).await;
    let voices = |s: &State, instance| s.guild(Key::new(instance, first.guild)).unwrap().voice.len();
    alice.until("shown there and not here", |s| (voices(s, alice.id), voices(s, other)) == (1, 2)).await;

    // Losing the first server is nothing to a call on the second one.
    first.stop().await;
    alice.keeps_hearing(&[c]).await;
    alice.core.disconnect(alice.id);
    alice.keeps_hearing(&[c]).await;
    assert_eq!(alice.call().unwrap().channel, there);
    alice.core.remove_instance(other).await.unwrap();
    alice.closes_devices().await;
    assert_eq!(alice.call(), None);
}

/// Nobody who was silenced has their microphone opened again because the server went away: what it
/// decided is not known for a moment, and that is no permission.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_is_silenced_stays_so_while_the_server_is_away() {
    let mut world = World::start().await;
    let [a, b, ..] = TONES;
    let (alice, bob) = (world.owner(a).await, world.guest("bob", b).await);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    alice.join(alice.key(lounge)).await;
    bob.join(bob.key(lounge)).await;
    alice.hears(&[b]).await;
    let edit = MemberEdit { mute: Some(true), ..Default::default() };
    alice.core.edit_member(alice.key(world.guild), bob.me(), edit, String::new()).await.unwrap();
    for _ in 0..300 {
        if bob.ear().open() == (false, true) {
            break;
        }
        sleep(Duration::from_millis(10)).await;
    }
    let (ear, over) = (bob.ear(), Arc::new(AtomicBool::new(false)));
    let watch = std::thread::spawn({
        let (ear, over) = (ear.clone(), over.clone());
        move || {
            let mut opened = 0;
            while !over.load(Relaxed) {
                opened += u32::from(ear.open().0);
                std::thread::sleep(Duration::from_millis(1));
            }
            opened
        }
    });
    world.stop().await;
    sleep(Duration::from_secs(1)).await;
    world.run();
    bob.until("back", |s| s.call.as_ref().is_some_and(|c| c.status == CallStatus::Connected)).await;
    bob.with(&[alice.me()]).await;
    bob.hears(&[a]).await;
    over.store(true, Relaxed);
    assert_eq!(watch.join().unwrap(), 0, "times the microphone was seen open");
    // Allowed again, it opens.
    let edit = MemberEdit { mute: Some(false), ..Default::default() };
    alice.core.edit_member(alice.key(world.guild), bob.me(), edit, String::new()).await.unwrap();
    alice.hears(&[b]).await;
}

/// Everything at once, always in the same order: joining, leaving, moving, being moved, muting. In
/// the end those who joined last are together, and nobody else's microphone is open. More orders
/// with `SEEDS=20`.
#[tokio::test(flavor = "multi_thread")]
async fn haste_leaves_nobody_behind() {
    for seed in 1..=std::env::var("SEEDS").map_or(1, |seeds| seeds.parse().unwrap()) {
        let world = World::start().await;
        let [a, b, c, _] = TONES;
        let people = [world.owner(a).await, world.guest("bob", b).await, world.guest("carol", c).await];
        let guild = people[0].key(world.guild);
        let rooms = [
            people[0].new_voice_channel(world.guild, "Lounge").await,
            people[0].new_voice_channel(world.guild, "Attic").await,
        ];
        for person in &people {
            person.until("the channels", |s| rooms.iter().all(|r| s.channel(person.key(*r)).is_some())).await;
        }
        let mut state = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(seed);
        let mut dice = move |sides: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 16) % sides
        };
        // Each join counts for the limit of the server, 20 a minute, moves included.
        let mut joins = [0; 3];
        for _ in 0..90 {
            let who = dice(3) as usize;
            let (person, room) = (&people[who], rooms[dice(2) as usize]);
            match dice(8) {
                0..=2 if joins[who] < 12 => {
                    joins[who] += 1;
                    let _ = person.core.join_call(person.key(room));
                }
                3 => person.core.leave_call(),
                4 => person.core.mute_self(dice(2) == 0),
                5 if joins[who] < 12 => {
                    joins[who] += 1;
                    let edit = MemberEdit { channel_id: Some(Some(room)), ..Default::default() };
                    let _ = people[0].core.edit_member(guild, person.me(), edit, String::new()).await;
                }
                6 => {
                    let edit = MemberEdit { channel_id: Some(None), ..Default::default() };
                    let _ = people[0].core.edit_member(guild, person.me(), edit, String::new()).await;
                }
                _ => sleep(Duration::from_millis([1, 5, 30, 150][dice(4) as usize])).await,
            }
        }
        for person in &people {
            person.core.mute_self(false);
        }
        for person in &people[..2] {
            person.core.join_call(person.key(rooms[0])).unwrap();
        }
        people[2].core.leave_call();
        people[0].with(&[people[1].me()]).await;
        people[1].with(&[people[0].me()]).await;
        people[0].hears(&[b]).await;
        people[1].hears(&[a]).await;
        people[2].until("no call", |s| s.call.is_none()).await;
        if !people[2].ears.lock().is_empty() {
            people[2].closes_devices().await;
        }
        let there = |s: &State| s.guild(guild).unwrap().voice.len();
        people[0].until("two people shown", |s| there(s) == 2).await;
    }
}

/// Muting, the key to talk, the test, moderators, a microphone pulled out, moving: whatever the order,
/// the microphone is open when the window says so and never otherwise, and what leaves is what
/// should. More orders with `SEEDS=20`.
#[tokio::test(flavor = "multi_thread")]
async fn a_microphone_is_only_open_when_it_says_so() {
    use turbocord_core::audio::Activation;
    for seed in 1..=std::env::var("SEEDS").map_or(1, |seeds| seeds.parse().unwrap()) {
        let world = World::start().await;
        let [a, b, ..] = TONES;
        let (alice, bob) = (world.owner(a).await, world.guest("bob", b).await);
        let guild = alice.key(world.guild);
        let rooms =
            [alice.new_voice_channel(world.guild, "Lounge").await, alice.new_voice_channel(world.guild, "Attic").await];
        alice.join(alice.key(rooms[0])).await;
        bob.join(bob.key(rooms[0])).await;
        let mut state = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(seed);
        let mut dice = move |sides: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 16) % sides
        };
        let by_key = Activation::PushToTalk { release: 100 };
        let mut said = Vec::new();
        // The limit of the server is 20 a minute.
        let (mut held, mut joins) = (false, 0);
        for round in 0..15 {
            for _ in 0..=dice(4) {
                let what = dice(9);
                said.push((round, what));
                match what {
                    0 if joins < 14 => {
                        joins += 1;
                        let _ = bob.core.join_call(bob.key(rooms[dice(2) as usize]));
                    }
                    1 if joins < 14 => {
                        joins += 1;
                        let edit = MemberEdit { channel_id: Some(Some(rooms[dice(2) as usize])), ..Default::default() };
                        let _ = alice.core.edit_member(guild, bob.me(), edit, String::new()).await;
                    }
                    2 => bob.core.mute_self(dice(2) == 0),
                    3 => bob.core.deafen_self(dice(3) == 0),
                    4 => {
                        let edit = MemberEdit { mute: Some(dice(2) == 0), ..Default::default() };
                        let _ = alice.core.edit_member(guild, bob.me(), edit, String::new()).await;
                    }
                    5 => {
                        held = !held;
                        bob.core.push_to_talk(held);
                    }
                    6 => {
                        let activation = if dice(3) == 0 { Synthetic::settings().activation } else { by_key };
                        bob.core.update_settings(|s| s.voice.sound.activation = activation);
                    }
                    7 => bob.core.test_microphone(dice(2) == 0),
                    8 if !bob.ears.lock().is_empty() => {
                        bob.ear().unplug(true);
                        sleep(Duration::from_millis(dice(200))).await;
                        bob.ear().unplug(false);
                    }
                    _ => {}
                }
                sleep(Duration::from_millis([0, 3, 40, 200][dice(4) as usize])).await;
            }
            // Whether it is open, and whether alice hears it. Asked again: the server may still answer.
            let expected = || {
                let mute = bob.place().is_some_and(|place| place.mute);
                bob.core.read(|s| {
                    let call = s.call.as_ref();
                    let silent = s.saved.muted || s.saved.deafened || mute;
                    let open = s.sound.testing || (call.is_some() && !silent);
                    let talks = held || !matches!(s.settings.voice.sound.activation, Activation::PushToTalk { .. });
                    let there = call.is_some_and(|c| c.channel == bob.key(rooms[0]));
                    (open, there && !silent && !s.sound.testing && talks)
                })
            };
            let found = || (bob.ear().open().0, alice.level(b) > HEARD);
            let mut right = 0;
            for _ in 0..200 {
                right = if found() == expected() { right + 1 } else { 0 };
                if right == 5 {
                    break;
                }
                sleep(Duration::from_millis(100)).await;
            }
            let (found, expected) = (found(), expected());
            assert!(right == 5, "seed {seed}, {said:?}: {found:?} instead of {expected:?}, {:?}", bob.call());
        }
    }
}

/// The settings ask for the devices every few seconds: a sound system that hangs costs one thread.
#[tokio::test(flavor = "multi_thread")]
async fn a_sound_system_that_hangs_is_asked_once() {
    use turbocord_core::audio::{Backend, DeviceId, Devices, Input, OpenDevice, Output};
    type Answer<T> = Result<T, turbocord_core::audio::Error>;
    struct Stuck(Arc<Mutex<()>>);
    impl Backend for Stuck {
        fn devices(&mut self) -> Answer<Devices> {
            drop(self.0.lock());
            Ok(Devices::default())
        }
        fn open_input(&mut self, _: Option<&DeviceId>, _: Box<dyn Input>) -> Answer<Box<dyn OpenDevice>> {
            unreachable!()
        }
        fn open_output(&mut self, _: Option<&DeviceId>, _: Box<dyn Output>) -> Answer<Box<dyn OpenDevice>> {
            unreachable!()
        }
    }
    let (dir, stuck, asked) = (tempfile::tempdir().unwrap(), Arc::new(Mutex::new(())), Arc::new(Mutex::new(0)));
    let mut config = CoreConfig::new(dir.path(), "en-US");
    config.runtime = Some(tokio::runtime::Handle::current());
    config.secrets = Arc::new(MemoryStore::default());
    let given = (stuck.clone(), asked.clone());
    config.backends = Arc::new(move || {
        *given.1.lock() += 1;
        Box::new(Stuck(given.0.clone()))
    });
    let (core, _changes) = Core::start(config, Arc::new(NoHooks)).await.unwrap();
    let (hold, held) = std::sync::mpsc::channel::<()>();
    let (locked, ready) = oneshot::channel();
    let holding = std::thread::spawn(move || {
        let _stuck = stuck.lock();
        locked.send(()).unwrap();
        let _ = held.recv();
    });
    ready.await.unwrap();
    let ask = || core.sound_devices();
    let (one, two, three) = tokio::join!(ask(), ask(), ask());
    assert!(one.is_err() && two.is_err() && three.is_err());
    assert_eq!(*asked.lock(), 1, "threads left behind");
    drop(hold);
    holding.join().unwrap();
    core.sound_devices().await.unwrap();
}

/// Our application in a call with another one, to be run by hand: it joins `CALL_CHANNEL` of
/// `CALL_SERVER` as `CALL_USER`, sends the first tone, or number `CALL_TONE`, and says which ones it
/// hears until it is alone again, or for `CALL_SECONDS`. Also by which way the packets go: see
/// `scripts/try-network.py`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a server and someone in the channel"]
async fn another_implementation() {
    let given = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let world = World::open(tempfile::tempdir().unwrap(), false).await;
    let number = |name: &str| std::env::var(name).ok().map(|value| value.parse::<usize>().unwrap());
    let mut person = world.person("by-hand", TONES[number("CALL_TONE").unwrap_or(0)]).await;
    let endpoints = person.core.discover(&given("CALL_SERVER")).await.unwrap();
    let step = person.core.log_in(endpoints).unwrap().password(&given("CALL_USER"), &given("CALL_PASSWORD")).await;
    let LoginStep::Done(id) = step.unwrap() else { panic!("a second factor") };
    person.id = id;
    person.ready(id).await;
    let asked = Instant::now();
    person.join(person.key(Snowflake(given("CALL_CHANNEL").parse().unwrap()))).await;
    println!("\nat 0.0 s: connected in {:.1} s", asked.elapsed().as_secs_f32());
    let (mut told, mut code, mut met, mut alone) = (Vec::new(), None, false, 0);
    let (start, mut route, mut second) = (Instant::now(), None, 0);
    let until = number("CALL_SECONDS").map(|seconds| Duration::from_secs(seconds as u64));
    while until.map_or(alone < 3, |until| start.elapsed() < until) {
        sleep(Duration::from_millis(50)).await;
        let call = person.call().expect("still in the call");
        met |= !call.people.is_empty();
        alone = if call.people.is_empty() && met { alone + 1 } else { 0 };
        if call.code != code {
            code = call.code;
            println!("code {}", code.as_deref().unwrap_or("none"));
        }
        let heard: Vec<_> = TONES.into_iter().filter(|tone| person.level(*tone) > HEARD).collect();
        sleep(Duration::from_millis(500)).await;
        // Twice in a row: a tone that starts or ends spreads over the others.
        if heard != told && heard == TONES.into_iter().filter(|tone| person.level(*tone) > HEARD).collect::<Vec<_>>() {
            told = heard;
            println!("\nhears {}", told.iter().map(ToString::to_string).collect::<Vec<_>>().join(" "));
        }
        let measures = person.core.call_measures();
        let (network, sound) = (measures.network.unwrap_or_default(), measures.sound.unwrap_or_default());
        if network.route != route || start.elapsed().as_secs() / 5 != second {
            (route, second) = (network.route, start.elapsed().as_secs() / 5);
            let ms = |time: Option<Duration>| time.map_or(-1.0, |time| time.as_secs_f64() * 1000.0);
            println!(
                "at {:.1} s: {route:?}, answer {:.0} ms, jitter {:.0} ms, held {} ms, received {}, lost {}, invented {:.1} %, {:?}",
                start.elapsed().as_secs_f32(),
                ms(network.latency),
                ms(network.jitter),
                sound.delay,
                network.packets_received,
                network.packets_lost,
                sound.invented as f64 * 100.0 / sound.heard.max(1) as f64,
                person.call().map(|call| call.status),
            );
        }
    }
    let unreadable = person.core.call_measures().network.unwrap().unreadable;
    assert!(unreadable < 50, "{unreadable}");
}
