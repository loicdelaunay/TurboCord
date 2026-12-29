//! Keeps the computer awake during a call. The screen may go off, and the user can still put the
//! computer to sleep: only the sleep that comes by itself is put off.

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(not(any(target_os = "linux", target_os = "windows", target_os = "macos")), path = "none.rs")]
mod system;

/// Until dropped.
pub use system::Awake;
