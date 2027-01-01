//! Voice messages and the status of channels on our server, then the soundboard and stages through what
//! pretends to be Discord in front of it.

use super::{pretend::Pretend, *};
use serde_json::json;
use turbocord_core::{
    Location,
    audio::{Clip, RecordState},
    state::{NoSoundboard, Part},
};
use turbocord_model::MessageFlags;

/// Of the sounds of [`Pretend`].
const SOUND: f32 = 440.0;

impl Person {
    /// Of the call, whatever was recorded since.
    fn first_ear(&self) -> Ear {
        self.ears.lock()[0].clone()
    }

    async fn sees_open_recorders(&self, count: usize) {
        for _ in 0..300 {
            if self.ears.lock()[1..].iter().filter(|ear| ear.open().0).count() == count {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("not {count} microphones besides that of the call");
    }

    async fn records(&self, length: Duration) -> turbocord_core::audio::Recorded {
        let recorder = self.core.record().unwrap();
        for _ in 0..1000 {
            let progress = recorder.progress(0);
            assert!(!matches!(progress.state, RecordState::Failed(_)), "{progress:?}");
            if progress.duration >= length {
                return recorder.finish().unwrap();
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("nothing was recorded");
    }
}

/// How loud a tone was at its strongest, in decibels, in tenths of a second of what was played since
/// a moment. A sound is short, and a busy computer may look too late.
fn strongest(ear: &Ear, tone: f32, since: Duration) -> f32 {
    let played = ear.played(ear.time() - since);
    let parts = played.as_chunks::<4800>().0.iter().map(|part| {
        let turn = tone * std::f32::consts::TAU / 48_000.0;
        let (sine, cosine) = part.iter().enumerate().fold((0.0, 0.0), |(sine, cosine), (at, sample)| {
            (sine + sample * (at as f32 * turn).sin(), cosine + sample * (at as f32 * turn).cos())
        });
        2.0 * f32::hypot(sine, cosine) / part.len() as f32
    });
    20.0 * parts.fold(1e-5, f32::max).log10()
}

/// Plays something, and tells how loud it was for each person.
async fn heard<const N: usize>(people: [&Person; N], play: impl Future<Output = ()>) -> [bool; N] {
    let since = people.map(|person| person.ear().time());
    play.await;
    sleep(Duration::from_millis(2500)).await;
    let mut all = [false; N];
    for (i, person) in people.iter().enumerate() {
        let level = strongest(&person.ear(), SOUND, since[i]);
        assert!(!(-45.0..-20.0).contains(&level), "neither heard nor silent: {level}");
        all[i] = level > HEARD;
    }
    all
}

#[tokio::test(flavor = "multi_thread")]
async fn a_voice_message_is_recorded_without_disturbing_the_call() {
    let world = World::start().await;
    let [_, b, c, _] = TONES;
    let (alice, bob) = (world.owner(b).await, world.guest("bob", c).await);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    alice.join(alice.key(lounge)).await;
    bob.join(bob.key(lounge)).await;
    bob.keeps_hearing(&[b]).await;

    let general = alice.core.read(|s| {
        let guild = s.guild(alice.key(world.guild)).unwrap();
        guild.channels.values().find(|c| c.kind == ChannelKind::Text).unwrap().id
    });
    bob.core.go(Location::Channel(bob.key(general)));
    let (recording, hers) = (alice.records(Duration::from_millis(900)), [b]);
    let (recorded, ()) = tokio::join!(recording, bob.keeps_hearing(&hers));
    alice.sees_open_recorders(0).await;
    alice.core.send_voice(alice.key(general), recorded.clone(), None).await.unwrap();
    bob.until("the message", |s| {
        s.messages(bob.key(general)).is_some_and(|w| w.iter().any(|i| !i.message.attachments.is_empty()))
    })
    .await;
    let message = bob.core.read(|s| {
        let window = s.messages(bob.key(general)).unwrap();
        window.iter().find(|i| !i.message.attachments.is_empty()).unwrap().message.clone()
    });
    assert!(message.flags.contains(MessageFlags::IS_VOICE_MESSAGE) && message.content.is_empty());
    let file = &message.attachments[0];
    assert_eq!(file.duration_secs, Some(recorded.duration.as_secs_f64()));
    assert_eq!(file.content_type.as_deref(), Some("audio/ogg"));
    assert!(file.waveform.as_ref().is_some_and(|shape| !shape.is_empty()));
    let received = reqwest::get(&file.url).await.unwrap().bytes().await.unwrap();
    assert_eq!(Clip::read(&received, Duration::MAX).unwrap().duration(), recorded.duration);

    // Muted, the microphone of the call stays closed while another one records.
    alice.core.mute_self(true);
    bob.keeps_hearing(&[]).await;
    let recording = alice.records(Duration::from_millis(900));
    let (_, ()) = tokio::join!(recording, bob.keeps_hearing(&[]));
    assert!(!alice.first_ear().open().0);

    // And listening to it goes through the speakers of the call, which goes on.
    let clip = Clip::read(&recorded.file, Duration::MAX).unwrap();
    let track = turbocord_core::audio::Track::new(clip);
    alice.core.listen(Some(track.clone()));
    for _ in 0..500 {
        if track.is_over() {
            break;
        }
        sleep(Duration::from_millis(10)).await;
    }
    assert!(track.is_over() && track.problem().is_none());
    assert!(alice.first_ear().level(b, Duration::from_millis(900)) > HEARD - 6.0);
    assert!(alice.first_ear().open().1, "the call goes on");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_call_the_speakers_only_open_to_listen() {
    let world = World::start().await;
    let alice = world.owner(620.0).await;
    let recorded = alice.records(Duration::from_millis(600)).await;
    let track = turbocord_core::audio::Track::new(Clip::read(&recorded.file, Duration::MAX).unwrap());
    alice.core.listen(Some(track.clone()));
    alice.until("its end", |_| track.is_over()).await;
    assert!(alice.ear().level(620.0, Duration::from_millis(400)) > HEARD);
    assert!(!alice.ear().open().0, "the microphone stayed closed");
    alice.closes_devices().await;
    // Given up before it began: nothing stays open either.
    let track = turbocord_core::audio::Track::new(track.clip().clone());
    alice.core.listen(Some(track.clone()));
    alice.core.listen(None);
    alice.until("its end", |_| track.is_over()).await;
    alice.closes_devices().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_status_is_seen_by_everybody_until_the_last_one_leaves() {
    let world = World::start().await;
    let (alice, bob) = (world.owner(TONES[0]).await, world.guest("bob", TONES[1]).await);
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    let (hers, his) = (alice.key(lounge), bob.key(lounge));
    bob.until("the channel", |s| s.channel(his).is_some()).await;
    assert!(!bob.core.read(|s| s.may_set_status(his)));
    bob.join(his).await;
    bob.until("his place", |s| s.may_set_status(his)).await;
    bob.core.set_voice_status(his, Some(" Chess ".into())).await.unwrap();
    alice.until("the status", |s| s.voice_status(hers) == Some("Chess")).await;
    // Who arrives later is told with the channel.
    let carol = world.guest("carol", TONES[2]).await;
    assert_eq!(carol.core.read(|s| s.voice_status(carol.key(lounge)).map(str::to_owned)).as_deref(), Some("Chess"));
    // The owner looks after the channel, from outside.
    alice.core.set_voice_status(hers, Some("Go".into())).await.unwrap();
    bob.until("another one", |s| s.voice_status(his) == Some("Go")).await;
    bob.core.leave_call();
    alice.until("none", |s| s.voice_status(hers).is_none()).await;
}

/// The owner and a guest, on the other side of what pretends to be Discord.
async fn pair(world: &World, pretend: &Pretend) -> (Person, Person) {
    let address = format!("127.0.0.1:{}", pretend.port);
    let mut alice = world.person("alice", TONES[1]).await;
    let session = alice.core.log_in(alice.core.discover(&address).await.unwrap()).unwrap();
    let LoginStep::Done(id) = session.password("alice", PASSWORD).await.unwrap() else { panic!() };
    alice.ready(id).await;
    alice.id = id;
    let mut bob = world.person("bob", TONES[2]).await;
    let invite = world.admin().invite(1, 60, Some(world.guild)).unwrap();
    let registration = auth::Registration {
        username: "bob".into(),
        password: Password::new(PASSWORD),
        email: None,
        invite: Some(invite),
        date_of_birth: None,
        consent: true,
    };
    let session = bob.core.log_in(bob.core.discover(&address).await.unwrap()).unwrap();
    bob.id = session.register(registration).await.unwrap();
    bob.ready(bob.id).await;
    (alice, bob)
}

#[tokio::test(flavor = "multi_thread")]
async fn sounds_are_heard_by_the_whole_call() {
    let world = World::start().await;
    let pretend = Pretend::start(world.network.port, 0).await;
    let guild = world.guild.to_string();
    pretend.sounds(&guild, json!([{ "sound_id": "500", "name": "Horn", "volume": 1.0 }]));
    let (alice, bob) = pair(&world, &pretend).await;
    let lounge = alice.new_voice_channel(world.guild, "Lounge").await;
    alice.join(alice.key(lounge)).await;
    bob.join(bob.key(lounge)).await;
    alice.hears(&[TONES[2]]).await;
    // Nobody asked yet: nothing says that there is a soundboard.
    assert_eq!(alice.core.read(|s| s.soundboard_refused()), Some(NoSoundboard::Absent));
    for person in [&alice, &bob] {
        person.core.load_sounds(person.id);
        person.core.load_sounds(person.id);
        person.until("the sounds", |s| s.sound(person.key(Snowflake(500))).is_some()).await;
        // The tone of the file is fainter than that of a microphone.
        person.core.update_settings(|s| s.voice.soundboard = 2.0);
    }
    assert_eq!(pretend.seen("GET /soundboard-default-sounds"), 2, "once each");
    assert_eq!(alice.core.read(|s| s.soundboard_refused()), None);

    let play = |id| {
        let (core, sound) = (alice.core.clone(), alice.key(Snowflake(id)));
        async move { core.play_sound(sound).await.unwrap() }
    };
    assert_eq!(heard([&alice, &bob], play(500)).await, [true, true]);
    assert_eq!(pretend.seen(&format!("POST /channels/{lounge}/send-soundboard-sound")), 1);
    tokio::join!(alice.keeps_hearing(&[TONES[2]]), bob.keeps_hearing(&[TONES[1]]));

    // Everybody decides for themselves: no sound, or none of someone.
    bob.core.update_settings(|s| s.voice.soundboard = 0.0);
    assert_eq!(heard([&alice, &bob], play(1)).await, [true, false]);
    bob.core.update_settings(|s| s.voice.soundboard = 2.0);
    let person = bob.key(alice.me());
    bob.core.hear_person(PersonSound { person, volume: 1.0, muted: true, stream: 1.0 });
    assert_eq!(heard([&alice, &bob], play(1)).await, [true, false]);
    bob.core.hear_person(PersonSound { person, volume: 1.0, muted: false, stream: 1.0 });

    // For oneself alone, as loud as the file.
    let preview = async { _ = alice.core.preview_sound(alice.key(Snowflake(1))).await.unwrap() };
    let since = alice.ear().time();
    assert_eq!(heard([&bob], preview).await, [false]);
    assert!(strongest(&alice.ear(), SOUND, since) > HEARD - 6.0);
    alice.core.deafen_self(true);
    assert_eq!(alice.core.read(|s| s.soundboard_refused()), Some(NoSoundboard::Deafened));
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_speaks_on_a_stage_without_wanting_it() {
    let world = World::start().await;
    let owner = world.owner(TONES[0]).await;
    let hall = owner.new_voice_channel(world.guild, "Town hall").await;
    owner.core.shutdown().await;
    drop(owner);
    let pretend = Pretend::start(world.network.port, 0).await;
    pretend.stage(&hall.to_string());
    let (alice, bob) = pair(&world, &pretend).await;
    let (hers, his) = (alice.key(hall), bob.key(hall));
    let (her_tone, his_tone) = (TONES[1], TONES[2]);
    assert_eq!(bob.core.read(|s| s.channel(his).unwrap().kind), ChannelKind::Stage);
    alice.join(hers).await;
    bob.join(his).await;
    let part = |person: &Person, of: Snowflake| {
        let channel = person.key(hall);
        person.core.read(|s| s.voice_state(channel, of).map(Part::of))
    };
    // Everybody arrives in the audience, moderators too.
    alice.until("both", |s| s.stage(hers).is_some_and(|stage| stage.audience.len() == 2)).await;
    let stage = alice.core.read(|s| s.stage(hers)).unwrap();
    assert!(stage.moderator && stage.topic.is_none() && stage.speakers.is_empty());
    alice.keeps_hearing(&[]).await;
    assert!(!alice.ear().open().0 && !bob.ear().open().0);

    alice.core.set_stage_topic(hers, "News".into()).await.unwrap();
    bob.until("the topic", |s| s.stage(his).is_some_and(|stage| stage.topic.as_deref() == Some("News"))).await;
    alice.core.set_stage_topic(hers, "Old news".into()).await.unwrap();
    bob.until("another", |s| s.stage(his).is_some_and(|stage| stage.topic.as_deref() == Some("Old news"))).await;

    alice.core.speak_on_stage(hers, true).await.unwrap();
    bob.keeps_hearing(&[her_tone]).await;
    alice.keeps_hearing(&[]).await;

    // A hand is raised, then lowered, then raised again.
    bob.core.raise_hand(his, true).await.unwrap();
    alice.until("the hand", |s| s.stage(hers).is_some_and(|stage| stage.asking == [bob.me()])).await;
    bob.core.raise_hand(his, false).await.unwrap();
    alice.until("no hand", |s| s.stage(hers).is_some_and(|stage| stage.asking.is_empty())).await;
    bob.core.raise_hand(his, true).await.unwrap();
    alice.until("the hand", |s| s.stage(hers).is_some_and(|stage| stage.asking == [bob.me()])).await;

    // The moderator lets him speak: his microphone waits for him to agree.
    alice.core.let_speak(hers, bob.me(), true).await.unwrap();
    bob.until("the invitation", |s| s.stage(his).is_some_and(|stage| stage.part == Some(Part::Invited))).await;
    alice.keeps_hearing(&[]).await;
    assert!(!bob.ear().open().0, "nobody opens it for him");
    bob.core.speak_on_stage(his, true).await.unwrap();
    alice.keeps_hearing(&[his_tone]).await;
    assert_eq!(part(&alice, bob.me()), Some(Part::Speaker));

    // And sends him back.
    alice.core.let_speak(hers, bob.me(), false).await.unwrap();
    alice.keeps_hearing(&[]).await;
    bob.keeps_hearing(&[her_tone]).await;
    alice.core.end_stage(hers).await.unwrap();
    bob.until("the end", |s| s.stage(his).is_some_and(|stage| stage.topic.is_none())).await;
}
