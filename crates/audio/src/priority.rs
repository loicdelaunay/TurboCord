//! Sound must be ready every few milliseconds, whatever else the computer does.

/// Asks the system to serve this thread before the ordinary ones. It asks for little time, and
/// refusing only means what would happen without it. Linux wants a permission for that: nothing.
#[allow(unsafe_code)]
pub fn raise() {
    // SAFETY: both only concern the thread that calls them, and take no pointer.
    #[cfg(target_os = "macos")]
    let refused = unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0) } != 0;
    #[cfg(windows)]
    let refused = unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST)
    } == 0;
    #[cfg(any(windows, target_os = "macos"))]
    if refused {
        tracing::debug!("the sound has no priority");
    }
}
