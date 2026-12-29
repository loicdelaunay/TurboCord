//! The end-to-end encryption group of a call (DAVE), around the library that does it.
//!
//! What comes in was written by the server and by strangers. Nothing of it is ever logged.

use davey::{Codec, DaveSession, MediaType, ProposalsOperationType, SigningKeyPair};
use std::{borrow::Cow, collections::BTreeSet, num::NonZeroU16};
use tracing::{Dispatch, dispatcher};
use turbocord_model::voice::{DAVE_VERSION, DaveCommand};

const VERSION: NonZeroU16 = NonZeroU16::new(DAVE_VERSION).expect("a version");
/// Lists of proposals between two changes of the group. Each one costs a signature, and an
/// honest server sends about one per person.
const MAX_PROPOSALS: u32 = 2048;

pub(super) struct Group {
    session: DaveSession,
    user: u64,
    /// Who can read what we send, ourselves included.
    members: BTreeSet<u64>,
    last_transition: u16,
    proposals: u32,
}

/// What to do after a commit or a welcome.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Change {
    /// Not for us.
    Ignored,
    /// In use already.
    Done,
    /// To be announced as ready. In use at the next [`Group::execute`].
    Prepared(u16),
    /// It cannot be used: to be reported, then the group made again.
    Refused(u16),
}

/// The library writes a line for each frame it cannot read, and anybody can send such frames. It
/// also writes the code of the call.
fn quietly<T>(f: impl FnOnce() -> T) -> T {
    dispatcher::with_default(&Dispatch::none(), f)
}

impl Group {
    /// `None` when the system gives no randomness.
    pub fn new(user: u64, group: u64) -> Option<Self> {
        let session = quietly(|| DaveSession::new(VERSION, user, group, None)).ok()?;
        Some(Self { session, user, members: BTreeSet::new(), last_transition: 0, proposals: 0 })
    }

    /// What lets the others add us. Each one serves once.
    pub fn key_package(&mut self) -> Option<DaveCommand<'static>> {
        let package = quietly(|| self.session.create_key_package()).ok()?;
        Some(DaveCommand::KeyPackage(Cow::Owned(package)))
    }

    /// Starts again from nothing. What was agreed before serves until the new group is ready.
    pub fn restart(&mut self) -> Option<DaveCommand<'static>> {
        self.proposals = 0;
        let (user, group) = (self.user, self.session.channel_id());
        quietly(|| self.session.reinit(VERSION, user, group, None::<&SigningKeyPair>)).ok()?;
        self.key_package()
    }

    pub fn external_sender(&mut self, content: &[u8]) {
        if let Err(error) = quietly(|| self.session.set_external_sender(content)) {
            tracing::debug!(%error, "voice server refused by the encryption group");
        }
    }

    /// `known` is everyone the server announced: nobody else may be added. Gives the commit to
    /// send, or an error when there are too many proposals.
    pub fn proposals(&mut self, revoke: bool, list: &[u8], known: &[u64]) -> Result<Option<DaveCommand<'static>>, ()> {
        self.proposals += 1;
        if self.proposals > MAX_PROPOSALS {
            return Err(());
        }
        let kind = if revoke { ProposalsOperationType::REVOKE } else { ProposalsOperationType::APPEND };
        match quietly(|| self.session.process_proposals(kind, list, Some(known))) {
            Ok(made) => Ok(made.map(|made| DaveCommand::commit(&made.commit, made.welcome.as_deref()))),
            Err(error) => {
                // The commit of someone else will say whether it matters.
                tracing::debug!(%error, "proposals refused");
                Ok(None)
            }
        }
    }

    pub fn commit(&mut self, transition: u16, commit: &[u8]) -> Change {
        match quietly(|| self.session.process_commit(commit)) {
            Ok(true) => self.prepare(transition),
            Ok(false) => Change::Ignored,
            Err(error) => {
                tracing::debug!(%error, "commit refused");
                self.refuse(transition)
            }
        }
    }

    pub fn welcome(&mut self, transition: u16, welcome: &[u8], known: &[u64]) -> Change {
        match quietly(|| self.session.process_welcome(welcome, Some(known))) {
            Ok(()) => self.prepare(transition),
            Err(error) => {
                tracing::debug!(%error, "welcome refused");
                self.refuse(transition)
            }
        }
    }

    fn refuse(&mut self, transition: u16) -> Change {
        self.last_transition = transition;
        Change::Refused(transition)
    }

    /// The keys of the others are in use from here, ours from [`Self::execute`].
    pub fn prepare(&mut self, transition: u16) -> Change {
        self.last_transition = transition;
        self.proposals = 0;
        if let Err(error) = quietly(|| self.session.prepare_transition(transition, DAVE_VERSION)) {
            tracing::debug!(%error, "transition refused");
            return Change::Refused(transition);
        }
        if transition == 0 {
            self.renew();
            return Change::Done;
        }
        Change::Prepared(transition)
    }

    /// Whether something changed.
    pub fn execute(&mut self, transition: u16) -> bool {
        let done = quietly(|| self.session.execute_transition(transition)).unwrap_or(false);
        if done {
            self.renew();
        }
        done
    }

    fn renew(&mut self) {
        // A group we are alone in, still to be agreed on, has no key: nobody reads us.
        let everyone = if self.session.can_encrypt() { self.session.get_user_ids() } else { None };
        self.members = everyone.unwrap_or_default().into_iter().collect();
    }

    pub fn last_transition(&self) -> u16 {
        self.last_transition
    }

    pub fn has(&self, user: u64) -> bool {
        self.members.contains(&user)
    }

    pub fn others(&self) -> impl Iterator<Item = u64> {
        self.members.iter().copied().filter(|user| *user != self.user)
    }

    /// 30 digits, once there is someone to compare them with.
    pub fn code(&self) -> Option<String> {
        self.others().next()?;
        self.session.voice_privacy_code().map(str::to_owned)
    }

    /// Whether someone could read what we send.
    pub fn is_ready(&self) -> bool {
        self.session.can_encrypt()
    }

    /// `false` when there is no key, and then nothing may leave.
    pub fn encrypt(&mut self, opus: &[u8], out: &mut Vec<u8>) -> bool {
        self.is_ready() && quietly(|| self.session.encrypt_into(MediaType::AUDIO, Codec::OPUS, opus, out)).is_ok()
    }

    /// A picture. What a relay and a receiver need to cut it and to put it back together stays in
    /// clear: the parameter sets, the first bytes of each slice. `false` also when the library cannot
    /// make one without a start code in what it encrypted, or when there are more than about 15 slices.
    pub fn encrypt_picture(&mut self, h264: &[u8], out: &mut Vec<u8>) -> bool {
        self.is_ready() && quietly(|| self.session.encrypt_into(MediaType::VIDEO, Codec::H264, h264, out)).is_ok()
    }

    /// Only reads people of the group.
    pub fn decrypt<'a>(&mut self, user: u64, frame: &[u8], out: &'a mut Vec<u8>) -> Option<&'a [u8]> {
        self.open(MediaType::AUDIO, user, frame, out)
    }

    pub fn decrypt_picture<'a>(&mut self, user: u64, frame: &[u8], out: &'a mut Vec<u8>) -> Option<&'a [u8]> {
        self.open(MediaType::VIDEO, user, frame, out)
    }

    fn open<'a>(&mut self, kind: MediaType, user: u64, frame: &[u8], out: &'a mut Vec<u8>) -> Option<&'a [u8]> {
        // Clear text is shorter.
        out.clear();
        out.resize(frame.len(), 0);
        let length = quietly(|| self.session.decrypt_into(user, kind, frame, out)).ok()?;
        out.get(..length)
    }
}

#[cfg(test)]
#[path = "../../tests/voice/mls.rs"]
#[allow(dead_code, reason = "the server of the tests uses the rest")]
mod mls;

#[cfg(test)]
mod tests {
    use super::*;

    const ID: u64 = 777;

    /// Someone, and what the server sent them.
    fn person(service: &mls::Group, user: u64) -> (Group, Vec<u8>) {
        let mut group = Group::new(user, ID).unwrap();
        group.external_sender(&service.external_sender());
        let package = group.key_package().unwrap().to_bytes().split_off(1);
        (group, package)
    }

    fn commit(answer: Result<Option<DaveCommand>, ()>) -> Vec<u8> {
        answer.unwrap().expect("a commit").to_bytes().split_off(1)
    }

    /// Two people together, a third who arrives, and all that was said.
    fn meeting() -> (Group, Group, [Vec<u8>; 5]) {
        let mut service = mls::Group::new(ID);
        let ((mut a, pa), (mut b, pb)) = (person(&service, 1), person(&service, 2));
        service.add(1, &pa);
        service.add(2, &pb);
        let made = commit(a.proposals(false, &service.proposals(1), &[1, 2]));
        let won = service.commit(1, &made).unwrap();
        assert_eq!(a.commit(1, &won.commit), Change::Prepared(1));
        assert_eq!(b.welcome(1, &won.welcome, &[1, 2]), Change::Prepared(1));
        assert!(!a.is_ready() && !a.has(2) && a.code().is_none(), "before everybody is ready");
        assert!(a.execute(1) && b.execute(1) && !b.execute(1));
        assert!(a.is_ready() && a.has(2) && a.code().is_some() && a.code() == b.code());

        let (c, pc) = person(&service, 3);
        service.add(3, &pc);
        let proposals = service.proposals(1);
        let made = commit(b.proposals(false, &proposals, &[1, 2, 3]));
        let won = service.commit(2, &made).unwrap();
        (a, c, [service.external_sender(), proposals, won.commit, won.welcome, pc])
    }

    #[test]
    fn nobody_is_added_without_having_been_announced() {
        let (mut a, mut c, [_, proposals, committed, welcome, _]) = meeting();
        assert_eq!(a.proposals(false, &proposals, &[1, 2]).unwrap(), None);
        assert_eq!(a.commit(2, &committed), Change::Refused(2));
        assert_eq!(c.welcome(2, &welcome, &[1, 3]), Change::Refused(2));
        assert_eq!(a.others().collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_group_made_again_keeps_its_voice_meanwhile() {
        let (mut a, ..) = meeting();
        let mut out = Vec::new();
        assert!(a.restart().is_some() && a.encrypt(&[1; 50], &mut out) && a.has(2));
        // Alone from there: nothing leaves any more, silence included.
        assert_eq!(a.prepare(0), Change::Done);
        assert!(!a.encrypt(&[1; 50], &mut out) && !a.encrypt(&turbocord_rtp::SILENCE, &mut out));
        assert!(!a.has(2) && a.code().is_none());
    }

    /// What is read in clear on the way stays so, and the rest does not.
    #[test]
    fn pictures_are_encrypted_around_what_the_relay_reads() {
        use turbocord_rtp::h264;
        let mut service = mls::Group::new(ID);
        let ((mut a, pa), (mut b, pb)) = (person(&service, 1), person(&service, 2));
        service.add(1, &pa);
        service.add(2, &pb);
        let made = commit(a.proposals(false, &service.proposals(1), &[1, 2]));
        let won = service.commit(1, &made).unwrap();
        assert_eq!(
            (a.commit(1, &won.commit), b.welcome(1, &won.welcome, &[1, 2])),
            (Change::Prepared(1), Change::Prepared(1))
        );
        assert!(a.execute(1) && b.execute(1));
        let picture = |slices: usize| {
            let mut out = vec![0, 0, 0, 1, 0x67, 1, 2, 3, 0, 0, 0, 1, 0x68, 4];
            for slice in 0..slices {
                out.extend([0, 0, 0, 1, 0x65, 0xB8]);
                out.extend((0..3000).map(|i| (i * 7 + slice) as u8 | 1));
            }
            out
        };
        let (mut sealed, mut opened) = (Vec::new(), Vec::new());
        for slices in [1, 4, 12] {
            let picture = picture(slices);
            assert!(a.encrypt_picture(&picture, &mut sealed), "{slices} slices");
            assert!(h264::is_whole(&sealed) && !sealed.windows(9).any(|w| *w == picture[60..69]));
            let packets = h264::split(&sealed, h264::MAX_PAYLOAD);
            assert!(h264::begins_whole(&packets[0]));
            let back = h264::join(packets.iter().map(Vec::as_slice), 1 << 20).unwrap();
            assert!(back == sealed);
            assert!(b.decrypt_picture(1, &back, &mut opened) == Some(&picture[..]), "{slices} slices");
        }
        // The list of what is in clear has no room for more.
        assert!(!a.encrypt_picture(&picture(30), &mut sealed));
        assert!(a.encrypt_picture(&picture(1), &mut sealed));
    }

    #[test]
    fn proposals_without_end_are_refused() {
        let (mut a, ..) = meeting();
        assert!((0..MAX_PROPOSALS).all(|_| a.proposals(false, &[], &[]) == Ok(None)));
        assert_eq!(a.proposals(false, &[], &[]), Err(()));
    }

    /// Always the same damage. A panic would end the application.
    #[test]
    fn damaged_messages_are_refused_without_a_panic() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut draw = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 8) as usize % below
        };
        let mut heard = Vec::new();
        for _ in 0..12 {
            let (mut a, mut c, messages) = meeting();
            let mut frame = Vec::new();
            assert!(a.encrypt(&[7; 90], &mut frame));
            for _ in 0..400 {
                let which = draw(messages.len() + 1);
                let mut bad = messages.get(which).unwrap_or(&frame).clone();
                match draw(4) {
                    0 => bad.truncate(draw(bad.len())),
                    1 => bad.extend(vec![0xFF; draw(100)]),
                    _ => (0..1 + draw(3)).for_each(|_| {
                        let at = draw(bad.len());
                        bad[at] = draw(256) as u8;
                    }),
                }
                match which {
                    0 => [&mut a, &mut c].into_iter().for_each(|group| group.external_sender(&bad)),
                    1 => _ = a.proposals(draw(2) == 0, &bad, &[1, 2, 3]),
                    2 => _ = a.commit(2, &bad),
                    3 => _ = c.welcome(2, &bad, &[1, 2, 3]),
                    4 => _ = a.welcome(2, &bad, &[1, 2, 3]),
                    _ => _ = a.decrypt(2, &bad, &mut heard),
                }
            }
        }
    }
}
