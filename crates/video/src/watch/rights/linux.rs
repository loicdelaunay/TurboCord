//! seccomp: a list of the calls to the kernel that are allowed, for good. Nothing is left to open a
//! file, a connection or a process with, so that Landlock would forbid nothing more.

use super::{Pipes, Way};
use crate::watch::{Which, process};
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule, TargetArch,
};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::File,
    io,
    os::fd::{FromRawFd, OwnedFd},
    path::Path,
    sync::Arc,
};

/// Of its own memory: sixteen pictures of the largest size, and as much again. A codec reserves it
/// from numbers that a stranger wrote.
const MEMORY: u64 = 768 << 20;

pub fn spawn(
    program: &Path,
    args: &[OsString],
    which: &Which,
    _: Way,
) -> io::Result<(Pipes, Arc<dyn Fn() + Send + Sync>)> {
    // Where graphics drivers are, on systems that keep them elsewhere.
    let kept: &[&str] = match which {
        Which::System => &["LD_LIBRARY_PATH", "LIBVA_DRIVER_NAME", "LIBVA_DRIVERS_PATH"],
        _ => &[],
    };
    process::spawn(program, args, kept)
}

pub fn standard_files() -> (File, File) {
    // SAFETY: called once, first thing, by a process that uses neither in another way.
    unsafe { (OwnedFd::from_raw_fd(0).into(), OwnedFd::from_raw_fd(1).into()) }
}

/// Files that a library of the application left open for whoever it starts.
pub fn close_the_rest() {
    // SAFETY: nothing here holds a file beyond the first three yet.
    if unsafe { libc::syscall(libc::SYS_close_range, 3, u32::MAX, 0) } != 0 {
        for file in 3..1024 {
            // SAFETY: as above.
            unsafe { libc::close(file) };
        }
    }
}

pub fn give_up(_: Way, which: &Which) -> Option<()> {
    let graphics = *which == Which::System;
    // SAFETY: plain numbers.
    unsafe {
        // Ends with the application, and nobody else may look into it.
        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 || libc::prctl(libc::PR_SET_DUMPABLE, 0) != 0 {
            return None;
        }
        let limit = |what, most: u64| {
            let limit = libc::rlimit { rlim_cur: most, rlim_max: most };
            (libc::setrlimit(what, &limit) == 0).then_some(())
        };
        limit(libc::RLIMIT_CORE, 0)?;
        limit(libc::RLIMIT_FSIZE, 0)?;
        limit(libc::RLIMIT_DATA, if graphics { 2 * MEMORY } else { MEMORY })?;
    }
    #[cfg(feature = "testing")]
    let tells = *which == Which::Probe;
    #[cfg(not(feature = "testing"))]
    let tells = false;
    let program = filter(graphics, tells)?;
    // Sets `no_new_privs` too.
    seccompiler::apply_filter_all_threads(&program).ok()
}

/// Rules by the arguments of a call.
fn rule(conditions: &[(u8, SeccompCmpOp, u64)]) -> Option<SeccompRule> {
    let condition = |(number, op, value): &(u8, SeccompCmpOp, u64)| {
        SeccompCondition::new(*number, SeccompCmpArgLen::Dword, op.clone(), *value).ok()
    };
    SeccompRule::new(conditions.iter().map(condition).collect::<Option<_>>()?).ok()
}

/// `tells` when a test wants to see each thing refused, rather than the first one only.
fn filter(graphics: bool, tells: bool) -> Option<BpfProgram> {
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
    // Memory, never to be executed.
    let no_code = SeccompCmpOp::MaskedEq(libc::PROT_EXEC as u64);
    let mut memory = vec![(2, no_code.clone(), 0)];
    if !graphics {
        // What is shared would not count in the limit of `give_up`.
        memory.push((3, SeccompCmpOp::MaskedEq(libc::MAP_SHARED as u64), 0));
    }
    rules.insert(libc::SYS_mmap, vec![rule(&memory)?]);
    rules.insert(libc::SYS_mprotect, vec![rule(&[(2, no_code, 0)])?]);
    let mut allowed = vec![
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_madvise,
        libc::SYS_brk,
        libc::SYS_futex,
        libc::SYS_sched_yield,
        libc::SYS_clock_gettime,
        libc::SYS_gettimeofday,
        libc::SYS_rt_sigreturn,
        libc::SYS_rt_sigprocmask,
        libc::SYS_sigaltstack,
        libc::SYS_restart_syscall,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ];
    if graphics {
        // The driver speaks to a device that is already open, sometimes from threads that already
        // run. What it cannot do gives it an error, instead of ending it.
        allowed.extend([
            libc::SYS_read,
            libc::SYS_write,
            libc::SYS_ioctl,
            libc::SYS_poll,
            libc::SYS_ppoll,
            libc::SYS_close,
            libc::SYS_dup,
            libc::SYS_fcntl,
            libc::SYS_fstat,
            libc::SYS_lseek,
            libc::SYS_eventfd2,
            libc::SYS_nanosleep,
            libc::SYS_clock_nanosleep,
            libc::SYS_gettid,
            libc::SYS_getpid,
            libc::SYS_getrandom,
            libc::SYS_sched_getaffinity,
        ]);
    } else {
        rules.insert(libc::SYS_read, vec![rule(&[(0, SeccompCmpOp::Eq, 0)])?]);
        rules.insert(libc::SYS_write, vec![rule(&[(0, SeccompCmpOp::Eq, 1)])?]);
    }
    rules.extend(allowed.into_iter().map(|call| (call, Vec::new())));
    // Without a graphics driver, anything else is an attack or a mistake of ours: the process ends.
    let otherwise =
        if graphics || tells { SeccompAction::Errno(libc::EPERM as u32) } else { SeccompAction::KillProcess };
    let arch = TargetArch::try_from(std::env::consts::ARCH).ok()?;
    SeccompFilter::new(rules, otherwise, SeccompAction::Allow, arch).ok()?.try_into().ok()
}

/// Whether there is a way around the limit of memory. Only asks for it, without filling it.
#[cfg(feature = "testing")]
pub fn takes_too_much() -> bool {
    [libc::MAP_PRIVATE, libc::MAP_SHARED].into_iter().any(|way| {
        let (size, rights) = (2 * MEMORY as usize, libc::PROT_READ | libc::PROT_WRITE);
        // SAFETY: new memory, given back at once.
        unsafe {
            let at = libc::mmap(std::ptr::null_mut(), size, rights, way | libc::MAP_ANONYMOUS, -1, 0);
            at != libc::MAP_FAILED && libc::munmap(at, size) == 0
        }
    })
}
