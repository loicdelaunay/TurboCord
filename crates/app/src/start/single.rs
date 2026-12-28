//! One application per data folder: a second launch shows the first one's window.
//!
//! A locked file tells who is first. The first one also listens on a loopback
//! port, written next to the lock with a secret that only this user can read.

use anyhow::{Context, Result};
use futures::channel::mpsc;
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_secs(2);
const SECRET: usize = 32;

pub enum Launch {
    First(Instance),
    /// Another one runs, and was told to show its window.
    Second,
}

/// Holds the lock. Each item of `raised` is a second launch.
pub struct Instance {
    _lock: File,
    pub raised: mpsc::UnboundedReceiver<()>,
}

pub fn acquire(data_dir: &Path) -> Result<Launch> {
    std::fs::create_dir_all(data_dir).with_context(|| format!("cannot create {}", data_dir.display()))?;
    let lock = private(&data_dir.join("instance.lock"), false)?;
    let address = data_dir.join("instance.port");
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            // The other one may be starting or closing: it is there all the same.
            if let Err(e) = raise(&address) {
                tracing::warn!("another TurboCord runs but did not answer: {e:#}");
            }
            return Ok(Launch::Second);
        }
        // Some network file systems have no locks: better two windows than none.
        Err(TryLockError::Error(e)) => tracing::warn!("cannot lock the data folder: {e}"),
    }
    let (sender, raised) = mpsc::unbounded();
    if let Err(e) = listen(&address, sender) {
        tracing::warn!("a second launch will not show this window: {e:#}");
    }
    Ok(Launch::First(Instance { _lock: lock, raised }))
}

/// Opens a file that other users of the computer cannot read.
fn private(path: &Path, truncate: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(truncate);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).with_context(|| format!("cannot open {}", path.display()))
}

fn listen(address: &Path, raised: mpsc::UnboundedSender<()>) -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let secret = secret();
    write!(private(address, true)?, "{} {secret}", listener.local_addr()?.port())?;
    // Blocked in `accept`: it costs nothing until someone knocks.
    std::thread::Builder::new().name("single-instance".into()).spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut received = [0; SECRET];
            let _ = stream.set_read_timeout(Some(TIMEOUT));
            let known = stream.read_exact(&mut received).is_ok() && received == secret.as_bytes();
            if known && raised.unbounded_send(()).is_err() {
                return;
            }
        }
    })?;
    Ok(())
}

fn raise(address: &Path) -> Result<()> {
    let text = std::fs::read_to_string(address)?;
    let (port, secret) = text.split_once(' ').context("damaged address file")?;
    let port: u16 = port.parse()?;
    let mut stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), TIMEOUT)?;
    stream.write_all(secret.as_bytes())?;
    Ok(())
}

/// Random enough to be out of reach of the other users of this computer.
fn secret() -> String {
    use std::hash::{BuildHasher, RandomState};
    let part = || RandomState::new().hash_one(std::time::SystemTime::now());
    format!("{:016x}{:016x}", part(), part())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;

    #[test]
    fn a_second_launch_raises_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let Launch::First(mut first) = acquire(dir.path()).unwrap() else { panic!("not first") };
        assert!(matches!(acquire(dir.path()).unwrap(), Launch::Second));
        assert_eq!(futures::executor::block_on(first.raised.next()), Some(()));
        // Someone who does not know the secret is ignored.
        let text = std::fs::read_to_string(dir.path().join("instance.port")).unwrap();
        let port: u16 = text.split(' ').next().unwrap().parse().unwrap();
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap().write_all(&[b'x'; SECRET]).unwrap();
        assert!(matches!(acquire(dir.path()).unwrap(), Launch::Second));
        assert_eq!(futures::executor::block_on(first.raised.next()), Some(()));
        assert!(first.raised.try_recv().is_err());
        drop(first);
        assert!(matches!(acquire(dir.path()).unwrap(), Launch::First(_)));
    }
}
