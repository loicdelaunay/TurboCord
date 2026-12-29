//! Leads a call through the changes of its encryption group (DAVE). No network and no clock: it
//! is told what happens, and says what to send and how long to wait.
//!
//! - One change at a time. Those who arrive or leave meanwhile wait for its end, then go together.
//! - A change is proposed to the members, one of them commits, everybody gets ready, and all
//!   start to use the new keys at once.
//! - The server cannot tell whether a commit is good, only the others can. When half of them or
//!   more refuse it, everyone starts a new group without its author having a say in what follows.
//!   They stay in the call: whoever lies about a commit must not be able to expel anybody.
//! - Among three people one is half of the others: whoever was at fault last is not believed alone.

use super::mls::{Group, KeyPackage};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use turbocord_model::voice::{DAVE_VERSION, DaveEvent, PrepareEpoch, PrepareTransition, ServerMessage, Transition};

/// How long the slowest may hold a change back.
const READY_WITHIN: Duration = Duration::from_secs(2);
/// How long to wait for a commit, twice as long after each failure.
const COMMIT_WITHIN: Duration = Duration::from_secs(5);
const MAX_DOUBLINGS: u32 = 4;

/// Something to send to one person.
pub enum Outgoing {
    Json(ServerMessage),
    ExternalSender(Arc<[u8]>),
    Proposals { revoke: bool, list: Arc<[u8]> },
    Commit { transition: u16, commit: Arc<[u8]> },
    Welcome { transition: u16, welcome: Vec<u8> },
}

impl Outgoing {
    /// `None` for the ones in JSON.
    pub fn binary(&self) -> Option<DaveEvent<'_>> {
        Some(match self {
            Self::Json(_) => return None,
            Self::ExternalSender(sender) => DaveEvent::ExternalSender(sender),
            Self::Proposals { revoke, list } => DaveEvent::Proposals { revoke: *revoke, list },
            Self::Commit { transition, commit } => DaveEvent::Commit { transition: *transition, commit },
            Self::Welcome { transition, welcome } => DaveEvent::Welcome { transition: *transition, welcome },
        })
    }
}

/// To be given back to [`Dave::expire`] after a while. Only the last one given counts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Timer {
    turn: u64,
    pub after: Duration,
}

enum Phase {
    Idle,
    /// Waiting for a commit from one of `to`.
    Proposed {
        to: BTreeSet<u64>,
    },
    /// Waiting for everyone to have the new keys.
    Announced {
        id: u16,
        author: u64,
        told: BTreeSet<u64>,
        waiting: BTreeSet<u64>,
        /// Those who refuse it, except its author.
        refused: BTreeSet<u64>,
    },
}

pub struct Dave {
    group: Group,
    sender: Arc<[u8]>,
    /// Those connected to the call, in the group or not.
    present: BTreeSet<u64>,
    /// Those who wait to be added.
    arriving: BTreeMap<u64, KeyPackage>,
    /// Key packages that everyone still has to send: one when they arrive, one for each new group,
    /// one after they refused something. An older one may be on its way when another is asked for,
    /// and only the last one can be used.
    owed: BTreeMap<u64, u32>,
    /// The last one received of those who owe others.
    doubtful: BTreeMap<u64, KeyPackage>,
    /// Members who lost their keys. They come back with another key package.
    lost: BTreeSet<u64>,
    /// Those whose commits were refused by the others, or who gave none when it was up to them. The
    /// higher the number, the more recent. Only those with the lowest are listened to.
    faults: BTreeMap<u64, u32>,
    /// Author of the last commit, when someone refused it: another one is preferred once.
    spared: Option<u64>,
    /// After a commit that was refused or never came, everybody is waited for before trying again:
    /// between the first two to be there, one word would be enough to accuse.
    gathering: bool,
    phase: Phase,
    last_transition: u16,
    failures: u32,
    /// The one that counts.
    turn: Option<u64>,
    timer: Option<Timer>,
    out: Vec<(u64, Outgoing)>,
    /// Those who have keys since a moment ago.
    equipped: Vec<u64>,
}

impl Dave {
    /// `None` if the system cannot make a key.
    pub fn new(channel: u64) -> Option<Self> {
        let group = Group::new(channel)?;
        Some(Self {
            sender: group.external_sender().into(),
            group,
            present: BTreeSet::new(),
            arriving: BTreeMap::new(),
            owed: BTreeMap::new(),
            doubtful: BTreeMap::new(),
            lost: BTreeSet::new(),
            faults: BTreeMap::new(),
            spared: None,
            gathering: false,
            phase: Phase::Idle,
            last_transition: 0,
            failures: 0,
            turn: None,
            timer: None,
            out: Vec::new(),
            equipped: Vec::new(),
        })
    }

    /// What to send since the last call, in order, and what to wait for from now on.
    pub fn take(&mut self) -> (Vec<(u64, Outgoing)>, Option<Timer>) {
        if self.turn.is_none() && (!self.doubtful.is_empty() || self.is_waiting()) {
            self.wait(READY_WITHIN);
        }
        (std::mem::take(&mut self.out), self.timer.take())
    }

    /// Who can decrypt the others from now on. What they received before was only noise to them.
    pub fn take_equipped(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.equipped)
    }

    /// Whether a key package of `user` was asked for.
    pub fn expects(&self, user: u64) -> bool {
        self.owed.get(&user).is_some_and(|owed| *owed > 0)
    }

    fn wait(&mut self, after: Duration) {
        // Never the same twice, even for another group of the same channel.
        static TURN: AtomicU64 = AtomicU64::new(0);
        let turn = TURN.fetch_add(1, Relaxed);
        self.turn = Some(turn);
        self.timer = Some(Timer { turn, after });
    }

    // ---- What happens -----------------------------------------------------

    pub fn join(&mut self, user: u64) {
        self.present.insert(user);
        self.owed.insert(user, 1);
        self.out.push((user, Outgoing::ExternalSender(self.sender.clone())));
    }

    pub fn leave(&mut self, user: u64) {
        if !self.present.remove(&user) {
            return;
        }
        self.arriving.remove(&user);
        self.owed.remove(&user);
        self.doubtful.remove(&user);
        self.lost.remove(&user);
        if self.present.len() < 2 {
            return self.alone();
        }
        match &mut self.phase {
            Phase::Idle => self.advance(),
            Phase::Proposed { .. } => self.step_back(user),
            Phase::Announced { waiting, .. } => {
                waiting.remove(&user);
                self.finish_if_ready();
            }
        }
    }

    /// Someone can be added, or a member starts over.
    pub fn key_package(&mut self, user: u64, package: KeyPackage) {
        if !self.present.contains(&user) {
            return;
        }
        let mut waiting = self.arriving.values().chain(self.doubtful.values());
        if self.group.has_key_of(&package) || waiting.any(|other| package.copies(other)) {
            return tracing::debug!("key package not taken: a key of someone else");
        }
        let owed = self.owed.entry(user).or_default();
        *owed = owed.saturating_sub(1);
        if *owed > 0 {
            self.doubtful.insert(user, package);
            return;
        }
        self.doubtful.remove(&user);
        if matches!(self.phase, Phase::Proposed { .. }) {
            // What they were told, or what was told about them, does not hold any more.
            self.step_back(user);
        }
        self.arriving.insert(user, package);
        self.advance();
    }

    /// The first valid commit wins, the others are late.
    pub fn commit(&mut self, user: u64, payload: &[u8]) {
        let Phase::Proposed { to } = &self.phase else { return };
        if !to.contains(&user) || !self.is_heard(to, user) {
            return;
        }
        let first = !self.group.established();
        let accepted = match self.group.commit(user, payload) {
            Ok(accepted) => accepted,
            Err(reason) => return tracing::debug!("commit not taken: {reason}"),
        };
        // 0 stands for a change that needs no answer.
        self.last_transition = self.last_transition % u16::MAX + 1;
        let id = self.last_transition;
        let mut told = if first { BTreeSet::from([user]) } else { to.clone() };
        let commit: Arc<[u8]> = accepted.commit.into();
        for member in &told {
            self.out.push((*member, Outgoing::Commit { transition: id, commit: commit.clone() }));
        }
        if first {
            // Whoever makes the group is in it, even if they had lost the former one.
            self.lost.remove(&user);
        }
        for (newcomer, welcome) in accepted.welcomes {
            self.lost.remove(&newcomer);
            told.insert(newcomer);
            self.out.push((newcomer, Outgoing::Welcome { transition: id, welcome }));
        }
        self.phase = Phase::Announced { id, author: user, waiting: told.clone(), told, refused: BTreeSet::new() };
        self.wait(READY_WITHIN);
    }

    pub fn ready(&mut self, user: u64, transition: u16) {
        if let Phase::Announced { id, waiting, .. } = &mut self.phase
            && *id == transition
        {
            waiting.remove(&user);
            self.finish_if_ready();
        }
    }

    /// Someone could not use a commit or a welcome. Once they said they were ready it only means
    /// that they cannot decrypt, which accuses nobody. Another key package follows either way.
    pub fn invalid(&mut self, user: u64, transition: u16) {
        if !self.present.contains(&user) {
            return;
        }
        self.lost.insert(user);
        *self.owed.entry(user).or_default() += 1;
        if let Phase::Announced { id, author, waiting, refused, .. } = &mut self.phase
            && *id == transition
            && waiting.remove(&user)
        {
            if user != *author {
                refused.insert(user);
            }
            self.finish_if_ready();
        }
    }

    pub fn expire(&mut self, timer: Timer) {
        if self.turn != Some(timer.turn) {
            return;
        }
        match &self.phase {
            Phase::Idle => {
                // What they still owed will not come.
                self.turn = None;
                self.gathering = false;
                self.owed.clear();
                self.arriving.append(&mut self.doubtful);
                self.advance();
            }
            Phase::Announced { .. } => self.finish(),
            Phase::Proposed { to } => {
                // Whoever was not listened to may have been the only one to answer.
                let silent: Vec<u64> = to.iter().copied().filter(|u| self.is_heard(to, *u)).collect();
                self.blame(&silent);
                self.spared = None;
                self.failures += 1;
                self.start_over();
            }
        }
    }

    // ---- What follows -----------------------------------------------------

    fn fault(&self, user: u64) -> u32 {
        self.faults.get(&user).copied().unwrap_or(0)
    }

    fn blame(&mut self, users: &[u64]) {
        let last = self.faults.values().max().copied().unwrap_or(0).saturating_add(1);
        self.faults.extend(users.iter().map(|user| (*user, last)));
    }

    /// Whether a commit of `user` may be taken, among those who were asked for one.
    fn is_heard(&self, to: &BTreeSet<u64>, user: u64) -> bool {
        let rank = |u: u64| (self.spared == Some(u), self.fault(u));
        to.iter().all(|other| rank(user) <= rank(*other))
    }

    /// During a round, `user` left or starts over: they commit nothing, and are not added.
    fn step_back(&mut self, user: u64) {
        let Phase::Proposed { to } = &mut self.phase else { return };
        to.remove(&user);
        if let Some(list) = self.group.withdraw(user) {
            let list: Arc<[u8]> = list.into();
            for other in to.iter() {
                self.out.push((*other, Outgoing::Proposals { revoke: true, list: list.clone() }));
            }
        }
        if to.iter().any(|u| self.group.concerns(*u)) {
            return;
        }
        // Nobody is left to commit, or there is nothing left to.
        self.idle();
        for package in self.group.take_open() {
            self.arriving.insert(package.user(), package);
        }
        self.advance();
    }

    fn idle(&mut self) {
        self.phase = Phase::Idle;
        self.turn = None;
    }

    /// Whether a new group waits for someone.
    fn is_waiting(&self) -> bool {
        self.gathering && !self.arriving.is_empty() && self.arriving.len() < self.present.len()
    }

    /// Proposes everything that waited, unless a change is going on.
    fn advance(&mut self) {
        if !matches!(self.phase, Phase::Idle) || self.is_waiting() {
            return;
        }
        // It waited for a doubtful key package: another round comes first.
        self.turn = None;
        let gone = |u: &u64| !self.present.contains(u) || self.arriving.contains_key(u);
        let leaving: Vec<u64> = self.group.members().filter(gone).collect();
        let mut to: BTreeSet<u64> = self.group.members().filter(|u| !gone(u) && !self.lost.contains(u)).collect();
        if to.is_empty() {
            // No group yet, or none of its members can go on.
            self.group.restart();
            if self.arriving.len() < 2 {
                return;
            }
            to = self.arriving.keys().copied().collect();
        } else if leaving.is_empty() && self.arriving.is_empty() {
            return;
        }
        let arriving = std::mem::take(&mut self.arriving).into_values().collect();
        let leaving = if self.group.established() { leaving } else { Vec::new() };
        if let Err(reason) = self.group.propose(&leaving, arriving) {
            return tracing::error!("cannot change the encryption group: {reason}");
        }
        if self.group.is_settled() {
            return;
        }
        for user in &to {
            let list = self.group.proposals_for(*user).into();
            self.out.push((*user, Outgoing::Proposals { revoke: false, list }));
        }
        self.gathering = false;
        self.phase = Phase::Proposed { to };
        self.wait(COMMIT_WITHIN * (1 << self.failures.min(MAX_DOUBLINGS)));
    }

    fn finish_if_ready(&mut self) {
        if matches!(&self.phase, Phase::Announced { waiting, .. } if waiting.is_empty()) {
            self.finish();
        }
    }

    /// Everybody uses the new keys from now on.
    fn finish(&mut self) {
        let Some((author, others, refused)) = self.execute() else { return };
        let believed = || refused.iter().all(|user| self.fault(*user) <= self.fault(author));
        if refused.is_empty() {
            self.spared = None;
            self.failures = 0;
        } else if refused.len() * 2 > others || refused.len() * 2 == others && believed() {
            self.blame(&[author]);
            return self.start_over();
        } else {
            // Those who refused it come back by themselves. The author may have wanted only them out.
            self.spared = Some(author);
        }
        self.advance();
    }

    /// Ends an announced change, which always happens once it was announced. Returns its author,
    /// how many others were told, and those of them who refused it.
    fn execute(&mut self) -> Option<(u64, usize, BTreeSet<u64>)> {
        let Phase::Announced { id, author, told, refused, .. } = std::mem::replace(&mut self.phase, Phase::Idle) else {
            return None;
        };
        self.turn = None;
        let there = told.iter().filter(|u| self.present.contains(u));
        for user in there.clone() {
            let execute = ServerMessage::ExecuteTransition(Transition { transition_id: id });
            self.out.push((*user, Outgoing::Json(execute)));
            self.equipped.push(*user);
        }
        Some((author, there.filter(|u| **u != author).count(), refused))
    }

    /// A new group for all: each one sends another key package.
    fn start_over(&mut self) {
        self.idle();
        self.group.restart();
        self.arriving.clear();
        self.doubtful.clear();
        self.lost.clear();
        self.gathering = true;
        for user in &self.present {
            *self.owed.entry(*user).or_default() += 1;
            let epoch = PrepareEpoch { protocol_version: DAVE_VERSION, epoch: 1, transition_id: None };
            self.out.push((*user, Outgoing::Json(ServerMessage::PrepareEpoch(epoch))));
        }
    }

    /// One person is left at most: no group to keep, and nobody to wait for.
    fn alone(&mut self) {
        self.execute();
        self.failures = 0;
        self.start_over();
        self.gathering = false;
        for user in &self.present {
            let now = PrepareTransition { transition_id: 0, protocol_version: DAVE_VERSION };
            self.out.push((*user, Outgoing::Json(ServerMessage::PrepareTransition(now))));
        }
    }
}

#[cfg(test)]
mod tests;
