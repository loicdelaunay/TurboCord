//! `cpal` can record what other programs play, with two functions that only exist since macOS 14.2.
//! It names them directly, so a program that contains it does not start on older systems, even
//! though we never ask for that (<https://github.com/RustAudio/cpal/issues/1241>).
//!
//! What a program defines itself is not looked for in the system: with these two in their place,
//! it starts from macOS 11 on, and recording other programs fails, as it should.
//! `packaging/macos/package.sh` checks that nothing asks the system for them.

use std::ffi::{c_int, c_uint, c_void};

/// `kAudioHardwareUnsupportedOperationError`.
const UNSUPPORTED: c_int = c_int::from_be_bytes(*b"unop");

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "C" fn AudioHardwareCreateProcessTap(_description: *const c_void, _tap: *mut c_uint) -> c_int {
    UNSUPPORTED
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "C" fn AudioHardwareDestroyProcessTap(_tap: c_uint) -> c_int {
    UNSUPPORTED
}

#[cfg(test)]
mod tests {
    #[test]
    fn nothing_too_recent_is_asked_of_the_system() {
        // The linker drops what nothing uses.
        let devices: Box<dyn crate::Backend> = Box::new(crate::system::System);
        std::hint::black_box(devices);
        let program = std::env::current_exe().unwrap();
        let symbols = std::process::Command::new("nm").arg("-u").arg(program).output().unwrap();
        assert!(symbols.status.success());
        let symbols = String::from_utf8_lossy(&symbols.stdout);
        // Otherwise `nm` says nothing useful, or the devices are not in this program.
        assert!(symbols.contains("_AudioObjectGetPropertyData"));
        assert!(!symbols.contains("ProcessTap"));
    }
}
