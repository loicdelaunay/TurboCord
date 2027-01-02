//! Rate limits, as one "theoretical arrival time" per key (GCRA).

use crate::error::{Error, Limited, Result};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    hash::{BuildHasher, Hash, RandomState},
    net::IpAddr,
    time::{Duration, Instant},
};

/// `burst` actions at once, then one every `per / burst`.
#[derive(Clone, Copy)]
pub struct Rule {
    class: u8,
    burst: u32,
    per: Duration,
    global: bool,
}

const fn rule(class: u8, burst: u32, secs: u64) -> Rule {
    Rule { class, burst, per: Duration::from_secs(secs), global: false }
}

/// Everything from one address, before any authentication.
pub const ADDRESS: Rule = Rule { global: true, ..rule(0, 200, 4) };
pub const ACCOUNT: Rule = Rule { global: true, ..rule(1, 50, 1) };
pub const LOGIN_ADDRESS: Rule = rule(2, 10, 600);
/// Whatever the address, so that a password cannot be guessed from many. Far above
/// what one address may try: alone, it must not keep the owner of the account out.
pub const LOGIN_NAME: Rule = rule(3, 100, 600);
pub const REGISTER: Rule = rule(4, 10, 3600);
pub const INVITE_LOOKUP: Rule = rule(5, 20, 60);
pub const CONNECT: Rule = rule(6, 30, 60);
pub const MESSAGE: Rule = rule(7, 5, 5);
pub const TYPING: Rule = rule(8, 5, 10);
pub const UPLOAD: Rule = rule(9, 20, 20);
pub const FRIEND_REQUEST: Rule = rule(10, 20, 3600);
pub const SEARCH: Rule = rule(11, 10, 10);
pub const PASSWORD: Rule = rule(12, 5, 300);
pub const CREATE_GUILD: Rule = rule(13, 10, 3600);
pub const REACTION: Rule = rule(14, 20, 5);
pub const CREATE_DM: Rule = rule(15, 20, 600);
pub const EXPENSIVE: Rule = rule(16, 20, 60);

/// Codes of a second factor, whatever the address.
pub const MFA: Rule = rule(17, 5, 600);
pub const WEBHOOK: Rule = rule(18, 5, 5);
/// Pictures and files from one address. Apart from the rest, and generous: a client
/// asks for all those of a page at once, and does not ask again when refused.
pub const MEDIA: Rule = rule(19, 1000, 20);

/// WebSockets of calls from one address, where several people may live.
pub const VOICE_CONNECT: Rule = rule(20, 60, 60);
/// Joining, moving, and asking again how to connect: each one changes the keys of a channel.
pub const VOICE_JOIN: Rule = rule(21, 20, 60);
/// Changes of keys said to be impossible to use, and new keys that nobody asked for.
pub const VOICE_REFUSAL: Rule = rule(22, 6, 60);
/// Changes of what someone says of their sound and video: each one is told to all the others, and
/// kept for those who are cut.
pub const VOICE_SHOWN: Rule = rule(23, 60, 30);
/// Calls started in conversations: each one leaves a message there.
pub const CALL: Rule = rule(24, 6, 60);
/// Asking others to come to a call, then one person in particular: a telephone that starts again
/// and again is a way to harass.
pub const RING: Rule = rule(25, 15, 300);
pub const RING_ONE: Rule = rule(26, 4, 120);
/// Sharing a screen, watching one, stopping, pausing.
pub const STREAM: Rule = rule(27, 30, 60);
/// Showing what it looks like.
pub const PREVIEW: Rule = rule(28, 5, 60);
/// The words below the name of a voice channel, which everybody is told.
pub const VOICE_STATUS: Rule = rule(40, 5, 20);

/// Past this many tracked keys, forget the expired ones, then any.
const MAX_KEYS: usize = 50_000;

#[derive(Default)]
pub struct Limiter {
    /// Keyed by a hash: names typed at login are not kept.
    until: Mutex<HashMap<u64, Instant>>,
    hasher: RandomState,
}

impl Limiter {
    pub fn check(&self, rule: Rule, key: impl Hash) -> Result<()> {
        self.check_at(rule, key, Instant::now())
    }

    fn check_at(&self, rule: Rule, key: impl Hash, now: Instant) -> Result<()> {
        let key = self.hasher.hash_one((rule.class, key));
        let step = rule.per / rule.burst;
        let mut until = self.until.lock();
        if until.len() >= MAX_KEYS && !until.contains_key(&key) {
            until.retain(|_, t| *t > now);
            if until.len() >= MAX_KEYS {
                until.clear();
            }
        }
        let slot = until.entry(key).or_insert(now);
        let next = (*slot).max(now) + step;
        let ahead = next - now;
        if ahead > rule.per {
            return Err(Error::RateLimited(Limited {
                after: ahead - rule.per,
                global: rule.global,
                limit: rule.burst,
                code: 0,
            }));
        }
        *slot = next;
        Ok(())
    }
}

/// One subscriber usually owns a whole IPv6 /64.
pub fn address_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.into(),
            None => IpAddr::from((v6.to_bits() >> 64 << 64).to_be_bytes()),
        },
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_then_steady_rate() {
        let l = Limiter::default();
        let (rule, t) = (rule(99, 5, 5), Instant::now());
        for _ in 0..5 {
            l.check_at(rule, "a", t).unwrap();
        }
        let Err(Error::RateLimited(r)) = l.check_at(rule, "a", t) else { panic!("limit not enforced") };
        assert_eq!(r.after, Duration::from_secs(1));
        l.check_at(rule, "b", t).unwrap();
        l.check_at(rule, "a", t + r.after).unwrap();
        assert!(l.check_at(rule, "a", t + r.after).is_err());
    }

    #[test]
    fn neighbours_in_an_ipv6_network_share_a_limit() {
        let key = |s: &str| address_key(s.parse().unwrap());
        assert_eq!(key("2001:db8::1"), key("2001:db8::ffff:1"));
        assert_ne!(key("2001:db8::1"), key("2001:db8:0:1::1"));
        assert_eq!(key("::ffff:10.0.0.1"), key("10.0.0.1"));
    }
}
