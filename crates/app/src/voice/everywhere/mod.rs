//! The key to talk while another program has the keyboard.
//!
//! Nothing here sees what is typed: the system is asked whether *one* key is down, or tells when
//! it is. No hook, no log, and nothing at all outside of a call.

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;
#[cfg(target_os = "linux")]
#[path = "x11.rs"]
mod system;

#[cfg(target_os = "linux")]
mod portal;

use super::talk::TalkKey;
use futures::channel::mpsc;
use std::{
    thread::{self, Thread},
    time::Duration,
};
use tokio::runtime::Handle;

/// Shorter than one notices, and than the frames of sound.
const LOOK: Duration = Duration::from_millis(15);

/// What this system offers.
#[cfg_attr(not(target_os = "linux"), expect(dead_code, reason = "the others only have one"))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// It tells the state of a key.
    State,
    /// The desktop, on Wayland: it asks for the key by itself, and tells when it is held.
    Desktop,
    None,
}

/// Why the key is not followed outside of the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// Of the system, on macOS.
    Permission,
    /// This one only exists for the window: the layout of the keyboard does not hold it.
    UnknownKey,
    /// The desktop has nothing for that, refused, or let go.
    Desktop,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Told {
    /// It works. With the name of the key, when the desktop has its own.
    Following(Option<String>),
    Held(bool),
    Failed(Trouble),
}

type Tell = mpsc::UnboundedSender<Told>;

pub fn way() -> Way {
    #[cfg(target_os = "linux")]
    {
        // As GPUI chooses. On Wayland the X server only knows of the keys pressed over its own
        // windows: it would work now and then.
        let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        if set("WAYLAND_DISPLAY") {
            Way::Desktop
        } else if set("DISPLAY") {
            Way::State
        } else {
            Way::None
        }
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        Way::State
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Way::None
    }
}

/// To be called when the user turns the option on, and only then: some systems show a question.
pub fn ask_permission() {
    #[cfg(target_os = "macos")]
    system::ask_permission();
}

/// Stops when dropped.
pub struct Watcher(Running);

enum Running {
    #[cfg_attr(not(any(target_os = "linux", target_os = "macos", target_os = "windows")), expect(dead_code))]
    Thread(Thread, std::sync::Arc<()>),
    #[cfg(target_os = "linux")]
    Task(tokio::task::AbortHandle),
    Nothing,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        match std::mem::replace(&mut self.0, Running::Nothing) {
            // Its thread sees that nobody holds the other half any more.
            Running::Thread(thread, alive) => {
                drop(alive);
                thread.unpark();
            }
            #[cfg(target_os = "linux")]
            Running::Task(task) => task.abort(),
            Running::Nothing => {}
        }
    }
}

/// Follows one key, and tells of it until the watcher is dropped. `about` is what the window of the
/// desktop says of it, on Wayland.
#[cfg_attr(not(target_os = "linux"), expect(unused_variables, reason = "only Wayland needs all of it"))]
pub fn watch(key: TalkKey, about: String, runtime: &Handle) -> (Watcher, mpsc::UnboundedReceiver<Told>) {
    let (tell, told) = mpsc::unbounded();
    let running = match way() {
        Way::State => follow(key, tell),
        #[cfg(target_os = "linux")]
        Way::Desktop => Running::Task(runtime.spawn(portal::follow(key, about, tell)).abort_handle()),
        _ => {
            let _ = tell.unbounded_send(Told::Failed(Trouble::Desktop));
            Running::Nothing
        }
    };
    (Watcher(running), told)
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn follow(key: TalkKey, tell: Tell) -> Running {
    let alive = std::sync::Arc::new(());
    let watched = std::sync::Arc::downgrade(&alive);
    let started = thread::Builder::new().name("talk-key".into()).spawn(move || {
        if let Err(trouble) = read(&key, &watched, &tell) {
            let _ = tell.unbounded_send(Told::Failed(trouble));
        }
    });
    match started {
        Ok(thread) => Running::Thread(thread.thread().clone(), alive),
        Err(error) => {
            tracing::warn!(%error, "the key to talk is only followed in the window");
            Running::Nothing
        }
    }
}

/// Until nobody wants to know any more.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn read(key: &TalkKey, watched: &std::sync::Weak<()>, tell: &Tell) -> Result<(), Trouble> {
    let mut reader = system::Reader::new(key)?;
    let _ = tell.unbounded_send(Told::Following(None));
    let mut before = false;
    while watched.strong_count() > 0 {
        let held = reader.is_held().ok_or(Trouble::Desktop)?;
        if std::mem::replace(&mut before, held) != held {
            let _ = tell.unbounded_send(Told::Held(held));
        }
        thread::park_timeout(LOOK);
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn follow(_: TalkKey, _: Tell) -> Running {
    Running::Nothing
}
