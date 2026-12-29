//! Real clients of the encryption (the library that ours uses) around the service, in memory.

use super::{Dave, Outgoing, Timer};
use crate::voice::mls::{
    KeyPackage,
    forged::{Forged, pair},
};
use davey::{DaveSession, MediaType, ProposalsOperationType as Operation};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    num::NonZeroU16,
};
use turbocord_model::voice::ServerMessage;

const CHANNEL: u64 = 4242;
const VERSION: NonZeroU16 = NonZeroU16::MIN;

#[derive(Clone, Copy, PartialEq)]
enum Manner {
    Honest,
    /// Sends a key package, and never answers anything.
    Silent,
    /// Damages its commits, which the server cannot see.
    Forger,
    /// Says that every commit is bad.
    Liar,
    /// Commits what it wants, before anybody else.
    Hurried,
    /// Does its worst: refuses what the others commit, and commits nothing good, before anybody else.
    Hostile,
}

struct Client {
    id: u64,
    dave: DaveSession,
    manner: Manner,
    /// Goes on after a message that it cannot use, as ours does.
    careful: bool,
    executed: Vec<u16>,
}

enum FromClient {
    Package(Vec<u8>),
    Commit(Vec<u8>),
    Ready(u16),
    Invalid(u16),
}

impl Client {
    fn package(&mut self) -> FromClient {
        self.dave.reinit(VERSION, self.id, CHANNEL, None).unwrap();
        FromClient::Package(self.dave.create_key_package().unwrap())
    }

    fn receive(&mut self, message: &Outgoing) -> Vec<FromClient> {
        let mut out = Vec::new();
        match message {
            Outgoing::ExternalSender(sender) => {
                let set = self.dave.set_external_sender(sender);
                assert!(self.careful || set.is_ok());
            }
            Outgoing::Proposals { revoke, list } => {
                let operation = if *revoke { Operation::REVOKE } else { Operation::APPEND };
                let made = match self.dave.process_proposals(operation, list, None) {
                    Err(_) if self.careful => return out,
                    // A client that is not careful stops there: nothing useless may be sent.
                    made => made.unwrap(),
                };
                if let Some(made) = made {
                    let mut commit = made.commit;
                    if matches!(self.manner, Manner::Forger | Manner::Hostile) {
                        // The last tag, which only members can check.
                        *commit.last_mut().unwrap() ^= 1;
                    }
                    commit.extend(made.welcome.unwrap_or_default());
                    if self.manner == Manner::Hostile {
                        // What those who arrive need, if any.
                        *commit.last_mut().unwrap() ^= 2;
                    }
                    out.push(FromClient::Commit(commit));
                }
            }
            Outgoing::Commit { transition, commit } => {
                let forged = self.manner == Manner::Forger;
                let used = self.dave.process_commit(commit).is_ok_and(|done| done) || forged;
                out.extend(self.answer(*transition, used));
            }
            Outgoing::Welcome { transition, welcome } => {
                let used = self.dave.process_welcome(welcome, None).is_ok();
                out.extend(self.answer(*transition, used));
            }
            Outgoing::Json(ServerMessage::ExecuteTransition(t)) => {
                self.executed.push(t.transition_id);
                self.dave.execute_transition(t.transition_id).unwrap();
            }
            Outgoing::Json(ServerMessage::PrepareEpoch(e)) => {
                assert_eq!((e.epoch, e.protocol_version), (1, 1));
                out.push(self.package());
            }
            Outgoing::Json(ServerMessage::PrepareTransition(t)) => {
                self.dave.prepare_transition(t.transition_id, t.protocol_version).unwrap();
            }
            Outgoing::Json(other) => panic!("{other:?}"),
        }
        out
    }

    fn answer(&mut self, transition: u16, used: bool) -> Vec<FromClient> {
        match self.manner {
            Manner::Silent => Vec::new(),
            Manner::Liar | Manner::Hostile => vec![FromClient::Invalid(transition), self.package()],
            Manner::Forger if !self.dave.is_ready() => vec![FromClient::Ready(transition)],
            _ if used => {
                self.dave.prepare_transition(transition, 1).unwrap();
                vec![FromClient::Ready(transition)]
            }
            _ => vec![FromClient::Invalid(transition), self.package()],
        }
    }
}

struct Call {
    service: Dave,
    clients: BTreeMap<u64, Client>,
    timer: Option<Timer>,
    down: VecDeque<(u64, Outgoing)>,
    up: VecDeque<(u64, FromClient)>,
    commits: usize,
    transitions: usize,
    /// New groups for all.
    resets: usize,
}

impl Call {
    fn new() -> Self {
        Self {
            service: Dave::new(CHANNEL).unwrap(),
            clients: BTreeMap::new(),
            timer: None,
            down: VecDeque::new(),
            up: VecDeque::new(),
            commits: 0,
            transitions: 0,
            resets: 0,
        }
    }

    fn join(&mut self, id: u64, manner: Manner) {
        let dave = DaveSession::new(VERSION, id, CHANNEL, None).unwrap();
        let mut client = Client { id, dave, manner, careful: false, executed: Vec::new() };
        let package = client.package();
        self.clients.insert(id, client);
        self.service.join(id);
        self.collect();
        self.up.push_back((id, package));
    }

    fn leave(&mut self, id: u64) {
        self.clients.remove(&id);
        self.up.retain(|(user, _)| *user != id);
        self.down.retain(|(user, _)| *user != id);
        self.service.leave(id);
        self.collect();
    }

    fn collect(&mut self) {
        let (out, timer) = self.service.take();
        for (_, message) in &out {
            match message {
                Outgoing::Json(ServerMessage::PrepareEpoch(_)) => self.resets += 1,
                Outgoing::Json(ServerMessage::ExecuteTransition(_)) => self.transitions += 1,
                _ => {}
            }
        }
        self.down.extend(out);
        self.timer = timer.or(self.timer);
    }

    /// Delivers one message of each side. False when nothing moves any more.
    fn step(&mut self) -> bool {
        let (down, up) = (self.step_down(), self.step_up());
        down || up
    }

    fn step_down(&mut self) -> bool {
        let Some((user, message)) = self.down.pop_front() else { return false };
        if let Some(client) = self.clients.get_mut(&user) {
            let answers = client.receive(&message);
            let hurried = matches!(client.manner, Manner::Hurried | Manner::Hostile);
            if hurried {
                answers.into_iter().rev().for_each(|answer| self.up.push_front((user, answer)));
            } else {
                self.up.extend(answers.into_iter().map(|answer| (user, answer)));
            }
        }
        true
    }

    fn step_up(&mut self) -> bool {
        let Some((user, message)) = self.up.pop_front() else { return false };
        match message {
            FromClient::Package(bytes) => self.service.key_package(user, KeyPackage::read(user, &bytes).unwrap()),
            FromClient::Commit(bytes) => {
                self.commits += 1;
                self.service.commit(user, &bytes);
            }
            FromClient::Ready(id) => self.service.ready(user, id),
            FromClient::Invalid(id) => self.service.invalid(user, id),
        }
        self.collect();
        true
    }

    /// Until nothing happens. Returns how many times the server had to wait in vain.
    fn settle(&mut self) -> usize {
        for waits in 0..20 {
            while self.step() {}
            let Some(timer) = self.timer.take() else { return waits };
            if self.service.turn != Some(timer.turn) {
                return waits;
            }
            self.service.expire(timer);
            self.collect();
        }
        panic!("it never ends");
    }

    /// Checks that all of `users` hear each other, and nobody else is in their group.
    fn all_hear(&mut self, users: &[u64]) {
        let everyone: BTreeSet<u64> = users.iter().copied().collect();
        let codes: BTreeSet<_> =
            users.iter().map(|u| self.clients[u].dave.voice_privacy_code().unwrap().to_owned()).collect();
        assert_eq!(codes.len(), 1, "not the same group: {codes:?}");
        for from in users {
            let members: BTreeSet<_> = self.clients[from].dave.get_user_ids().unwrap().into_iter().collect();
            assert_eq!(members, everyone);
            let sound = [from.to_le_bytes(), [7; 8]].concat();
            let sealed = self.clients.get_mut(from).unwrap().dave.encrypt_opus(&sound).unwrap().into_owned();
            assert_ne!(sealed, sound);
            for to in users.iter().filter(|to| *to != from) {
                let heard = self.clients.get_mut(to).unwrap().dave.decrypt(*from, MediaType::AUDIO, &sealed);
                assert_eq!(heard.ok().as_deref(), Some(&sound[..]), "{from} to {to}");
            }
        }
    }
}

#[test]
fn people_come_and_go() {
    let mut call = Call::new();
    call.join(1, Manner::Honest);
    assert_eq!(call.settle(), 0);
    assert!(call.service.turn.is_none(), "nothing to wait for while alone");
    call.join(2, Manner::Honest);
    assert_eq!(call.settle(), 0);
    call.all_hear(&[1, 2]);
    // Several at once: they arrive together, without a round each.
    let before = call.commits;
    for id in 3..=8 {
        call.join(id, Manner::Honest);
    }
    assert_eq!(call.settle(), 0);
    call.all_hear(&[1, 2, 3, 4, 5, 6, 7, 8]);
    assert!(call.commits - before <= 2 + 3, "{} commits", call.commits - before);
    call.leave(1);
    call.leave(5);
    call.join(9, Manner::Honest);
    assert_eq!(call.settle(), 0);
    call.all_hear(&[2, 3, 4, 6, 7, 8, 9]);
    // The same person again, with other keys.
    call.leave(6);
    call.join(6, Manner::Honest);
    assert_eq!(call.settle(), 0);
    call.all_hear(&[2, 3, 4, 6, 7, 8, 9]);
    assert_eq!(call.resets, 0);
    for id in [2, 3, 4, 6, 7, 8] {
        call.leave(id);
    }
    assert_eq!((call.settle(), call.resets), (0, 1), "alone again: a new group");
    call.join(1, Manner::Honest);
    assert_eq!(call.settle(), 0);
    call.all_hear(&[1, 9]);
}

/// Whoever is about to be added goes: they are taken back from those who were told, and from
/// nobody else (a client may stop at a reference it does not know).
#[test]
fn an_arrival_is_withdrawn() {
    for established in [false, true] {
        for gone in [3, 4] {
            let mut call = Call::new();
            if established {
                call.join(1, Manner::Honest);
                call.join(2, Manner::Honest);
                call.settle();
            } else {
                // Everybody arrives before anybody answers.
                call.join(1, Manner::Honest);
                call.join(2, Manner::Honest);
            }
            call.join(3, Manner::Honest);
            call.join(4, Manner::Honest);
            while let Some((user, FromClient::Package(bytes))) = call.up.pop_front() {
                call.service.key_package(user, KeyPackage::read(user, &bytes).unwrap());
            }
            call.collect();
            call.leave(gone);
            assert_eq!(call.settle(), 0, "{established} {gone}");
            let left: Vec<_> = [1, 2, 3, 4].into_iter().filter(|u| *u != gone).collect();
            call.all_hear(&left);
        }
    }
}

#[test]
fn whoever_never_answers_delays_but_does_not_block() {
    let mut call = Call::new();
    call.join(1, Manner::Honest);
    call.join(2, Manner::Honest);
    call.settle();
    call.join(3, Manner::Silent);
    assert_eq!(call.settle(), 1);
    call.join(4, Manner::Honest);
    assert_eq!(call.settle(), 1);
    // They were told all the same, and could hear if they wanted to.
    let (last, silent) = (call.clients[&1].executed.last().copied(), call.clients[&3].executed.last().copied());
    assert_eq!(last, silent);
    call.leave(3);
    assert_eq!(call.settle(), 0);
    call.all_hear(&[1, 2, 4]);
}

/// Changes at a steady pace, with someone who never answers: they are never put off for ever.
#[test]
fn changes_do_not_put_each_other_off() {
    let mut call = Call::new();
    for id in 1..=3 {
        call.join(id, Manner::Honest);
    }
    call.join(4, Manner::Silent);
    call.settle();
    let before = call.transitions;
    for round in 0..10 {
        if round % 2 == 0 {
            call.join(5, Manner::Honest)
        } else {
            call.leave(5)
        }
        while call.step() {}
        // The wait of the change before ends only now.
        let timer = call.timer.take().unwrap();
        call.service.expire(timer);
        call.collect();
    }
    call.settle();
    assert!(call.transitions - before >= 10 * 4, "{}", call.transitions - before);
    call.leave(4);
    call.settle();
    call.all_hear(&[1, 2, 3]);
}

#[test]
fn a_commit_that_everybody_refuses_costs_its_author_their_say() {
    let mut call = Call::new();
    for id in 1..=4 {
        call.join(id, Manner::Honest);
    }
    call.settle();
    // The forger answers before the others, each time.
    call.join(5, Manner::Honest);
    call.settle();
    call.all_hear(&[1, 2, 3, 4, 5]);
    call.clients.get_mut(&2).unwrap().manner = Manner::Forger;
    // Their commit is the only one that arrives.
    call.leave(4);
    let (forger, others): (Vec<_>, Vec<_>) = std::mem::take(&mut call.down).into_iter().partition(|(u, _)| *u == 2);
    call.down.extend(forger.into_iter().chain(others));
    call.settle();
    assert_eq!(call.resets, 4, "a new group for the four who remain");
    assert!(call.service.faults.contains_key(&2));
    // They are still there, and heard once they behave.
    call.clients.get_mut(&2).unwrap().manner = Manner::Honest;
    call.join(6, Manner::Honest);
    call.settle();
    call.all_hear(&[1, 2, 3, 5, 6]);
    assert_eq!(call.resets, 4);
}

#[test]
fn a_false_refusal_only_costs_the_one_who_makes_it() {
    let mut call = Call::new();
    for id in 1..=5 {
        call.join(id, Manner::Honest);
    }
    call.settle();
    call.clients.get_mut(&3).unwrap().manner = Manner::Liar;
    call.join(6, Manner::Honest);
    // They are removed and added again, refuse again, and so on: the limit is on the socket.
    for _ in 0..200 {
        call.step();
    }
    call.clients.get_mut(&3).unwrap().manner = Manner::Honest;
    call.settle();
    call.all_hear(&[1, 2, 3, 4, 5, 6]);
    assert_eq!(call.resets, 0, "the others kept their group");
    assert!(call.service.faults.is_empty());

    // Said long after, it only means that they cannot decrypt.
    let last = call.service.last_transition;
    let package = call.clients.get_mut(&4).unwrap().package();
    call.service.invalid(4, last);
    call.collect();
    assert!(call.down.is_empty() && call.timer.is_none());
    call.up.push_back((4, package));
    assert_eq!(call.settle(), 0);
    call.all_hear(&[1, 2, 3, 4, 5, 6]);
    assert_eq!(call.resets, 0);
}

/// Two people, and one who lies: nobody can tell which one, and nobody is expelled.
#[test]
fn a_call_of_two_survives_the_lies_of_one() {
    let mut call = Call::new();
    call.join(1, Manner::Honest);
    call.join(2, Manner::Liar);
    for _ in 0..100 {
        call.step();
    }
    assert!(call.resets > 0);
    call.clients.get_mut(&2).unwrap().manner = Manner::Honest;
    call.settle();
    call.all_hear(&[1, 2]);
}

/// Nobody commits: everybody starts over, less and less often.
#[test]
fn without_a_commit_a_new_group_is_tried() {
    let mut call = Call::new();
    call.join(1, Manner::Honest);
    call.join(2, Manner::Honest);
    call.settle();
    call.join(3, Manner::Honest);
    let mut waits = Vec::new();
    for _ in 0..7 {
        // Every commit is lost.
        while call.step_down() || call.step_up() {
            call.up.retain(|(_, m)| !matches!(m, FromClient::Commit(_)));
        }
        let timer = call.timer.take().unwrap();
        waits.push(timer.after.as_secs());
        call.service.expire(timer);
        call.collect();
    }
    assert_eq!(waits, [5, 10, 20, 40, 80, 80, 80]);
    call.settle();
    call.all_hear(&[1, 2, 3]);
    assert_eq!(call.service.failures, 0);
}

/// Nothing is accepted from the wrong person, for another moment, or cut anywhere.
#[test]
fn messages_out_of_place_change_nothing() {
    let mut call = Call::new();
    call.join(1, Manner::Honest);
    let package = match call.up.pop_front() {
        Some((1, FromClient::Package(bytes))) => bytes,
        _ => panic!(),
    };
    assert!(KeyPackage::read(2, &package).is_err(), "the identity of someone else");
    for length in 0..package.len() {
        assert!(KeyPackage::read(1, &package[..length]).is_err());
    }
    for i in 0..package.len() {
        let mut damaged = package.clone();
        damaged[i] ^= 1;
        assert!(KeyPackage::read(1, &damaged).is_err(), "byte {i}");
    }
    call.up.push_back((1, FromClient::Package(package)));
    call.join(2, Manner::Honest);
    call.join(3, Manner::Hurried);
    let is_commit = |m: Option<&(u64, FromClient)>| matches!(m, Some((_, FromClient::Commit(_))));
    while !is_commit(call.up.front()) {
        assert!(call.step_down() || call.step_up());
    }
    let Some((author, FromClient::Commit(commit))) = call.up.front() else { panic!() };
    let (author, commit) = (*author, &commit.clone());
    let unchanged = |call: &mut Call| call.service.take().0.is_empty() && !call.service.group.established();
    for length in 0..commit.len() {
        call.service.commit(author, &commit[..length]);
        assert!(unchanged(&mut call), "cut at {length}");
    }
    call.service.commit(author % 2 + 1, commit);
    call.service.commit(99, commit);
    call.service.ready(author, 1);
    call.service.invalid(99, 1);
    assert!(unchanged(&mut call));
    call.settle();
    call.all_hear(&[1, 2, 3]);
    call.service.commit(author, commit);
    assert!(call.service.take().0.is_empty(), "the past does not come back");
}

/// Someone already there takes a key of another member for their own, which nobody can then add. The
/// key of whoever made the group is only known to its members: the server finds out by waiting.
#[test]
fn a_key_taken_from_someone_else_does_not_block() {
    let mut call = Call::new();
    for id in 1..=3 {
        call.join(id, Manner::Honest);
    }
    call.settle();
    call.clients.values_mut().for_each(|client| client.careful = true);
    for victim in [1, 2] {
        let members: Vec<_> = call.clients[&3].dave.group().unwrap().members().collect();
        let holds = |id: u64| members.iter().find(|m| m.credential.serialized_content() == id.to_be_bytes());
        let taken = holds(victim).unwrap().encryption_key.clone();
        let own = pair();
        let bad = Forged { encryption: taken, ..Forged::new(&own) };
        call.up.push_back((3, FromClient::Package(bad.write(3, &own))));
        // Someone arrives at the same time.
        call.join(4, Manner::Honest);
        assert!(call.settle() <= 1, "{victim}");
        let everyone = call.service.group.members().collect::<BTreeSet<_>>();
        assert!(everyone.is_superset(&[1, 2, 4].into()), "{victim}: {everyone:?}");
        call.leave(4);
        call.settle();
    }
}

/// Two people, and a third who refuses every commit and makes bad ones. The two find each other, and
/// use few of the refusals that the socket allows them: past those, theirs would not count any more.
#[test]
fn one_of_three_cannot_keep_the_others_apart() {
    for silent in [false, true] {
        let mut call = Call::new();
        // The first to be told of anything.
        call.join(1, Manner::Hostile);
        call.join(2, Manner::Honest);
        call.join(3, Manner::Honest);
        let (mut refusals, mut waits) = (BTreeMap::<u64, u32>::new(), 0);
        for _ in 0..2000 {
            let down = call.step_down();
            if silent {
                call.up.retain(|(user, m)| *user != 1 || !matches!(m, FromClient::Commit(_)));
            }
            if let Some((user, FromClient::Invalid(id))) = call.up.front() {
                let (user, id, count) = (*user, *id, refusals.entry(*user).or_default());
                *count += 1;
                if *count > 6 {
                    // As the socket does.
                    call.up.pop_front();
                    call.service.ready(user, id);
                    call.collect();
                    continue;
                }
            }
            if !call.step_up() && !down {
                let Some(timer) = call.timer.take().filter(|t| call.service.turn == Some(t.turn)) else { break };
                waits += u32::from(matches!(call.service.phase, super::Phase::Proposed { .. }));
                call.service.expire(timer);
                call.collect();
            }
        }
        let honest = |id: u64| refusals.get(&id).copied().unwrap_or(0);
        assert!(honest(2) <= 3 && honest(3) <= 3 && waits <= 2, "{silent} {refusals:?} {waits}");
        let code = |id: u64| call.clients[&id].dave.voice_privacy_code().map(str::to_owned);
        assert!(code(2).is_some() && code(2) == code(3));
    }
}

/// Everybody comes, goes, starts over and misbehaves in any order, messages crossing on the way.
/// Whatever happened, those who behave in the end find each other, and soon. More orders with
/// `ROUNDS=2000`.
#[test]
fn no_disorder_lasts() {
    let rounds = std::env::var("ROUNDS").map_or(40, |rounds| rounds.parse().unwrap());
    for seed in 1..=rounds {
        let mut state = 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(seed);
        let mut dice = move |sides: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 16) as usize % sides
        };
        let mut call = Call::new();
        for _ in 0..150 {
            let id = 1 + dice(5) as u64;
            match dice(12) {
                0 | 1 if !call.clients.contains_key(&id) => {
                    use Manner::*;
                    let manner = [Honest, Honest, Honest, Silent, Forger, Liar, Hurried, Hostile][dice(8)];
                    call.join(id, manner);
                    call.clients.get_mut(&id).unwrap().careful = true;
                }
                2 if call.clients.contains_key(&id) => call.leave(id),
                // Lost its keys, or says so.
                3 => {
                    if let Some(package) = call.clients.get_mut(&id).map(Client::package) {
                        call.service.invalid(id, call.service.last_transition);
                        call.collect();
                        call.up.push_back((id, package));
                    }
                }
                // Something is late.
                4 => {
                    if let Some(timer) = call.timer.take().filter(|t| call.service.turn == Some(t.turn)) {
                        call.service.expire(timer);
                        call.collect();
                    }
                }
                5 | 6 => _ = call.step_up(),
                7 | 8 => _ = call.step_down(),
                _ => _ = call.step(),
            }
        }
        // Whoever misbehaved leaves.
        let bad: Vec<u64> = call.clients.values().filter(|c| c.manner != Manner::Honest).map(|c| c.id).collect();
        for id in bad {
            call.leave(id);
        }
        for id in 6..=7 {
            call.join(id, Manner::Honest);
            call.clients.get_mut(&id).unwrap().careful = true;
        }
        let waits = call.settle();
        let there: Vec<u64> = call.clients.keys().copied().collect();
        assert!(waits <= 4, "{seed}: {waits} waits, {there:?}");
        call.all_hear(&there);
    }
}

/// All of them lost their keys: the group is made again, and whoever makes it is told of what follows.
#[test]
fn a_group_that_everybody_lost_is_made_again() {
    let mut call = Call::new();
    call.join(1, Manner::Honest);
    call.join(2, Manner::Honest);
    call.settle();
    for id in [1, 2] {
        let package = call.clients.get_mut(&id).unwrap().package();
        call.service.invalid(id, call.service.last_transition);
        call.up.push_back((id, package));
    }
    call.settle();
    call.join(3, Manner::Honest);
    assert_eq!(call.settle(), 0);
    call.all_hear(&[1, 2, 3]);
}
