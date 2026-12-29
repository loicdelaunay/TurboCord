//! What a process that decodes gives up before it reads anything of a stranger, on each system.
//! `docs/VOICE.md` says what each one can still do.

#![allow(unsafe_code, reason = "each system only knows its own C functions")]

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

pub use system::{close_the_rest, give_up, spawn};

use std::{ffi::OsStr, fs::File};

pub struct Pipes {
    pub input: File,
    pub output: File,
}

/// How rights are given up. The first one that works is taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// Windows gives the process less from its very start: files and network are out of reach.
    #[cfg_attr(not(windows), allow(dead_code, reason = "only there"))]
    Container,
    /// The process gives them up by itself.
    Own,
}

pub const WAYS: &[Way] = if cfg!(windows) { &[Way::Container, Way::Own] } else { &[Way::Own] };

impl Way {
    pub fn name(self) -> &'static str {
        match self {
            Self::Container => "container",
            Self::Own => "own",
        }
    }

    pub fn from_name(name: &OsStr) -> Option<Self> {
        [Self::Container, Self::Own].into_iter().find(|way| name == way.name())
    }
}

/// Those that the application gave us, without the reserves that the standard library adds: what
/// is not read yet stays in the pipe.
pub fn standard_pipes() -> (File, File) {
    system::standard_files()
}

/// What this process can still do: 1 to read a file, 2 to write one, 4 to reach the network, 8 to
/// start a program, 16 to take more memory than it should on Linux.
#[cfg(feature = "testing")]
pub fn reach() -> u32 {
    let file = if cfg!(windows) { r"C:\Windows\win.ini" } else { "/etc/hosts" };
    let program = if cfg!(windows) { r"C:\Windows\System32\whoami.exe" } else { "/usr/bin/true" };
    let written = std::env::temp_dir().join(format!("turbocord-reach-{}", std::process::id()));
    let mut reach = u32::from(std::fs::read(file).is_ok());
    if std::fs::write(&written, b"reached").is_ok() {
        let _ = std::fs::remove_file(&written);
        reach |= 2;
    }
    // Refused by nobody at that port, unless we may not even ask.
    let connected = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], 9)),
        std::time::Duration::from_secs(1),
    );
    reach |= 4 * u32::from(match connected {
        Ok(_) => true,
        Err(e) => e.kind() == std::io::ErrorKind::ConnectionRefused,
    });
    let started = std::process::Command::new(program)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .status();
    #[cfg(target_os = "linux")]
    {
        reach |= 16 * u32::from(system::takes_too_much());
    }
    reach | (8 * u32::from(started.is_ok()))
}
