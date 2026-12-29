//! A session bus of our own, where the tests stand for the desktop.

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};
use zbus::connection::Builder;

pub struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    /// `None` on a computer without D-Bus, which cannot be the one of our releases.
    pub fn start() -> Option<Self> {
        let mut command = Command::new("dbus-daemon");
        command.args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped());
        let Ok(mut daemon) = command.spawn() else {
            assert!(std::env::var_os("CI").is_none(), "dbus-daemon is missing");
            eprintln!("skipped: no dbus-daemon");
            return None;
        };
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        Some(Self { daemon, address: address.trim().to_owned() })
    }

    pub fn connect(&self) -> Builder<'static> {
        Builder::address(self.address.as_str())
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}
