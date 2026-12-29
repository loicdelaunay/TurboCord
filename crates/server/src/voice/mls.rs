//! The group behind the end-to-end encryption of a call (MLS, as DAVE uses it), seen from the
//! server: it proposes who arrives and who leaves, and one of the members commits. It holds no
//! key of the group, so it cannot listen, nor check everything a commit says: the members do.
//!
//! What is read here comes from strangers: every reader answers an error, none can panic.

use aws_lc_rs::{
    digest::{SHA256, digest},
    rand::SystemRandom,
    signature::{
        ECDSA_P256_SHA256_ASN1, ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair, ParsedPublicKey,
        UnparsedPublicKey,
    },
};

/// Why a message was not taken. It names no one, and goes to the log at most.
pub type Read<T> = Result<T, &'static str>;

/// They weigh 300 to 400 bytes, and are repeated to everyone.
const MAX_KEY_PACKAGE: usize = 2048;

// Values of the MLS standard (RFC 9420).
const MLS_10: u16 = 1;
const PUBLIC_MESSAGE: u16 = 1;
/// DHKEM P-256, AES-128-GCM, SHA-256, ECDSA P-256: the only one of DAVE v1.
const CIPHERSUITE: u16 = 2;
const BASIC_CREDENTIAL: u16 = 1;

/// Adds a vector, after its length on 1, 2 or 4 bytes.
fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    match bytes.len() {
        n @ 0..64 => out.push(n as u8),
        n @ 64..0x4000 => out.extend((n as u16 | 0x4000).to_be_bytes()),
        n => out.extend((n as u32 | 0x8000_0000).to_be_bytes()),
    }
    out.extend(bytes);
}

/// What remains to be read.
#[derive(Clone, Copy)]
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn array<const N: usize>(&mut self) -> Read<[u8; N]> {
        let (value, rest) = self.0.split_first_chunk().ok_or("cut short")?;
        self.0 = rest;
        Ok(*value)
    }

    fn u8(&mut self) -> Read<u8> {
        self.array().map(|[b]| b)
    }

    fn u16(&mut self) -> Read<u16> {
        self.array().map(u16::from_be_bytes)
    }

    fn u32(&mut self) -> Read<u32> {
        self.array().map(u32::from_be_bytes)
    }

    fn u64(&mut self) -> Read<u64> {
        self.array().map(u64::from_be_bytes)
    }

    fn vector(&mut self) -> Read<&'a [u8]> {
        let first = *self.0.first().ok_or("cut short")?;
        let length = match first >> 6 {
            0 => u32::from(self.u8()?),
            1 => u32::from(self.u16()? & 0x3FFF),
            2 => self.u32()? & 0x3FFF_FFFF,
            _ => return Err("length"),
        };
        let (value, rest) = self.0.split_at_checked(length as usize).ok_or("cut short")?;
        self.0 = rest;
        Ok(value)
    }

    /// What was read since `start`, a copy of this reader made earlier.
    fn since(&self, start: Self) -> &'a [u8] {
        &start.0[..start.0.len() - self.0.len()]
    }
}

fn labelled(label: &str, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + label.len() + 5);
    put(&mut out, label.as_bytes());
    put(&mut out, content);
    out
}

type Reference = [u8; 32];

fn reference(label: &str, content: &[u8]) -> Reference {
    let mut out = [0; 32];
    out.copy_from_slice(digest(&SHA256, &labelled(label, content)).as_ref());
    out
}

fn check_signature(key: &[u8], label: &str, content: &[u8], signature: &[u8]) -> Read<()> {
    let key = UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key);
    key.verify(&labelled(label, content), signature).map_err(|_| "signature")
}

/// Reads a public key, which must be a point of the curve. Nobody can commit anything in a group
/// where one is not: whoever brought it would silence everybody.
fn point<'a>(r: &mut Reader<'a>) -> Read<&'a [u8]> {
    let key = r.vector()?;
    if key.first() != Some(&4) || ParsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key).is_err() {
        return Err("public key");
    }
    Ok(key)
}

/// Reads a list of numbers on two bytes, where `needed` must be.
fn list(r: &mut Reader, needed: Option<u16>) -> Read<()> {
    let (numbers, rest) = r.vector()?.as_chunks::<2>();
    let found = needed.is_none_or(|n| numbers.contains(&n.to_be_bytes()));
    if rest.is_empty() && found { Ok(()) } else { Err("capabilities") }
}

/// The place of someone in the group.
struct Leaf<'a> {
    encryption_key: &'a [u8],
    signature_key: &'a [u8],
    identity: &'a [u8],
}

impl<'a> Leaf<'a> {
    /// In a key package the signature is checked. In a commit it covers what only members know.
    fn read(r: &mut Reader<'a>, in_key_package: bool) -> Read<Self> {
        let start = *r;
        let encryption_key = point(r)?;
        let signature_key = point(r)?;
        if r.u16()? != BASIC_CREDENTIAL {
            return Err("credential");
        }
        let identity = r.vector()?;
        // Versions, ciphersuites, extensions, proposals and credentials.
        for needed in [Some(MLS_10), Some(CIPHERSUITE), None, None, Some(BASIC_CREDENTIAL)] {
            list(r, needed)?;
        }
        match r.u8()? {
            // DAVE wants them to last for ever, a clock being no reason to lose a call.
            1 if in_key_package => {
                if (r.u64()?, r.u64()?) != (0, u64::MAX) {
                    return Err("lifetime");
                }
            }
            3 if !in_key_package => _ = r.vector()?, // hash of the parent
            _ => return Err("source of a leaf"),
        }
        if !r.vector()?.is_empty() {
            return Err("extensions of a leaf");
        }
        let signed = r.since(start);
        let signature = r.vector()?;
        if in_key_package {
            check_signature(signature_key, "MLS 1.0 LeafNodeTBS", signed, signature)?;
        }
        Ok(Self { encryption_key, signature_key, identity })
    }
}

/// What someone sends to be added to a group. Checked, and theirs.
#[derive(Clone)]
pub struct KeyPackage {
    user: u64,
    bytes: Box<[u8]>,
    reference: Reference,
    /// For the welcome.
    init_key: Box<[u8]>,
    encryption_key: Box<[u8]>,
    signature_key: Box<[u8]>,
}

impl KeyPackage {
    pub fn user(&self) -> u64 {
        self.user
    }

    fn has_key(&self, key: &[u8]) -> bool {
        [&self.init_key, &self.encryption_key, &self.signature_key].into_iter().any(|own| **own == *key)
    }

    /// Whether it repeats a key of someone else. Members refuse to have both.
    pub fn copies(&self, other: &Self) -> bool {
        let keys = [&other.init_key, &other.encryption_key, &other.signature_key];
        self.user != other.user && keys.into_iter().any(|key| self.has_key(key))
    }

    pub fn read(user: u64, bytes: &[u8]) -> Read<Self> {
        if bytes.len() > MAX_KEY_PACKAGE {
            return Err("size of a key package");
        }
        let start = Reader(bytes);
        let mut r = start;
        if (r.u16()?, r.u16()?) != (MLS_10, CIPHERSUITE) {
            return Err("ciphersuite");
        }
        let init_key = point(&mut r)?;
        let leaf = Leaf::read(&mut r, true)?;
        if init_key == leaf.encryption_key {
            return Err("one key for two uses");
        }
        if leaf.identity != user.to_be_bytes() {
            return Err("identity of someone else");
        }
        if !r.vector()?.is_empty() {
            return Err("extensions of a key package");
        }
        let signed = r.since(start);
        let signature = r.vector()?;
        if !r.0.is_empty() {
            return Err("something after a key package");
        }
        check_signature(leaf.signature_key, "MLS 1.0 KeyPackageTBS", signed, signature)?;
        Ok(Self {
            user,
            bytes: bytes.into(),
            reference: reference("MLS 1.0 KeyPackage Reference", bytes),
            init_key: init_key.into(),
            encryption_key: leaf.encryption_key.into(),
            signature_key: leaf.signature_key.into(),
        })
    }
}

#[derive(Clone)]
struct Member {
    user: u64,
    encryption_key: Box<[u8]>,
    signature_key: Box<[u8]>,
    /// Where they sit in the tree. Someone new takes the first free place.
    leaf: u32,
}

impl Member {
    fn new(package: &KeyPackage, leaf: u32) -> Self {
        let (encryption_key, signature_key) = (package.encryption_key.clone(), package.signature_key.clone());
        Self { user: package.user, encryption_key, signature_key, leaf }
    }
}

#[derive(Clone)]
enum Change {
    Add(KeyPackage),
    Remove(u32),
}

#[derive(Clone)]
struct Proposal {
    reference: Reference,
    message: Vec<u8>,
    change: Change,
}

impl Proposal {
    fn adds(&self, user: u64) -> bool {
        matches!(&self.change, Change::Add(package) if package.user == user)
    }
}

/// A commit that was accepted, and what each of those who arrive must receive.
pub struct Accepted {
    pub commit: Box<[u8]>,
    pub welcomes: Vec<(u64, Vec<u8>)>,
}

pub struct Group {
    key: EcdsaKeyPair,
    id: [u8; 8],
    /// 0 until a first commit: there is no group yet, each one prepares their own.
    epoch: u64,
    members: Vec<Member>,
    /// What the next commit must contain, no more and no less.
    open: Vec<Proposal>,
}

impl Group {
    /// `None` if the system cannot make a key.
    pub fn new(id: u64) -> Option<Self> {
        let key = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).ok()?;
        Some(Self { key, id: id.to_be_bytes(), epoch: 0, members: Vec::new(), open: Vec::new() })
    }

    /// Who may propose changes without being a member: the server.
    pub fn external_sender(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, self.key.public_key().as_ref());
        out.extend(BASIC_CREDENTIAL.to_be_bytes());
        put(&mut out, b"turbocord");
        out
    }

    pub fn established(&self) -> bool {
        self.epoch > 0
    }

    pub fn members(&self) -> impl Iterator<Item = u64> {
        self.members.iter().map(|m| m.user)
    }

    /// Forgets the group, not the key of the server.
    pub fn restart(&mut self) {
        self.epoch = 0;
        self.members.clear();
        self.open.clear();
    }

    /// Closes the round without a commit, and gives the key packages back.
    pub fn take_open(&mut self) -> Vec<KeyPackage> {
        let package = |p: Proposal| if let Change::Add(package) = p.change { Some(package) } else { None };
        std::mem::take(&mut self.open).into_iter().filter_map(package).collect()
    }

    /// Whether a key package repeats a key of someone else, member or about to be.
    pub fn has_key_of(&self, package: &KeyPackage) -> bool {
        let held = |m: &Member| {
            m.user != package.user && (package.has_key(&m.encryption_key) || package.has_key(&m.signature_key))
        };
        let open = |p: &Proposal| matches!(&p.change, Change::Add(other) if package.copies(other));
        self.members.iter().any(held) || self.open.iter().any(open)
    }

    /// Whether nothing is to be committed.
    pub fn is_settled(&self) -> bool {
        self.open.is_empty()
    }

    /// Opens a round: those who leave, then those who arrive. Nothing else may be open. Whoever
    /// arrives with a key of someone else is left out.
    pub fn propose(&mut self, leaving: &[u64], arriving: Vec<KeyPackage>) -> Read<()> {
        let leaves: Vec<u32> = self.members.iter().filter(|m| leaving.contains(&m.user)).map(|m| m.leaf).collect();
        for leaf in leaves {
            let body = [&[0, 3][..], &leaf.to_be_bytes()].concat();
            self.open_proposal(&body, Change::Remove(leaf))?;
        }
        for package in arriving {
            // A member may have taken it since it was received.
            if self.has_key_of(&package) {
                continue;
            }
            let body = [&[0, 1][..], &package.bytes].concat();
            self.open_proposal(&body, Change::Add(package))?;
        }
        Ok(())
    }

    fn open_proposal(&mut self, body: &[u8], change: Change) -> Read<()> {
        let mut message = Vec::with_capacity(body.len() + 128);
        message.extend(MLS_10.to_be_bytes());
        message.extend(PUBLIC_MESSAGE.to_be_bytes());
        put(&mut message, &self.id);
        message.extend(self.epoch.to_be_bytes());
        message.push(2); // from outside of the group...
        message.extend([0; 4]); // ...by the first of those allowed to
        put(&mut message, &[]);
        message.push(2); // a proposal
        message.extend(body);
        let signed = labelled("MLS 1.0 FramedContentTBS", &message);
        let signature = self.key.sign(&SystemRandom::new(), &signed).map_err(|_| "cannot sign")?;
        put(&mut message, signature.as_ref());
        // The version is not part of it.
        let reference = reference("MLS 1.0 Proposal Reference", &message[2..]);
        self.open.push(Proposal { reference, message, change });
        Ok(())
    }

    /// The open proposals, for one of those who may commit them. Nobody is told to add
    /// themselves.
    pub fn proposals_for(&self, user: u64) -> Vec<u8> {
        let all: Vec<u8> = self.open.iter().filter(|p| !p.adds(user)).flat_map(|p| &p.message).copied().collect();
        let mut out = Vec::with_capacity(all.len() + 4);
        put(&mut out, &all);
        out
    }

    /// Whether anything remains to be committed by `user`.
    pub fn concerns(&self, user: u64) -> bool {
        self.open.iter().any(|p| !p.adds(user))
    }

    /// Takes back the arrival of `user`, if it is open. Returns what to tell those who know of it.
    pub fn withdraw(&mut self, user: u64) -> Option<Vec<u8>> {
        let at = self.open.iter().position(|p| p.adds(user))?;
        let (mut references, mut out) = (Vec::new(), Vec::new());
        put(&mut references, &self.open.remove(at).reference);
        put(&mut out, &references);
        Some(out)
    }

    /// A commit of `user`, followed by the welcome of those who arrive. Nothing changes unless it
    /// is accepted. The tags that prove its author knows the keys cannot be checked from here.
    pub fn commit(&mut self, user: u64, payload: &[u8]) -> Read<Accepted> {
        let mut r = Reader(payload);
        if (r.u16()?, r.u16()?) != (MLS_10, PUBLIC_MESSAGE) {
            return Err("not a public message");
        }
        if (r.vector()?, r.u64()?) != (&self.id[..], self.epoch) {
            return Err("another epoch");
        }
        if r.u8()? != 1 {
            return Err("not from a member");
        }
        let leaf = r.u32()?;
        r.vector()?;
        if r.u8()? != 3 {
            return Err("not a commit");
        }
        // Whoever commits first makes the group, with themselves in the first place.
        let author = if self.established() {
            self.members.iter().find(|m| m.user == user).cloned()
        } else {
            self.open.iter().find_map(|p| match &p.change {
                Change::Add(package) if package.user == user => Some(Member::new(package, 0)),
                _ => None,
            })
        };
        let mut author = author.ok_or("not a member")?;
        if author.leaf != leaf {
            return Err("place of someone else");
        }

        let mut named = Reader(r.vector()?);
        let mut references: Vec<&[u8]> = Vec::new();
        while !named.0.is_empty() {
            if named.u8()? != 2 {
                return Err("a proposal of their own");
            }
            references.push(named.vector()?);
            if references.len() > self.open.len() {
                return Err("not the open proposals");
            }
        }
        let expected = self.open.iter().filter(|p| self.established() || !p.adds(user));
        let count = expected.clone().filter(|p| references.contains(&&p.reference[..])).count();
        if count == 0 || count != references.len() || count != expected.clone().count() {
            return Err("not the open proposals");
        }
        // In the order of the commit, which decides on places.
        let chosen: Vec<_> = references.iter().filter_map(|r| self.open.iter().find(|p| p.reference == **r)).collect();
        match r.u8()? {
            0 => {}
            1 => {
                let new = Leaf::read(&mut r, false)?;
                if new.signature_key != &author.signature_key[..] || new.identity != user.to_be_bytes() {
                    return Err("changes who they are");
                }
                author.encryption_key = new.encryption_key.into();
                // Members only check the part of the path that they share with the author.
                let mut path = Reader(r.vector()?);
                while !path.0.is_empty() {
                    point(&mut path)?;
                    path.vector()?;
                }
            }
            _ => return Err("path"),
        }
        for _ in 0..3 {
            r.vector()?; // signature and tags: for the members to check
        }
        let commit = r.since(Reader(payload));

        let mut members = self.members.clone();
        match members.iter_mut().find(|m| m.user == user) {
            Some(member) => *member = author,
            None => members.push(author),
        }
        for proposal in &chosen {
            if let Change::Remove(leaf) = proposal.change {
                members.retain(|m| m.leaf != leaf);
            }
        }
        let mut arriving = Vec::new();
        for proposal in &chosen {
            if let Change::Add(package) = &proposal.change {
                let taken = |leaf: &u32| members.iter().any(|m| m.leaf == *leaf);
                let leaf = (0..u32::MAX).find(|leaf| !taken(leaf)).ok_or("full")?;
                members.push(Member::new(package, leaf));
                arriving.push(package);
            }
        }
        let welcomes = welcomes(r, &arriving)?;
        self.members = members;
        self.open.clear();
        self.epoch += 1;
        Ok(Accepted { commit: commit.into(), welcomes })
    }
}

/// Cuts a welcome into parts, for each one who arrives to get what is for them alone.
fn welcomes(mut r: Reader, arriving: &[&KeyPackage]) -> Read<Vec<(u64, Vec<u8>)>> {
    if arriving.is_empty() {
        return if r.0.is_empty() { Ok(Vec::new()) } else { Err("a welcome for nobody") };
    }
    let suite = r.u16()?;
    let mut list = Reader(r.vector()?);
    let info = r.vector()?;
    if suite != CIPHERSUITE || !r.0.is_empty() {
        return Err("welcome");
    }
    let mut secrets = Vec::new();
    while !list.0.is_empty() && secrets.len() <= arriving.len() {
        let start = list;
        let reference = list.vector()?;
        list.vector()?;
        list.vector()?;
        secrets.push((reference, list.since(start)));
    }
    let part = |package: &&KeyPackage| {
        let (_, secret) = secrets.iter().find(|s| s.0 == package.reference).ok_or("someone is not welcomed")?;
        let mut out = Vec::with_capacity(secret.len() + info.len() + 10);
        out.extend(suite.to_be_bytes());
        put(&mut out, secret);
        put(&mut out, info);
        Ok((package.user, out))
    };
    arriving.iter().map(part).collect()
}

/// Key packages made by hand: the library refuses to make bad ones.
#[cfg(test)]
pub(super) mod forged {
    use super::*;

    pub fn pair() -> EcdsaKeyPair {
        EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap()
    }

    pub struct Forged {
        pub init: Vec<u8>,
        pub encryption: Vec<u8>,
        pub signature: Vec<u8>,
        /// Versions, ciphersuites, extensions, proposals, credentials.
        pub capabilities: [Vec<u8>; 5],
    }

    impl Forged {
        /// Nothing wrong yet. `own` signs.
        pub fn new(own: &EcdsaKeyPair) -> Self {
            Self {
                init: pair().public_key().as_ref().to_vec(),
                encryption: pair().public_key().as_ref().to_vec(),
                signature: own.public_key().as_ref().to_vec(),
                capabilities: [vec![0, 1], vec![0, 2], vec![], vec![], vec![0, 1]],
            }
        }

        pub fn write(&self, user: u64, own: &EcdsaKeyPair) -> Vec<u8> {
            let sign = |label: &str, out: &mut Vec<u8>, from: usize| {
                let signature = own.sign(&SystemRandom::new(), &labelled(label, &out[from..])).unwrap();
                put(out, signature.as_ref());
            };
            let mut out = vec![0, 1, 0, 2];
            put(&mut out, &self.init);
            let leaf = out.len();
            put(&mut out, &self.encryption);
            put(&mut out, &self.signature);
            out.extend([0, 1]);
            put(&mut out, &user.to_be_bytes());
            self.capabilities.iter().for_each(|list| put(&mut out, list));
            out.push(1);
            out.extend([[0; 8], [0xFF; 8]].concat());
            put(&mut out, &[]);
            sign("MLS 1.0 LeafNodeTBS", &mut out, leaf);
            put(&mut out, &[]);
            sign("MLS 1.0 KeyPackageTBS", &mut out, 0);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::forged::{Forged, pair};
    use super::*;
    use davey::{DaveSession, ProposalsOperationType::APPEND};
    use std::num::NonZeroU16;

    /// Damaged commits and key packages, always the same ones, given to a group that waits for a
    /// commit. More of them in a release, where nothing slows the reading down.
    #[test]
    fn readers_survive_anything() {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut random = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 16) as usize % n.max(1)
        };
        let mut group = Group::new(7).unwrap();
        let mut client = |user: u64| {
            let mut session = DaveSession::new(NonZeroU16::MIN, user, 7, None).unwrap();
            session.set_external_sender(&group.external_sender()).unwrap();
            let package = session.create_key_package().unwrap();
            (user, session, package)
        };
        let mut people: Vec<_> = (1..=4).map(&mut client).collect();
        let read = |c: &(u64, DaveSession, Vec<u8>)| KeyPackage::read(c.0, &c.2).unwrap();
        let commit = |group: &Group, c: &mut (u64, DaveSession, Vec<u8>)| {
            let made = c.1.process_proposals(APPEND, &group.proposals_for(c.0), None).unwrap().unwrap();
            [made.commit, made.welcome.unwrap_or_default()].concat()
        };
        group.propose(&[], people[..3].iter().map(read).collect()).unwrap();
        let first = commit(&group, &mut people[0]);
        let accepted = group.commit(1, &first).unwrap();
        assert!(people[0].1.process_commit(&accepted.commit).unwrap());
        group.propose(&[2], vec![read(&people[3])]).unwrap();
        let second = commit(&group, &mut people[0]);
        let examples = [(1, second), (1, first), (1, people[0].2.clone()), (4, people[3].2.clone())];
        let waiting = |group: &Group| (group.epoch, group.members.clone(), group.open.clone());
        let saved = waiting(&group);

        let mut taken = 0;
        for _ in 0..if cfg!(debug_assertions) { 40_000 } else { 2_000_000 } {
            let (user, mut bytes) = examples[random(examples.len())].clone();
            for _ in 0..=random(4) {
                let at = random(bytes.len());
                match random(6) {
                    0 => bytes.truncate(at),
                    1 => bytes.insert(at, random(256) as u8),
                    2 if !bytes.is_empty() => bytes[at] = [0, 0x3F, 0x40, 0x7F, 0x80, 0xBF, 0xC0, 0xFF][random(8)],
                    3 => bytes.extend((0..random(20)).map(|i| i as u8)),
                    4 if !bytes.is_empty() => _ = bytes.remove(at),
                    _ if !bytes.is_empty() => bytes[at] ^= 1 << random(8),
                    _ => {}
                }
            }
            let _ = KeyPackage::read(user, &bytes);
            // Damaged where only members can see it.
            if group.commit(user, &bytes).is_ok() {
                taken += 1;
                (group.epoch, group.members, group.open) = saved.clone();
            }
        }
        assert!(taken > 0);
        // Nothing of all this changed what it waits for.
        let accepted = group.commit(1, &examples[0].1).unwrap();
        assert_eq!(accepted.welcomes.len(), 1);
        assert_eq!(group.members().collect::<Vec<_>>(), [1, 3, 4]);
    }

    /// Bad keys under good signatures: whatever is proposed to the members, they have to be able to
    /// commit it. Otherwise whoever sends such a key package keeps everybody else out of the call.
    #[test]
    fn a_key_package_that_nobody_could_add_is_refused() {
        let own = pair();
        let good = || Forged::new(&own);
        let mut compressed = own.public_key().as_ref()[..33].to_vec();
        compressed[0] = 2 + (own.public_key().as_ref()[64] & 1);
        let nowhere = [&[4][..], &[0xAA; 64]].concat();

        // Two people in a call, and a third who arrives.
        let mut group = Group::new(7).unwrap();
        let client = |user: u64| {
            let mut session = DaveSession::new(NonZeroU16::MIN, user, 7, None).unwrap();
            session.set_external_sender(&group.external_sender()).unwrap();
            let package = KeyPackage::read(user, &session.create_key_package().unwrap()).unwrap();
            (session, package)
        };
        let ((mut a, pa), (_, pb), (_, pc)) = (client(1), client(2), client(3));
        let key_of = |package: &KeyPackage, after: usize| {
            let mut r = Reader(&package.bytes[4..]);
            (0..after).for_each(|_| _ = r.vector().unwrap());
            r.vector().unwrap().to_vec()
        };
        // Of a member, and of someone who arrives at the same time.
        let (init, taken) = (key_of(&pc, 0), [key_of(&pb, 1), key_of(&pc, 1)]);
        group.propose(&[], vec![pa, pb]).unwrap();
        let made = a.process_proposals(APPEND, &group.proposals_for(1), None).unwrap().unwrap();
        let first = group.commit(1, &[made.commit, made.welcome.unwrap()].concat()).unwrap();
        assert!(a.process_commit(&first.commit).unwrap());

        let list = |place: usize, value: Vec<u8>| {
            let mut forged = good();
            forged.capabilities[place] = value;
            forged
        };
        let same = pair().public_key().as_ref().to_vec();
        let cases = [
            ("fine", good()),
            ("no init key", Forged { init: vec![], ..good() }),
            ("an init key that is no point", Forged { init: nowhere.clone(), ..good() }),
            ("no encryption key", Forged { encryption: vec![], ..good() }),
            ("an encryption key that is no point", Forged { encryption: nowhere, ..good() }),
            ("a compressed signature key", Forged { signature: compressed, ..good() }),
            ("one key for two uses", Forged { init: same.clone(), encryption: same, ..good() }),
            ("the init key of someone else", Forged { init, ..good() }),
            ("the encryption key of a member", Forged { encryption: taken[0].clone(), ..good() }),
            ("the encryption key of someone else", Forged { encryption: taken[1].clone(), ..good() }),
            ("no version", list(0, vec![])),
            ("another version", list(0, vec![0, 9])),
            ("half a version", list(0, vec![0, 1, 0])),
            ("no ciphersuite", list(1, vec![])),
            ("half a ciphersuite", list(1, vec![0, 2, 0])),
            ("half an extension", list(2, vec![1])),
            ("half a proposal", list(3, vec![1])),
            ("no credential", list(4, vec![])),
            ("half a credential", list(4, vec![0, 1, 0])),
            ("much more", list(2, [0xAB; 1500].to_vec())),
        ];
        let mut stuck = Vec::new();
        for (name, forged) in cases {
            let Ok(package) = KeyPackage::read(9, &forged.write(9, &own)) else {
                assert_ne!(name, "fine");
                continue;
            };
            group.propose(&[], vec![pc.clone(), package]).unwrap();
            if let Err(e) = a.process_proposals(APPEND, &group.proposals_for(1), None) {
                stuck.push(format!("{name}: {e:?}"));
            }
            // As if nothing had been said.
            let open = std::mem::take(&mut group.open);
            let mut references = Vec::new();
            for proposal in &open {
                put(&mut references, &proposal.reference);
            }
            for proposal in &open {
                let (mut one, mut out) = (Vec::new(), Vec::new());
                put(&mut one, &proposal.reference);
                put(&mut out, &one);
                let _ = a.process_proposals(davey::ProposalsOperationType::REVOKE, &out, None);
            }
        }
        assert!(stuck.is_empty(), "the group is stuck: {stuck:#?}");
    }

    #[test]
    fn lengths_take_one_two_or_four_bytes() {
        for length in [0, 1, 63, 64, 0x3FFF, 0x4000, 70_000] {
            let mut out = Vec::new();
            put(&mut out, &vec![5; length]);
            assert_eq!(Reader(&out).vector().unwrap().len(), length);
            assert!(Reader(&out[..out.len() - 1]).vector().is_err());
        }
        assert!(Reader(&[0xC0, 0, 0, 0, 0, 0, 0, 0]).vector().is_err());
        assert!(Reader(&[0xBF, 0xFF, 0xFF, 0xFF, 1]).vector().is_err());
    }
}
