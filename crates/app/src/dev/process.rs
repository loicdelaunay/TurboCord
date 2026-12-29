//! What the system knows of this process.

use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// In memory, libraries shared with others included.
    pub resident: u64,
    /// Ours alone, when the system tells it apart.
    pub private: Option<u64>,
    /// Processor time since the start, all threads together.
    pub cpu: Duration,
}

#[cfg(target_os = "linux")]
pub fn usage() -> Option<Usage> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| {
        let line = status.lines().find_map(|l| l.strip_prefix(name))?;
        Some(line.trim_start_matches(':').split_whitespace().next()?.parse::<u64>().ok()? * 1024)
    };
    let cpu = time_spent(&std::fs::read_to_string("/proc/self/stat").ok()?)?;
    Some(Usage { resident: field("VmRSS")?, private: field("RssAnon"), cpu })
}

/// Of a process or a thread, from its `stat`.
#[cfg(target_os = "linux")]
fn time_spent(stat: &str) -> Option<Duration> {
    // The name, between parentheses, may contain anything.
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    let ticks = fields.next()?.parse::<u64>().ok()? + fields.next()?.parse::<u64>().ok()?;
    #[allow(unsafe_code)]
    // SAFETY: reads a constant of the system.
    let frequency = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    Some(Duration::from_millis(ticks * 1000 / u64::try_from(frequency).ok().filter(|f| *f > 0)?))
}

/// Processor time of the thread of that name, since it started.
#[cfg(target_os = "linux")]
pub fn thread_time(name: &str) -> Option<Duration> {
    std::fs::read_dir("/proc/self/task").ok()?.flatten().find_map(|thread| {
        let path = thread.path();
        let named = std::fs::read_to_string(path.join("comm")).is_ok_and(|comm| comm.trim_end() == name);
        named.then(|| time_spent(&std::fs::read_to_string(path.join("stat")).ok()?)).flatten()
    })
}

/// Only Linux names threads where anybody can read it.
#[cfg(not(target_os = "linux"))]
pub fn thread_time(_: &str) -> Option<Duration> {
    None
}

#[cfg(windows)]
#[allow(unsafe_code)]
pub fn usage() -> Option<Usage> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    };
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut memory = PROCESS_MEMORY_COUNTERS_EX { cb: size, ..Default::default() };
    let mut times = [FILETIME::default(); 4];
    let [created, ended, kernel, user] = &mut times;
    // SAFETY: the handle needs no closing, and each pointer is to a local of the size announced.
    let known = unsafe {
        let process = GetCurrentProcess();
        K32GetProcessMemoryInfo(process, (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(), size) != 0
            && GetProcessTimes(process, created, ended, kernel, user) != 0
    };
    // In tenths of microseconds.
    let time = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) / 10;
    known.then(|| Usage {
        resident: memory.WorkingSetSize as u64,
        private: Some(memory.PrivateUsage as u64),
        cpu: Duration::from_micros(time(kernel) + time(user)),
    })
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn usage() -> Option<Usage> {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: the structure is the one this version names, and is only plain numbers.
    let info = unsafe {
        let pid = libc::getpid();
        if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, info.as_mut_ptr().cast()) != 0 {
            return None;
        }
        info.assume_init()
    };
    // Nanoseconds on Intel, ticks of 125/3 ns on Apple's own processors.
    let scale = if cfg!(target_arch = "aarch64") { 125.0 / 3.0 } else { 1.0 };
    let cpu = Duration::from_nanos(((info.ri_user_time + info.ri_system_time) as f64 * scale) as u64);
    Some(Usage { resident: info.ri_resident_size, private: Some(info.ri_phys_footprint), cpu })
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub fn usage() -> Option<Usage> {
    None
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn this_process_uses_something() {
        let before = usage().unwrap();
        assert!(before.resident > 1 << 20 && before.private.unwrap() <= before.resident);
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_millis(60) {
            std::hint::black_box(0);
        }
        assert!(usage().unwrap().cpu > before.cpu);
    }

    #[test]
    fn threads_are_known_by_their_name() {
        assert_eq!(thread_time("nobody-here"), None);
        let busy = || {
            // Others run on this machine: our turn may take time.
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(20) {
                // Linux cuts the list short when a thread ends while it is read, as those of other tests do.
                if thread_time("busy-thread").is_some_and(|time| time >= Duration::from_millis(20)) {
                    return true;
                }
            }
            false
        };
        let thread = std::thread::Builder::new().name("busy-thread".into()).spawn(busy).unwrap();
        assert!(thread.join().unwrap());
    }
}
