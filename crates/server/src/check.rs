//! Whether voice is well configured, as far as this machine can tell alone: nobody else is asked,
//! except the resolver of the system for the name of the server.

use crate::{
    config::Config,
    voice::{self, Bound},
};
use std::{
    fmt, io,
    net::{IpAddr, ToSocketAddrs, UdpSocket},
    path::Path,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Good,
    /// Right for some, and not for others.
    Unsure,
    Wrong,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Finding {
    pub verdict: Verdict,
    pub text: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mark = match self.verdict {
            Verdict::Good => "ok     ",
            Verdict::Unsure => "look   ",
            Verdict::Wrong => "WRONG  ",
        };
        write!(f, "{mark}{}", self.text)
    }
}

/// Who has a port. Only Linux tells.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Clone, PartialEq, Eq, Debug)]
enum Holder {
    Nobody,
    Server,
    Other(String),
    Unknown,
}

pub fn voice(config: &Config) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut say = |verdict, text: String| found.push(Finding { verdict, text });
    use Verdict::*;
    if !config.voice.enabled {
        say(Good, "voice is off (`enabled = false` in [voice]): there is nothing else to check".into());
        return found;
    }
    let address = config.voice_bind_address(config.bind_address());
    let port = address.port();
    let bound = voice::bind(address);
    let ipv6 = bound.as_ref().map_or(address.is_ipv6(), |bound| bound.ipv6);
    let holder = match &bound {
        Ok(_) => Holder::Nobody,
        Err(_) => holder(port),
    };
    match (&holder, &bound) {
        (Holder::Server, _) => say(Good, format!("UDP port {port} is held by the server, which is running")),
        (Holder::Nobody, Ok(_)) => say(Good, format!("UDP port {port} is free; the server is not running")),
        // Under 1024, only the service is given the right.
        (Holder::Nobody, Err(e)) if e.kind() == io::ErrorKind::PermissionDenied => {
            say(Good, format!("UDP port {port} is free, for the service only; the server is not running"));
        }
        (Holder::Nobody, Err(e)) => say(Wrong, format!("the server cannot listen on {address} (UDP): {e}")),
        (Holder::Other(name), _) => say(
            Wrong,
            format!(
                "UDP port {port} is held by another program, {name}: probably a proxy with HTTP/3. Choose another \
                 number for `port` in [voice], the same in the firewall and in Docker, or turn HTTP/3 off there"
            ),
        ),
        (Holder::Unknown, _) => say(
            Unsure,
            format!(
                "UDP port {port} is in use. If the server is running, it is most likely its own; to know which program \
                 it is, run this command as an administrator"
            ),
        ),
    }
    if let Ok(Bound { buffer, .. }) = bound
        && buffer < voice::SOCKET_BUFFER
    {
        say(
            Unsure,
            format!(
                "the system gives {} kB of buffer to the packets instead of {}. That is enough for voice, and little \
                 for video: `sysctl -w net.core.rmem_max={max} net.core.wmem_max={max}`",
                buffer >> 10,
                voice::SOCKET_BUFFER >> 10,
                max = voice::SOCKET_BUFFER,
            ),
        );
    }
    let urls = config.urls(config.bind_address());
    let host = config.voice_host(&urls);
    let is_public = config.domain.is_some() || config.public_url.is_some() || config.voice.address.is_some();
    let resolved = (host.as_str(), 0).to_socket_addrs().map(Iterator::collect::<Vec<_>>).unwrap_or_default();
    let mut all: Vec<_> = resolved.iter().map(|a| a.ip().to_canonical()).collect();
    all.sort();
    all.dedup();
    if all.is_empty() {
        say(Wrong, format!("{host} leads to no address: the packets of calls would not know where to go (DNS)"));
    }
    for ip in all {
        if ip.is_loopback() {
            let verdict = if is_public { Wrong } else { Good };
            say(verdict, format!("packets go to {ip}: only this computer can join calls"));
        } else if ip.is_ipv6() && !ipv6 {
            say(
                Wrong,
                format!(
                    "{host} has the IPv6 address {ip}, and the server does not listen to IPv6: remove the AAAA record, \
                     or write an IPv4 address in `address` of [voice]"
                ),
            );
        } else if is_here(ip) {
            say(Good, format!("packets go to {ip}, an address of this machine"));
        } else {
            say(
                Unsure,
                format!(
                    "packets go to {ip}, which is not an address of this machine. {} If {host} goes through a service \
                     such as Cloudflare, write the address of the machine in `address` of [voice]",
                    if in_container() {
                        "That is usual in a container, whose port must be published in UDP too."
                    } else {
                        "That is usual behind a router, which must send the UDP port here."
                    }
                ),
            );
        }
    }
    let local = config.bind_address().ip().is_loopback() && config.public_url.is_some();
    let behind_proxy = !config.automatic_https() && (config.domain.is_some() || local);
    if behind_proxy && config.trusted_proxies.is_empty() {
        say(
            Wrong,
            "`trusted_proxies` is empty: behind a reverse proxy, everybody seems to come from the proxy, and some hear \
             nothing"
                .into(),
        );
    }
    if is_public {
        say(
            Unsure,
            format!(
                "a firewall cannot be seen from here: UDP {port} must be open on this machine and at its host. Join a \
                 voice channel from another network: if the log then says `someone goes through HTTPS`, it is closed"
            ),
        );
    }
    found
}

/// Whether this machine has that address: nothing is sent.
fn is_here(ip: IpAddr) -> bool {
    UdpSocket::bind((ip, 0)).is_ok()
}

fn in_container() -> bool {
    ["/.dockerenv", "/run/.containerenv"].iter().any(|path| Path::new(path).exists())
}

/// Which program listens to UDP on that port.
#[cfg(target_os = "linux")]
fn holder(port: u16) -> Holder {
    use std::{fs, os::linux::fs::MetadataExt};
    let sockets = ["/proc/net/udp", "/proc/net/udp6"].map(|path| fs::read_to_string(path).unwrap_or_default());
    let sockets: Vec<_> = sockets.iter().flat_map(|table| sockets_on(table, port)).collect();
    if sockets.is_empty() {
        return Holder::Nobody;
    }
    let wanted: Vec<_> = sockets.iter().map(|(_, inode)| format!("socket:[{inode}]")).collect();
    let name = |process: &Path| fs::read_to_string(process.join("comm")).unwrap_or_default().trim().to_owned();
    let own = name(Path::new("/proc/self"));
    for process in fs::read_dir("/proc").into_iter().flatten().flatten().map(|entry| entry.path()) {
        let mut files = fs::read_dir(process.join("fd")).into_iter().flatten().flatten();
        if files
            .any(|file| fs::read_link(file.path()).is_ok_and(|to| wanted.iter().any(|w| to.as_os_str() == w.as_str())))
        {
            let name = name(&process);
            return if name == own { Holder::Server } else { Holder::Other(name) };
        }
    }
    // The service may hold rights that hide it even from its own account.
    let me = fs::metadata("/proc/self").map_or(0, |own| own.st_uid());
    if me != 0 && sockets.iter().any(|(user, _)| *user == me) { Holder::Server } else { Holder::Unknown }
}

#[cfg(not(target_os = "linux"))]
fn holder(_port: u16) -> Holder {
    Holder::Unknown
}

/// The account and the number of each socket bound to `port`, in a table of the kernel.
#[cfg(target_os = "linux")]
fn sockets_on(table: &str, port: u16) -> Vec<(u32, u64)> {
    let ending = format!(":{port:04X}");
    let read = |line: &str| {
        let fields: Vec<_> = line.split_whitespace().collect();
        let here = fields.get(1)?.ends_with(&ending);
        here.then(|| Some((fields.get(7)?.parse().ok()?, fields.get(9)?.parse().ok()?)))?
    };
    table.lines().skip(1).filter_map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn verdicts(change: impl FnOnce(&mut Config)) -> Vec<(Verdict, String)> {
        let mut config = Config::default();
        config.voice.port = Some(0);
        change(&mut config);
        voice(&config).into_iter().map(|f| (f.verdict, f.text)).collect()
    }

    fn says(found: &[(Verdict, String)], verdict: Verdict, text: &str) -> bool {
        found.iter().any(|(v, t)| *v == verdict && t.contains(text))
    }

    #[test]
    fn a_server_for_this_computer_is_fine() {
        let found = verdicts(|_| {});
        assert!(says(&found, Verdict::Good, "is free"), "{found:?}");
        assert!(says(&found, Verdict::Good, "only this computer"));
        assert!(found.iter().all(|(v, _)| *v != Verdict::Wrong));
        assert_eq!(verdicts(|c| c.voice.enabled = false).len(), 1);
    }

    #[test]
    fn what_keeps_people_from_hearing_is_said() {
        let found = verdicts(|c| {
            c.public_url = Some("https://localhost".into());
            c.voice.address = Some("not..a-name".into());
        });
        assert!(says(&found, Verdict::Wrong, "not..a-name leads to no address"), "{found:?}");
        assert!(says(&found, Verdict::Wrong, "trusted_proxies"));
        assert!(says(&found, Verdict::Unsure, "firewall"));
        // A port of somebody else, and an address that nobody has here.
        let taken = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        let found = verdicts(|c| {
            c.voice.port = Some(port);
            c.voice.address = Some("203.0.113.7".into());
        });
        assert!(says(&found, Verdict::Unsure, "not an address of this machine"), "{found:?}");
        // This test is a program of the same name as itself.
        let expected = if cfg!(target_os = "linux") { "held by the server" } else { "in use" };
        assert!(found[0].1.contains(expected), "{found:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_table_of_the_kernel_is_read() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref\n\
             61: 00000000:01BB 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 4242 2 0 0\n\
             62: 0100007F:1F90 00000000:0000 07 00000000:00000000 00:00000000 00000000     0        0 4243 2 0 0\n";
        assert_eq!(sockets_on(table, 443), [(1000, 4242)]);
        assert_eq!(sockets_on(table, 8080), [(0, 4243)]);
        assert!(sockets_on(table, 80).is_empty() && sockets_on("", 80).is_empty());
    }
}
