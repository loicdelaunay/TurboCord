//! Translations made on this computer: no text leaves it.
//!
//! - [`Packs`]: the models of Mozilla for one language, downloaded when the user asks;
//! - `sandbox`: the engine that runs them, a WebAssembly module without any access;
//! - `markup`: what must come out of a message as it went in;
//! - [`Language::of`]: which language a text is in, or that nobody knows;
//! - [`Translator`]: a thread that exists while there is something to translate.

mod detect;
mod language;
mod markup;
mod packs;
mod sandbox;
mod worker;

pub use language::Language;
pub use packs::{Error, LICENCE, Packs, State};
pub use worker::{Ask, Failure, MAX_CHARS, Translated, Translator};
