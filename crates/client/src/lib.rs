//! REST, gateway and login for one Discord-compatible instance.
//!
//! Everything here is bound to the [`Endpoints`] of a single instance: a
//! [`Rest`] or a [`GatewayHandle`] cannot be pointed at another one, so a token
//! only ever reaches the instance that issued it.

pub mod auth;
mod cdn;
mod endpoints;
mod error;
mod gateway;
mod inspect;
mod rest;
mod tls;
mod token;
mod ws;

pub use cdn::Cdn;
pub use endpoints::{Endpoints, Quirks};
pub use error::{Error, FieldError, MfaChallenge, MfaMethod, Result};
pub use gateway::{
    ChannelUnread, CloseReason, Counters, DropReason, Extra, GatewayEvent, GatewayHandle, GatewayOptions,
    GuildSubscription, InteractionOutcome, MemberRequest, PresenceUpdate, ReadyGuild, Status,
};
pub use inspect::{Direction, Inspector, Record};
pub use rest::*;
pub use token::{Password, Token};

/// What this client calls itself everywhere, official Discord included.
pub const USER_AGENT: &str = concat!("TurboCord/", env!("CARGO_PKG_VERSION"));

/// A uniform number in `0.0..1.0`, to spread retries of many clients.
pub(crate) fn jitter() -> f64 {
    let mut bytes = [0; 4];
    // Without randomness every client retries in step, which is only impolite.
    let _ = aws_lc_rs::rand::fill(&mut bytes);
    f64::from(u32::from_le_bytes(bytes)) / (f64::from(u32::MAX) + 1.0)
}
