//! Runs `engine.wasm`, the engine of Firefox Translations: it has no import, so that it
//! can do nothing but compute, within a memory and a time that end.

use crate::packs::{Error, Model, Packs};
use std::{
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};
use wasmtime::{Config, Engine, Instance, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

/// The largest model takes 125 MB.
const MEMORY: usize = 256 << 20;
/// To read a model.
const LOADING: Duration = Duration::from_secs(20);
/// Before looking whether a call is still wanted. Most end sooner, and what is interrupted
/// has to be loaded again.
const SECOND: Duration = Duration::from_secs(1);

pub(crate) struct Sandbox {
    engine: Engine,
    module: Module,
}

/// Whether nobody waits any more.
pub(crate) type GivenUp<'a> = dyn Fn() -> bool + Sync + 'a;

/// The address and the length of a model and of its two vocabularies.
type Load = TypedFunc<(u32, u32, u32, u32, u32, u32), u32>;

/// One model, ready.
pub(crate) struct Loaded {
    engine: Engine,
    store: Store<StoreLimits>,
    memory: Memory,
    reserve: TypedFunc<u32, u32>,
    translate: TypedFunc<(u32, u32), u64>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum Stopped {
    #[error("took too long")]
    TooSlow,
    #[error("cannot read a language pack: {0}")]
    Pack(#[from] Error),
    #[error("the engine failed: {0}")]
    Engine(#[from] wasmtime::Error),
}

impl Sandbox {
    /// Compiles the engine, in a third of a second.
    pub fn new() -> wasmtime::Result<Self> {
        let mut config = Config::new();
        config.epoch_interruption(true).generate_address_map(false);
        let engine = Engine::new(&config)?;
        let module = Module::new(&engine, include_bytes!("../engine.wasm"))?;
        Ok(Self { engine, module })
    }

    /// An instance without a model, and what gives it one.
    fn open(&self) -> wasmtime::Result<(Loaded, Load)> {
        let mut store = Store::new(&self.engine, StoreLimitsBuilder::new().memory_size(MEMORY).build());
        store.limiter(|limits| limits);
        store.set_epoch_deadline(1);
        let instance = Instance::new(&mut store, &self.module, &[])?;
        let load = instance.get_typed_func(&mut store, "load")?;
        let loaded = Loaded {
            engine: self.engine.clone(),
            memory: instance.get_memory(&mut store, "memory").ok_or_else(|| wasmtime::Error::msg("no memory"))?,
            reserve: instance.get_typed_func(&mut store, "reserve")?,
            translate: instance.get_typed_func(&mut store, "translate")?,
            store,
        };
        Ok((loaded, load))
    }

    pub fn load(&self, packs: &Packs, model: &Model) -> Result<Loaded, Stopped> {
        let (mut loaded, load) = self.open()?;
        let (weights, weights_len) = loaded.give(&packs.read(&model.weights)?)?;
        let (source, source_len) = loaded.give(&packs.read(&model.source)?)?;
        let (target, target_len) = loaded.give(&packs.read(&model.target)?)?;
        let arguments = (weights, weights_len, source, source_len, target, target_len);
        match loaded.within(LOADING, &|| false, |store| load.call(store, arguments))? {
            0 => Err(wasmtime::Error::msg("this is not a model").into()),
            _ => Ok(loaded),
        }
    }
}

impl Loaded {
    /// Copies something inside.
    fn give(&mut self, content: &[u8]) -> Result<(u32, u32), Stopped> {
        // The time that ran out for another model is over for this one too.
        self.store.set_epoch_deadline(1);
        let len = u32::try_from(content.len()).map_err(wasmtime::Error::from)?;
        let at = self.reserve.call(&mut self.store, len)?;
        self.memory.write(&mut self.store, at as usize, content).map_err(wasmtime::Error::from)?;
        Ok((at, len))
    }

    /// Interrupts a call after `limit`, or when nobody waits for it any more. The thread that
    /// watches only lives as long as it.
    fn within<T>(
        &mut self,
        limit: Duration,
        given_up: &GivenUp<'_>,
        call: impl FnOnce(&mut Store<StoreLimits>) -> wasmtime::Result<T>,
    ) -> Result<T, Stopped> {
        self.store.set_epoch_deadline(1);
        let (done, watch) = mpsc::channel::<()>();
        let engine = &self.engine;
        thread::scope(|scope| {
            let watcher = scope.spawn(move || {
                let end = Instant::now() + limit;
                loop {
                    let left = end.saturating_duration_since(Instant::now());
                    if watch.recv_timeout(left.min(SECOND)) != Err(RecvTimeoutError::Timeout) {
                        return false;
                    }
                    if left <= SECOND || given_up() {
                        engine.increment_epoch();
                        return true;
                    }
                }
            });
            let result = call(&mut self.store);
            drop(done);
            let late = watcher.join().unwrap_or(false);
            result.map_err(|e| if late { Stopped::TooSlow } else { e.into() })
        })
    }

    /// Translates a sentence or a few. After an error the model may be half-way through
    /// something: it must be loaded again.
    pub fn translate(&mut self, text: &str, limit: Duration, given_up: &GivenUp<'_>) -> Result<String, Stopped> {
        let given = self.give(text.as_bytes())?;
        let translate = self.translate.clone();
        let place = self.within(limit, given_up, |store| translate.call(store, given))?;
        let (at, len) = ((place >> 32) as usize, place as u32 as usize);
        let answer = self.memory.data(&self.store).get(at..at.saturating_add(len));
        let answer = answer.ok_or_else(|| wasmtime::Error::msg("an answer out of the memory"))?;
        Ok(decode_bytes(answer))
    }
}

/// What the vocabulary of a model lacks comes out as the names of its bytes, such as
/// `<0xF0>`, which the engine leaves as they are.
fn decode_bytes(text: &[u8]) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some((first, after)) = rest.split_first() {
        let named = match rest {
            [b'<', b'0', b'x', high, low, b'>', ..] => {
                let digit = |c: u8| (c as char).to_digit(16);
                digit(*high).zip(digit(*low)).map(|(h, l)| (h * 16 + l) as u8)
            }
            _ => None,
        };
        out.push(named.unwrap_or(*first));
        rest = if named.is_some() { &rest[6..] } else { after };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn bytes_become_characters_again() {
        assert_eq!(decode_bytes("Hi <0x40>1 <0xF0><0x9F><0x98><0x80>!".as_bytes()), "Hi @1 😀!");
        assert_eq!(decode_bytes("<0xF0> <0xZZ> <0x4".as_bytes()), "\u{FFFD} <0xZZ> <0x4");
        // Written by someone, it went in as `<` and the rest.
        assert_eq!(decode_bytes(b"<0x3C>0x40>"), "<0x40>");
    }

    /// `engine/build.sh` was run after the last change.
    #[test]
    fn the_module_is_the_one_of_the_sources() {
        let mut hasher = Sha256::new();
        for part in [
            include_str!("../engine/Cargo.toml"),
            include_str!("../engine/Cargo.lock"),
            include_str!("../engine/src/lib.rs"),
        ] {
            hasher.update(part.replace('\r', ""));
        }
        let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(digest, include_str!("../engine.sha256").trim());
    }

    /// `(module (func (export "f") (loop br 0)))`
    const ENDLESS: &[u8] = b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0\x03\x02\x01\0\x07\x05\x01\x01f\0\0\
        \x0a\x09\x01\x07\0\x03\x40\x0c\0\x0b\x0b";

    #[test]
    fn the_engine_reaches_nothing_and_has_limits() {
        let sandbox = Sandbox::new().unwrap();
        assert_eq!(sandbox.module.imports().count(), 0);
        let (mut loaded, load) = sandbox.open().unwrap();
        assert_eq!(loaded.translate("Bonjour", LOADING, &|| false).unwrap(), "");
        // Not a model.
        let (at, len) = loaded.give(b"nothing").unwrap();
        let (a, b) = (loaded.give(b"").unwrap(), loaded.give(b"").unwrap());
        let read = loaded.within(LOADING, &|| false, |store| load.call(store, (at, len, a.0, a.1, b.0, b.1)));
        assert!(!matches!(read, Ok(1)));
        // More than its share of the memory.
        let (mut loaded, _) = sandbox.open().unwrap();
        assert!(loaded.reserve.call(&mut loaded.store, 300 << 20).is_err());
    }

    #[test]
    fn what_never_ends_is_stopped() {
        let sandbox = Sandbox::new().unwrap();
        let endless = Module::new(&sandbox.engine, ENDLESS).unwrap();
        let (mut other, _) = sandbox.open().unwrap();
        let (mut loaded, _) = sandbox.open().unwrap();
        let instance = Instance::new(&mut loaded.store, &endless, &[]).unwrap();
        let f = instance.get_typed_func::<(), ()>(&mut loaded.store, "f").unwrap();
        let stopped = loaded.within(Duration::from_millis(20), &|| false, |store| f.call(store, ()));
        assert!(matches!(stopped, Err(Stopped::TooSlow)));
        // Nor is what nobody waits for.
        let start = Instant::now();
        let stopped = loaded.within(LOADING, &|| true, |store| f.call(store, ()));
        assert!(stopped.is_err() && start.elapsed() < LOADING / 2);
        // The other model has its own time.
        assert_eq!(other.translate("Bonjour", LOADING, &|| false).unwrap(), "");
    }
}
