//! What a server does for the encryption of a call: it signs who comes and goes, and picks the
//! commit that wins. No MLS library and no key of anybody. `turbocord-server` has its own,
//! complete: this one trusts the people of the tests.

use aws_lc_rs::{
    digest::{SHA256, digest},
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair},
};
use std::collections::BTreeMap;

/// Adds a vector of MLS: its length on 1, 2 or 4 bytes, then its content.
pub fn vector(out: &mut Vec<u8>, content: &[u8]) {
    match content.len() {
        n @ 0..64 => out.push(n as u8),
        n @ 64..16384 => out.extend((n as u16 | 0x4000).to_be_bytes()),
        n => out.extend((n as u32 | 0x8000_0000).to_be_bytes()),
    }
    out.extend(content);
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (taken, rest) = self.0.split_at(n);
        self.0 = rest;
        taken
    }

    fn number(&mut self, bytes: usize) -> u64 {
        self.take(bytes).iter().fold(0, |n, byte| n << 8 | u64::from(*byte))
    }

    fn vector(&mut self) -> &'a [u8] {
        let bytes = 1 << (self.0[0] >> 6);
        let length = self.number(bytes) & ((1 << (8 * bytes - 2)) - 1);
        self.take(length as usize)
    }
}

fn labelled(label: &str, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    vector(&mut out, label.as_bytes());
    vector(&mut out, content);
    out
}

fn reference(label: &str, content: &[u8]) -> Vec<u8> {
    digest(&SHA256, &labelled(label, content)).as_ref().to_vec()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Add(u64),
    Remove(u64),
}

struct Proposal {
    reference: Vec<u8>,
    message: Vec<u8>,
    kind: Kind,
}

pub struct Group {
    signer: EcdsaKeyPair,
    id: u64,
    epoch: u64,
    /// The place of each one in the tree.
    leaves: Vec<Option<u64>>,
    packages: BTreeMap<u64, Vec<u8>>,
    proposals: Vec<Proposal>,
}

/// A commit that wins.
pub struct Won {
    pub commit: Vec<u8>,
    /// Those who were there.
    pub members: Vec<u64>,
    pub welcome: Vec<u8>,
    pub added: Vec<u64>,
}

impl Group {
    pub fn new(id: u64) -> Self {
        let signer = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
        Self { signer, id, epoch: 0, leaves: vec![], packages: BTreeMap::new(), proposals: vec![] }
    }

    pub fn external_sender(&self) -> Vec<u8> {
        let mut out = Vec::new();
        vector(&mut out, self.signer.public_key().as_ref());
        out.extend([0, 1]);
        vector(&mut out, b"test");
        out
    }

    pub fn exists(&self) -> bool {
        self.epoch > 0
    }

    pub fn members(&self) -> Vec<u64> {
        self.leaves.iter().flatten().copied().collect()
    }

    pub fn is_open(&self) -> bool {
        !self.proposals.is_empty()
    }

    /// Everybody starts again.
    pub fn reset(&mut self) {
        self.epoch = 0;
        self.leaves.clear();
        self.proposals.clear();
        self.packages.clear();
    }

    fn propose(&mut self, body: &[u8], kind: Kind) {
        // Version, then a public message from the first external sender.
        let mut message = vec![0, 1, 0, 1];
        vector(&mut message, &self.id.to_be_bytes());
        message.extend(self.epoch.to_be_bytes());
        message.push(2);
        message.extend([0; 4]);
        vector(&mut message, b"");
        message.push(2);
        message.extend(body);
        let signed = labelled("MLS 1.0 FramedContentTBS", &message);
        let signature = self.signer.sign(&SystemRandom::new(), &signed).unwrap();
        vector(&mut message, signature.as_ref());
        let reference = reference("MLS 1.0 Proposal Reference", &message[2..]);
        self.proposals.push(Proposal { reference, message, kind });
    }

    pub fn add(&mut self, user: u64, package: &[u8]) {
        self.packages.insert(user, package.to_vec());
        self.propose(&[&[0, 1], package].concat(), Kind::Add(user));
    }

    pub fn remove(&mut self, user: u64) {
        if let Some(leaf) = self.leaves.iter().position(|l| *l == Some(user)) {
            self.propose(&[&[0, 3][..], &(leaf as u32).to_be_bytes()].concat(), Kind::Remove(user));
        }
    }

    /// The list of proposals for someone, who is not told to add themselves.
    pub fn proposals(&self, user: u64) -> Vec<u8> {
        let theirs = self.proposals.iter().filter(|p| p.kind != Kind::Add(user));
        let all: Vec<u8> = theirs.flat_map(|p| p.message.iter().copied()).collect();
        let mut out = Vec::new();
        vector(&mut out, &all);
        out
    }

    /// Withdraws the arrival of someone who left meanwhile. Gives the list to revoke.
    pub fn revoke(&mut self, user: u64) -> Option<Vec<u8>> {
        let at = self.proposals.iter().position(|p| p.kind == Kind::Add(user))?;
        let (mut references, mut out) = (Vec::new(), Vec::new());
        vector(&mut references, &self.proposals.remove(at).reference);
        vector(&mut out, &references);
        Some(out)
    }

    /// The first commit that names exactly the open proposals wins.
    pub fn commit(&mut self, user: u64, bytes: &[u8]) -> Option<Won> {
        let mut r = Reader(bytes);
        assert_eq!(r.take(4), [0, 1, 0, 1], "a public message");
        assert_eq!(r.vector(), self.id.to_be_bytes(), "of this group");
        let epoch = r.number(8);
        assert_eq!(r.number(1), 1, "from a member");
        r.number(4);
        r.vector();
        assert_eq!(r.number(1), 3, "a commit");
        let mut list = Reader(r.vector());
        let mut named = Vec::new();
        while !list.0.is_empty() {
            assert_eq!(list.number(1), 2, "by reference");
            named.push(list.vector());
        }
        if r.number(1) == 1 {
            // The new leaf of the author: key, signature key, credential, capabilities, source,
            // extensions, signature. Then the path.
            r.vector();
            r.vector();
            r.number(2);
            (0..6).for_each(|_| _ = r.vector());
            assert_eq!(r.number(1), 3, "a leaf made for a commit");
            (0..4).for_each(|_| _ = r.vector());
        }
        (0..3).for_each(|_| _ = r.vector());
        let (commit, welcome) = bytes.split_at(bytes.len() - r.0.len());

        let expected = self.proposals.iter().filter(|p| self.exists() || p.kind != Kind::Add(user));
        let expected: Vec<&[u8]> = expected.map(|p| p.reference.as_slice()).collect();
        let same = named.len() == expected.len() && expected.iter().all(|e| named.contains(e));
        if epoch != self.epoch || named.is_empty() || !same {
            return None;
        }
        if !self.exists() {
            self.leaves = vec![Some(user)];
        }
        // In the order of the commit: each arrival takes the first free place.
        let kinds: Vec<Kind> =
            named.iter().map(|n| self.proposals.iter().find(|p| p.reference == *n).unwrap().kind).collect();
        for kind in &kinds {
            if let Kind::Remove(user) = kind {
                self.leaves.iter_mut().filter(|l| **l == Some(*user)).for_each(|l| *l = None);
            }
        }
        let members = self.members();
        let mut added = Vec::new();
        for kind in &kinds {
            if let Kind::Add(user) = kind {
                match self.leaves.iter_mut().find(|l| l.is_none()) {
                    Some(free) => *free = Some(*user),
                    None => self.leaves.push(Some(*user)),
                }
                added.push(*user);
            }
        }
        while self.leaves.last() == Some(&None) {
            self.leaves.pop();
        }
        self.epoch += 1;
        self.proposals.clear();
        Some(Won { commit: commit.to_vec(), members, welcome: welcome.to_vec(), added })
    }
}
