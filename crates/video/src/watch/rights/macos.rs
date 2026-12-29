//! `sandbox_init`, which Apple marks as deprecated and that browsers still use: nothing is allowed
//! but what a list says, for good.

use super::{Pipes, Way};
use crate::watch::{Which, process};
use std::{
    ffi::{CStr, OsString, c_char, c_int},
    fs::File,
    io,
    os::fd::{FromRawFd, OwnedFd},
    path::Path,
    ptr,
    sync::Arc,
};

unsafe extern "C" {
    fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
}

/// With a codec of our own: compute, and use the pipes that are already open.
const ALONE: &CStr = c"(version 1)(deny default)";
/// VideoToolbox decodes in a process of the system, or with the graphics card.
const WITH_VIDEO_TOOLBOX: &CStr = c"(version 1)(deny default)\
    (allow mach-lookup (global-name \"com.apple.coremedia.videodecoder\")\
        (global-name \"com.apple.coremedia.decompressionsession\")\
        (xpc-service-name \"com.apple.coremedia.videodecoder\"))\
    (allow iokit-open (iokit-user-client-class \"IOSurfaceRootUserClient\"))\
    (allow sysctl-read)";

pub fn spawn(program: &Path, args: &[OsString], _: &Which, _: Way) -> io::Result<(Pipes, Arc<dyn Fn() + Send + Sync>)> {
    process::spawn(program, args, &[])
}

pub fn standard_files() -> (File, File) {
    // SAFETY: called once, first thing, by a process that uses neither in another way.
    unsafe { (OwnedFd::from_raw_fd(0).into(), OwnedFd::from_raw_fd(1).into()) }
}

/// Files that a library of the application left open for whoever it starts.
pub fn close_the_rest() {
    for file in 3..256 {
        // SAFETY: nothing here holds a file beyond the first three yet. The system refuses to close
        // the ones that it guards.
        if unsafe { libc::fcntl(file, libc::F_GETFD) } != -1 {
            // SAFETY: as above.
            unsafe { libc::fcntl(file, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
    }
}

pub fn give_up(_: Way, which: &Which) -> Option<()> {
    // SAFETY: plain numbers.
    unsafe {
        for what in [libc::RLIMIT_CORE, libc::RLIMIT_FSIZE] {
            let limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            if libc::setrlimit(what, &limit) != 0 {
                return None;
            }
        }
    }
    let profile = if *which == Which::System { WITH_VIDEO_TOOLBOX } else { ALONE };
    let mut error = ptr::null_mut();
    // SAFETY: a text that ends with a zero, and a place for the message, which this process may leak.
    (unsafe { sandbox_init(profile.as_ptr(), 0, &mut error) } == 0).then_some(())
}
