//! The sound cards of a Linux without any sound server.
//!
//! The library is looked for when it is needed: linked, the application would not even start on a
//! computer that lacks it.

use crate::{Device, DeviceId, Devices, Error, Format, Input, OpenDevice, Output, Result, SAMPLE_RATE};
use libloading::{Library, Symbol};
use std::ffi::{CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::{self, JoinHandle};

/// Marks our identifiers: those of a sound server look like anything.
const PREFIX: &str = "alsa:";
/// Instants given or taken at once: 10 ms.
const PERIOD: usize = SAMPLE_RATE as usize / 100;
/// What the card keeps in advance, in microseconds.
const LATENCY: c_uint = 40_000;

const PLAYBACK: c_int = 0;
const CAPTURE: c_int = 1;
const INTERLEAVED: c_int = 3;
#[cfg(target_endian = "little")]
const FLOAT: c_int = 14;
#[cfg(target_endian = "big")]
const FLOAT: c_int = 15;

/// "default" is what the user or the distribution configured.
pub fn devices() -> Devices {
    let default = Device { id: DeviceId(format!("{PREFIX}default")), name: "Default".into(), is_default: true };
    let mut devices = Devices { inputs: vec![default.clone()], outputs: vec![default] };
    let cards = std::fs::read_to_string("/proc/asound/cards").unwrap_or_default();
    let streams = std::fs::read_to_string("/proc/asound/pcm").unwrap_or_default();
    for (number, card, name) in cards.lines().filter_map(card) {
        let device = Device { id: DeviceId(format!("{PREFIX}plughw:CARD={card}")), name, is_default: false };
        let can = |what: &str| {
            streams.lines().any(|line| {
                line.split_once('-').is_some_and(|(card, _)| card.parse() == Ok(number)) && line.contains(what)
            })
        };
        if can("playback") {
            devices.outputs.push(device.clone());
        }
        if can("capture") {
            devices.inputs.push(device);
        }
    }
    if configured() { devices } else { Devices::default() }
}

/// Whether "default" can mean something: without a card nor a file that says otherwise, the library
/// only writes complaints in the terminal.
fn configured() -> bool {
    let cards = std::fs::read_to_string("/proc/asound/cards").unwrap_or_default();
    let own = std::env::home_dir().map(|home| home.join(".asoundrc"));
    cards.lines().any(|line| card(line).is_some())
        || own.is_some_and(|path| path.exists())
        || std::path::Path::new("/etc/asound.conf").exists()
}

/// ` 0 [PCH            ]: HDA-Intel - HDA Intel PCH`
fn card(line: &str) -> Option<(u32, String, String)> {
    let (number, rest) = line.split_once('[')?;
    let (card, rest) = rest.split_once(']')?;
    let name = rest.split_once(" - ").map_or(rest, |(_, name)| name);
    Some((number.trim().parse().ok()?, card.trim().to_owned(), name.trim().to_owned()))
}

pub fn record(device: Option<&DeviceId>, mut input: Box<dyn Input>) -> Result<Box<dyn OpenDevice>> {
    let mut card = Card::open(device, CAPTURE)?;
    run(name(device), move |stopped| {
        let mut samples = [0.0; PERIOD * 2];
        while !stopped.load(Relaxed) {
            match card.read(&mut samples) {
                Ok(count) => input.heard(FORMAT, &samples[..count * 2]),
                Err(error) => return input.failed(error),
            }
        }
    })
}

pub fn play(device: Option<&DeviceId>, mut output: Box<dyn Output>) -> Result<Box<dyn OpenDevice>> {
    let mut card = Card::open(device, PLAYBACK)?;
    run(name(device), move |stopped| {
        let mut samples = [0.0; PERIOD * 2];
        while !stopped.load(Relaxed) {
            output.fill(FORMAT, &mut samples);
            if let Err(error) = card.write(&samples) {
                return output.failed(error);
            }
        }
    })
}

const FORMAT: Format = Format { channels: 2, rate: SAMPLE_RATE };

fn name(device: Option<&DeviceId>) -> String {
    device.map_or("Default", |device| device.0.trim_start_matches(PREFIX)).to_owned()
}

fn run(name: String, work: impl FnOnce(&AtomicBool) + Send + 'static) -> Result<Box<dyn OpenDevice>> {
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let thread = thread::Builder::new()
        .name("voice-alsa".into())
        .spawn(move || work(&stopped))
        .map_err(|error| Error::Other(error.to_string()))?;
    Ok(Box::new(Running { name, stop, thread: Some(thread) }))
}

struct Running {
    name: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl OpenDevice for Running {
    fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            // At most a period, since the card gives or takes sound all the time.
            let _ = thread.join();
        }
    }
}

type Pcm = *mut c_void;

/// A stream of the library, used by one thread at a time.
struct Card {
    library: Library,
    pcm: Pcm,
}

// SAFETY: a stream may be used by any thread, as long as there is only one: nothing here is shared.
#[allow(unsafe_code)]
unsafe impl Send for Card {}

#[allow(unsafe_code)]
impl Card {
    fn open(device: Option<&DeviceId>, direction: c_int) -> Result<Self> {
        if !configured() {
            return Err(Error::NoDevice);
        }
        let name = match device {
            Some(device) => device.0.strip_prefix(PREFIX).ok_or(Error::NoDevice)?,
            None => "default",
        };
        let name = CString::new(name).map_err(|_| Error::NoDevice)?;
        // SAFETY: the library of the system, whose loading does nothing else. The types are those of
        // its header, `alsa/pcm.h`, and have not changed since 1.0.
        unsafe {
            let library = Library::new("libasound.so.2").map_err(|_| Error::NoDevice)?;
            let open: Symbol<'_, unsafe extern "C" fn(*mut Pcm, *const c_char, c_int, c_int) -> c_int> =
                library.get(b"snd_pcm_open\0").map_err(old)?;
            let mut pcm = ptr::null_mut();
            check(open(&mut pcm, name.as_ptr(), direction, 0))?;
            // Closes from now on, even when what follows fails.
            let card = Self { library, pcm };
            type Set = unsafe extern "C" fn(Pcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
            let set: Symbol<'_, Set> = card.library.get(b"snd_pcm_set_params\0").map_err(old)?;
            check(set(card.pcm, FLOAT, INTERLEAVED, 2, SAMPLE_RATE, 1, LATENCY))?;
            if direction == CAPTURE {
                card.start()?;
            }
            Ok(card)
        }
    }

    fn start(&self) -> Result<()> {
        // SAFETY: as above, on a stream that is open.
        unsafe {
            let start: Symbol<'_, unsafe extern "C" fn(Pcm) -> c_int> =
                self.library.get(b"snd_pcm_start\0").map_err(old)?;
            check(start(self.pcm))
        }
    }

    /// Fills `samples` with what was heard, for two channels, and says for how many instants.
    fn read(&mut self, samples: &mut [f32]) -> Result<usize> {
        // SAFETY: the library writes at most the number of instants given, for the two channels set.
        let count = unsafe {
            let read: Symbol<'_, unsafe extern "C" fn(Pcm, *mut c_void, c_ulong) -> c_long> =
                self.library.get(b"snd_pcm_readi\0").map_err(old)?;
            read(self.pcm, samples.as_mut_ptr().cast(), (samples.len() / 2) as c_ulong)
        };
        if count < 0 {
            self.recover(count)?;
            self.start()?;
            return Ok(0);
        }
        Ok((count as usize).min(samples.len() / 2))
    }

    fn write(&mut self, samples: &[f32]) -> Result<()> {
        // SAFETY: the library reads at most the number of instants given, for the two channels set.
        let count = unsafe {
            let write: Symbol<'_, unsafe extern "C" fn(Pcm, *const c_void, c_ulong) -> c_long> =
                self.library.get(b"snd_pcm_writei\0").map_err(old)?;
            write(self.pcm, samples.as_ptr().cast(), (samples.len() / 2) as c_ulong)
        };
        if count < 0 { self.recover(count) } else { Ok(()) }
    }

    /// After a gap or a suspension, the stream only has to start again.
    fn recover(&self, error: c_long) -> Result<()> {
        // SAFETY: as in `start`.
        unsafe {
            let recover: Symbol<'_, unsafe extern "C" fn(Pcm, c_int, c_int) -> c_int> =
                self.library.get(b"snd_pcm_recover\0").map_err(old)?;
            check(recover(self.pcm, error as c_int, 1)).map_err(|error| match error {
                Error::NoDevice => Error::Lost,
                error => error,
            })
        }
    }
}

#[allow(unsafe_code)]
impl Drop for Card {
    fn drop(&mut self) {
        // SAFETY: the stream was opened by this library, and nobody uses it any more.
        unsafe {
            if let Ok(close) = self.library.get::<unsafe extern "C" fn(Pcm) -> c_int>(b"snd_pcm_close\0") {
                close(self.pcm);
            }
        }
    }
}

fn old(error: libloading::Error) -> Error {
    Error::Other(error.to_string())
}

/// The numbers of `errno.h`, negative.
fn check(code: c_int) -> Result<()> {
    match -code {
        ..=0 => Ok(()),
        1 | 13 => Err(Error::Refused),
        2 | 6 | 19 => Err(Error::NoDevice),
        16 => Err(Error::Busy),
        code => Err(Error::Other(std::io::Error::from_raw_os_error(code).to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_of_cards() {
        let line = " 0 [PCH            ]: HDA-Intel - HDA Intel PCH";
        assert_eq!(card(line), Some((0, "PCH".into(), "HDA Intel PCH".into())));
        assert_eq!(card("                      HDA Intel PCH at 0xf7f10000 irq 30"), None);
        assert_eq!(card("--- no soundcards ---"), None);
    }
}
