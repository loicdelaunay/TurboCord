//! Private and group calls: ringing, answering, refusing, here or on another device.

use super::*;
use turbocord_core::{
    Location,
    state::{Notification, NotificationKind},
};
use turbocord_model::{Message, MessageKind, Status};

impl Person {
    /// The conversation with these people, as they all see it.
    async fn conversation(&self, people: &[&Person]) -> Snowflake {
        let ids = people.iter().map(|p| p.me()).collect();
        self.core.private_channel(self.id, ids).await.unwrap().id
    }

    async fn befriend(&self, other: &Person) {
        for (one, two) in [(self, other), (other, self)] {
            let person = one.key(two.me());
            one.core.add_friend(person).await.unwrap();
        }
    }

    async fn calls(&self, channel: Snowflake) {
        self.core.start_call(self.key(channel)).await.unwrap();
        self.until("connected", |s| s.call.as_ref().is_some_and(|c| c.status == CallStatus::Connected)).await;
    }

    /// Waits for a call to ring, or to stop.
    async fn is_called(&self, from: Option<Snowflake>) {
        let wanted: Vec<_> = from.map(|channel| self.key(channel)).into_iter().collect();
        self.until("called", |s| s.incoming().iter().map(|call| call.channel).collect::<Vec<_>>() == wanted).await;
    }

    /// Whether the telephone is heard, from the last sound card opened.
    fn rings(&self) -> bool {
        let heard = |ear: &Ear| ear.open().1 && ear.level(659.25, Duration::from_millis(300)) > -40.0;
        self.ears.lock().last().is_some_and(heard)
    }

    async fn telephone(&self, rings: bool) {
        for _ in 0..1000 {
            if self.rings() == rings && (rings || self.core.sound_levels().is_none() || self.call().is_some()) {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("never: rings = {rings}");
    }

    fn notified(&self, kind: NotificationKind) -> Option<Notification> {
        self.ended();
        let mut notices = self.notices.lock();
        let found = notices.iter().find_map(|n| match n {
            Notice::Notify(n) if n.kind == kind => Some(n.clone()),
            _ => None,
        });
        notices.retain(|n| !matches!(n, Notice::Notify(n) if n.kind == kind));
        found
    }

    async fn notice(&self, kind: NotificationKind) -> Notification {
        for _ in 0..1000 {
            if let Some(found) = self.notified(kind) {
                return found;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("never told of {kind:?}");
    }

    /// The message of the last call.
    async fn told(&self, channel: Snowflake) -> Message {
        self.core.reveal(Location::Channel(self.key(channel)));
        let last = |s: &State| {
            let window = s.messages(self.key(channel))?;
            window.iter().rev().map(|i| &i.message).find(|m| m.kind == MessageKind::Call).cloned()
        };
        self.until("the message", |s| last(s).is_some()).await;
        self.core.read(last).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_accounts_call_each_other_and_one_starts_again() {
    let world = World::start().await;
    let [a, b, ..] = TONES;
    let (alice, bob) = (world.owner(a).await, world.guest("bob", b).await);
    // Without a window: only the telephone, and what the system shows.
    bob.core.view(|view| (view.visible, view.focused) = (false, false));
    alice.befriend(&bob).await;
    let dm = alice.conversation(&[&bob]).await;
    alice.calls(dm).await;
    bob.is_called(Some(dm)).await;
    let call = alice.call().unwrap();
    assert_eq!((call.guild, call.encrypted), (None, Some(true)));
    alice.until("calling", |s| s.private_call(alice.key(dm)).unwrap().ringing.contains(&bob.me())).await;
    bob.telephone(true).await;
    assert_eq!(bob.ear().open(), (false, true), "nobody listens before the answer");
    let told = bob.notice(NotificationKind::Call).await;
    assert_eq!((told.author.as_str(), told.channel, told.channel_name), ("alice", Some(bob.key(dm)), None));
    assert_eq!(alice.notified(NotificationKind::Call), None);

    bob.join(bob.key(dm)).await;
    bob.is_called(None).await;
    alice.with(&[bob.me()]).await;
    bob.with(&[alice.me()]).await;
    alice.keeps_hearing(&[b]).await;
    bob.keeps_hearing(&[a]).await;
    assert_eq!(alice.call().unwrap().code, bob.call().unwrap().code);
    let states = |p: &Person| p.core.read(|s| s.voice_states(p.key(dm)).len());
    assert_eq!((states(&alice), states(&bob)), (2, 2));
    alice.core.mute_self(true);
    bob.until("alice muted", |s| s.voice_state(bob.key(dm), alice.me()).is_some_and(|v| v.self_mute)).await;
    alice.core.mute_self(false);

    // The application of one of them starts again: the call waits, and does not ring.
    let (id, keyring) = (bob.id, bob.keyring.clone());
    bob.core.shutdown().await;
    drop(bob);
    alice.with(&[]).await;
    alice.keeps_hearing(&[]).await;
    let bob = Person { id, ..world.application("bob", b, keyring).await };
    bob.ready(id).await;
    bob.until("the call going on", |s| s.private_call(bob.key(dm)).is_some_and(|c| c.people.len() == 1)).await;
    bob.is_called(None).await;
    // With the button that calls: there is a call already.
    bob.core.start_call(bob.key(dm)).await.unwrap();
    alice.with(&[bob.me()]).await;
    alice.keeps_hearing(&[b]).await;
    bob.keeps_hearing(&[a]).await;
    assert_eq!(alice.call().unwrap().since, call.since, "she never left");

    // The other one leaves. The call goes on, then ends with the last one.
    alice.core.leave_call();
    alice.closes_devices().await;
    bob.with(&[]).await;
    assert_eq!(bob.ended(), None);
    assert!(alice.told(dm).await.call.unwrap().ended_timestamp.is_none());
    bob.core.leave_call();
    alice.until("no call", |s| s.private_call(alice.key(dm)).is_none()).await;
    let call = alice.told(dm).await.call.unwrap();
    assert_eq!(call.participants, [alice.me(), bob.me()]);
    alice
        .until("its end", |s| {
            let messages = s.messages(alice.key(dm)).unwrap();
            messages.iter().any(|i| i.message.call.as_ref().is_some_and(|c| c.ended_timestamp.is_some()))
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn refused_missed_and_not_disturbed() {
    let world = World::start_with(|config| config.voice.ring_seconds = 8).await;
    let [a, b, c, _] = TONES;
    let (alice, bob) = (world.owner(a).await, world.guest("bob", b).await);
    let tablet = world.log_in(world.person("tablet", c).await, "bob").await;
    alice.befriend(&bob).await;
    let dm = alice.conversation(&[&bob]).await;
    let key = bob.key(dm);
    alice.calls(dm).await;
    for device in [&bob, &tablet] {
        device.is_called(Some(dm)).await;
        device.telephone(true).await;
    }
    assert_eq!(bob.notified(NotificationKind::Call), None, "the window is in front");
    // Here, thus everywhere, at once.
    bob.core.refuse_call(key).await.unwrap();
    assert!(bob.core.read(|s| s.incoming().is_empty()));
    for device in [&bob, &tablet] {
        device.is_called(None).await;
        device.closes_devices().await;
    }
    let ringing = |s: &State| s.private_call(alice.key(dm)).is_some_and(|call| !call.ringing.is_empty());
    alice.until("refused", |s| !ringing(s)).await;
    assert_eq!(alice.call().unwrap().status, CallStatus::Connected, "one may wait");

    // Again, without an answer.
    alice.core.ring(alice.key(dm), None).await.unwrap();
    bob.is_called(Some(dm)).await;
    alice.until("nobody answers", |s| !ringing(s)).await;
    bob.is_called(None).await;
    bob.closes_devices().await;
    assert!(alice.call().is_some());
    bob.core.view(|view| view.focused = false);
    alice.core.leave_call();
    let missed = bob.notice(NotificationKind::MissedCall).await;
    assert_eq!((missed.author.as_str(), missed.channel), ("alice", Some(key)));
    let call = bob.told(dm).await.call.unwrap();
    assert!(!call.participants.contains(&bob.me()) && call.ended_timestamp.is_some());

    // Not to be disturbed: shown in the window, and nothing else.
    bob.core.set_status(bob.id, Status::Dnd, None).await.unwrap();
    alice.calls(dm).await;
    bob.is_called(Some(dm)).await;
    alice.core.leave_call();
    bob.is_called(None).await;
    assert!(!bob.rings() && bob.core.sound_levels().is_none());
    assert_eq!((bob.notified(NotificationKind::Call), bob.notified(NotificationKind::MissedCall)), (None, None));
    bob.core.set_status(bob.id, Status::Online, None).await.unwrap();
    // The setting only silences it.
    bob.core.update_settings(|settings| settings.voice.ring = false);
    alice.calls(dm).await;
    bob.is_called(Some(dm)).await;
    assert!(bob.core.sound_levels().is_none());
    bob.core.update_settings(|settings| settings.voice.ring = true);
    bob.telephone(true).await;
    // Answered on another device: silent here, and the call is there.
    tablet.join(tablet.key(dm)).await;
    bob.is_called(None).await;
    bob.closes_devices().await;
    assert_eq!(bob.call(), None);
    alice.with(&[bob.me()]).await;
    alice.keeps_hearing(&[c]).await;
    // Taken over from there.
    bob.join(key).await;
    tablet.ends(CallEnd::Elsewhere).await;
    alice.keeps_hearing(&[b]).await;

    // The server says why nobody can be called before anything is heard.
    let person = bob.key(alice.me());
    bob.core.block(person).await.unwrap();
    alice.ends(CallEnd::Over).await;
    bob.until("over too", |s| s.call.is_none()).await;
    for one in [&alice, &bob] {
        let refused = one.core.start_call(one.key(dm)).await;
        assert!(matches!(refused, Err(Error::Call(CallEnd::CannotCall))), "{refused:?}");
        assert_eq!(one.call(), None);
    }
    assert!(matches!(bob.core.join_call(key), Err(Error::Call(CallEnd::CannotCall))));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_and_a_call_from_elsewhere() {
    let world = World::start().await;
    let [a, b, c, _] = TONES;
    let (alice, bob, carol) = (world.owner(a).await, world.guest("bob", b).await, world.guest("carol", c).await);
    // Another server, where someone else calls.
    let elsewhere = World::start().await;
    let dave = elsewhere.guest("dave", 1250.0).await;
    let other = bob.join_server(&elsewhere, "alice").await;
    for friend in [&bob, &carol] {
        alice.befriend(friend).await;
    }
    let group = alice.conversation(&[&bob, &carol]).await;
    alice.calls(group).await;
    bob.is_called(Some(group)).await;
    carol.is_called(Some(group)).await;
    bob.join(bob.key(group)).await;
    alice.hears(&[b]).await;
    // One answer is not that of the others.
    assert_eq!(carol.core.read(|s| s.incoming().len()), 1);
    carol.join(carol.key(group)).await;
    for (person, tones) in [(&alice, [b, c]), (&bob, [a, c]), (&carol, [a, b])] {
        person.keeps_hearing(&tones).await;
    }

    // During the call, one more, from another instance. The first one goes on until the answer.
    let there = bob.core.read(|s| s.instance(other).unwrap().me.id);
    dave.core.add_friend(dave.key(there)).await.unwrap();
    bob.core.add_friend(Key::new(other, dave.me())).await.unwrap();
    let dm = dave.core.private_channel(dave.id, vec![there]).await.unwrap().id;
    dave.calls(dm).await;
    let key = Key::new(other, dm);
    bob.until("called from elsewhere", |s| s.incoming().iter().any(|call| call.channel == key)).await;
    bob.telephone(true).await;
    alice.keeps_hearing(&[b, c]).await;
    bob.join(key).await;
    bob.hears(&[1250.0]).await;
    alice.keeps_hearing(&[c]).await;
    alice.until("bob gone", |s| s.voice_states(alice.key(group)).len() == 2).await;
    dave.hears(&[b]).await;
    // Back in the group, without calling anybody.
    bob.core.start_call(bob.key(group)).await.unwrap();
    alice.with(&[bob.me(), carol.me()]).await;
    dave.with(&[]).await;
    assert!(alice.core.read(|s| s.incoming().is_empty()) && carol.core.read(|s| s.incoming().is_empty()));

    // Out of the group, out of its call.
    alice.core.remove_recipient(alice.key(group), carol.me()).await.unwrap();
    carol.ends(CallEnd::Over).await;
    alice.with(&[bob.me()]).await;
    alice.keeps_hearing(&[b]).await;

    // Someone alone in a call hears that nobody answered yet, and only then.
    bob.core.leave_call();
    alice.with(&[]).await;
    let faint = |p: &Person| p.level(392.0) > -50.0;
    alice.core.ring(alice.key(group), Some(bob.me())).await.unwrap();
    bob.is_called(Some(group)).await;
    let mut heard = false;
    for _ in 0..500 {
        heard |= faint(&alice);
        if heard {
            break;
        }
        sleep(Duration::from_millis(10)).await;
    }
    assert!(heard, "the tone of a call that is not answered");
    alice.core.stop_ringing(alice.key(group), bob.me()).await.unwrap();
    bob.is_called(None).await;
    bob.closes_devices().await;
}

/// The server goes away while it rings: nothing rings without it, nor for ever.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_goes_away_stops_ringing() {
    let mut world = World::start().await;
    let [a, b, ..] = TONES;
    let (alice, bob) = (world.owner(a).await, world.guest("bob", b).await);
    alice.befriend(&bob).await;
    let dm = alice.conversation(&[&bob]).await;
    alice.calls(dm).await;
    bob.is_called(Some(dm)).await;
    bob.telephone(true).await;
    world.stop().await;
    bob.is_called(None).await;
    bob.closes_devices().await;
    world.run();
    // The caller comes back by herself; the other one is called no more, and may join.
    alice.until("back", |s| s.call.as_ref().is_some_and(|c| c.status == CallStatus::Connected)).await;
    bob.until("the call", |s| s.private_call(bob.key(dm)).is_some_and(|c| c.people.contains_key(&alice.me()))).await;
    bob.until("online", |s| s.instance(bob.id).unwrap().connection == Connection::Online).await;
    bob.is_called(None).await;
    bob.join(bob.key(dm)).await;
    alice.keeps_hearing(&[b]).await;
}
