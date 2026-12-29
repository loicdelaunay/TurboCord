//! The server as a program of its own, to know what it costs. Only read on Linux.

use crate::harness::TestServer;
use std::{
    fs,
    process::{Child, Command},
};

/// `SERVER_PROGRAM` names one built for release. Does not outlive the test, however it ends.
pub struct Program {
    child: Child,
    pub url: String,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Program {
    /// With the accounts and the data of `server`, and these settings of `[voice]`.
    pub fn start(server: &TestServer, settings: &[(&str, usize)]) -> Self {
        let program = std::env::var("SERVER_PROGRAM").unwrap_or(env!("CARGO_BIN_EXE_turbocord-server").into());
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let child = Command::new(program)
            .arg("run")
            .env("RUST_LOG", "warn")
            .env("TURBOCORD_DATA_DIR", server.dir.path().join("data"))
            .env("TURBOCORD_BIND", format!("127.0.0.1:{free}"))
            .env("TURBOCORD_TRUSTED_PROXIES", "[\"127.0.0.0/8\"]")
            .envs(settings.iter().map(|(name, value)| (format!("TURBOCORD_VOICE__{name}"), value.to_string())))
            .spawn()
            .unwrap();
        Self { child, url: format!("http://127.0.0.1:{free}") }
    }

    /// In megabytes: `VmRSS` now, `VmHWM` at most.
    pub fn memory(&self, name: &str) -> f64 {
        let all = fs::read_to_string(format!("/proc/{}/status", self.child.id())).unwrap();
        let line = all.lines().find(|l| l.starts_with(name)).unwrap();
        line.split_whitespace().nth(1).unwrap().parse::<f64>().unwrap() / 1024.
    }

    /// In hundredths of a second: the whole program, then the threads whose name begins so.
    pub fn spent(&self, threads: &str) -> (u64, u64) {
        let of = |path: String| {
            let stat = fs::read_to_string(path).unwrap_or_default();
            let fields: Vec<_> = stat.rsplit(") ").next().unwrap().split(' ').map(str::to_owned).collect();
            let read = |i: usize| fields.get(i).and_then(|n| n.parse::<u64>().ok()).unwrap_or_default();
            read(11) + read(12)
        };
        let id = self.child.id();
        let all = fs::read_dir(format!("/proc/{id}/task")).unwrap().flatten();
        let named = all
            .map(|t| t.path().display().to_string())
            .filter(|t| fs::read_to_string(format!("{t}/comm")).is_ok_and(|name| name.trim().starts_with(threads)));
        (of(format!("/proc/{id}/stat")), named.map(|t| of(format!("{t}/stat"))).sum())
    }
}
