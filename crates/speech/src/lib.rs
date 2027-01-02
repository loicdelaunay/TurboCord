//! What is said in a sound, in words, on this computer: no voice leaves it.
//!
//! - [`Packs`]: the models of `tinyasr`, downloaded when one is needed;
//! - [`Listener`]: a thread that exists while there is something to listen to. It finds which language is
//!   spoken, then writes what is said.

mod listener;
mod packs;

pub use listener::{Ask, Failure, Heard, LONGEST, Listener, RATE};
pub use packs::{LICENCE, Language, Need, Packs};
pub use turbocord_packs::{Client, Error, State, no_redirect};
