//! Cisco's build of OpenH264, for computers whose system has no H.264 codec.
//!
//! Cisco pays the patent fees of H.264 for this very file, on conditions: each user downloads it
//! from Cisco, can turn it off and on again, and reads [`NOTICE`] where they do so, with [`LICENCE`].
//! So it is never in our packages, and being on the disk is the same as being turned on: turning it
//! off deletes it. This crate has no network: the caller gets [`Build::url`], after an explicit
//! consent, and gives the bytes to [`OpenH264::install`].

use bzip2_rs::DecoderReader;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

/// To be shown word for word next to the switch.
pub const NOTICE: &str = "OpenH264 Video Codec provided by Cisco Systems, Inc.";
/// To be shown as a whole from the same place, as published on openh264.org.
pub const LICENCE: &str = include_str!("../openh264-licence.txt");
pub const VERSION: &str = "2.7.0";
/// Where Cisco publishes it. The only host it may come from, over HTTPS, without a redirect.
pub const HOST: &str = "ciscobinary.openh264.org";

/// One file of Cisco.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Build {
    /// Once unpacked. `.bz2` is added on the server.
    pub name: &'static str,
    /// To download, in bytes.
    pub size: u64,
    packed: &'static str,
    unpacked_size: u64,
    unpacked: &'static str,
}

/// The one for this computer. A new version of Cisco only comes with a new version of ours: its
/// hashes have to be here.
pub const BUILD: Option<Build> = if cfg!(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")) {
    Some(Build {
        name: "libopenh264-2.7.0-linux64.8.so",
        size: 628_667,
        packed: "44ad0dd2c5af2bac84d26f89f2eb4e268708b8739323d15d33837f7221ce4980",
        unpacked_size: 1_701_040,
        unpacked: "1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3",
    })
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some(Build {
        name: "openh264-2.7.0-win64.dll",
        size: 456_237,
        packed: "7073fda55e904ac515f787d9728c4bcf9965ec7c91c9f84eae3f260ef9b9b37c",
        unpacked_size: 975_352,
        unpacked: "0ef5e7f3b38753b15c13afa0418d4d7805fa228e6adfd3e425bbf758cff1c288",
    })
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some(Build {
        name: "libopenh264-2.7.0-mac-arm64.dylib",
        size: 467_536,
        packed: "c9f2338359093a3e0628e01717be373c6948994a6070a706d303f052013e2b5f",
        unpacked_size: 1_208_304,
        unpacked: "2e1ae3cd10c08328ca03a1f304fd2a1a2a7e5658c6d5a8582101a963f7995ef0",
    })
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    Some(Build {
        name: "libopenh264-2.7.0-mac-x64.dylib",
        size: 545_598,
        packed: "ad0da308841f532c14eaf6aee7c2284761862c834561ad2b7af1bfaae13b9130",
        unpacked_size: 1_398_128,
        unpacked: "31d38bcbe9348e9b44ca38dd08fa1e2af79ffce6521276449ef05e3cd39136f4",
    })
} else {
    None
};

impl Build {
    pub fn url(&self) -> String {
        format!("https://{HOST}/{}.bz2", self.name)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    /// Cisco makes none for this kind of computer.
    #[error("there is no build for this system")]
    Impossible,
    /// Cut short, or not from Cisco. Nothing was kept.
    #[error("the file is not the expected one")]
    Damaged,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// The folder where it is, or would be.
#[derive(Clone, Debug)]
pub struct OpenH264 {
    dir: Arc<Path>,
    build: Option<Build>,
}

impl OpenH264 {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into().into(), build: BUILD }
    }

    /// Whether it is downloaded, which means turned on. What it contains is checked by [`Self::library`].
    pub fn is_installed(&self) -> bool {
        self.build.is_some_and(|build| fs::metadata(self.dir.join(build.name)).is_ok_and(|m| m.is_file()))
    }

    /// Keeps what was downloaded, if it is what we expect.
    pub fn install(&self, packed: &[u8]) -> Result<(), InstallError> {
        let build = self.build.ok_or(InstallError::Impossible)?;
        if packed.len() as u64 != build.size || hash(packed) != build.packed {
            return Err(InstallError::Damaged);
        }
        let mut library = Vec::with_capacity(build.unpacked_size as usize);
        DecoderReader::new(packed).take(build.unpacked_size + 1).read_to_end(&mut library)?;
        if hash(&library) != build.unpacked {
            return Err(InstallError::Damaged);
        }
        fs::create_dir_all(&self.dir)?;
        let part = self.dir.join(format!("{}.part", build.name));
        let kept = fs::write(&part, &library).and_then(|()| fs::rename(&part, self.dir.join(build.name)));
        if kept.is_err() {
            // Half of a file, on a disk that is full.
            let _ = fs::remove_file(part);
        }
        Ok(kept?)
    }

    /// The library to load. Read again each time: one that changed on the disk is deleted, and has
    /// to be downloaded again.
    pub fn library(&self) -> Option<PathBuf> {
        let build = self.build?;
        let path = self.dir.join(build.name);
        let content = fs::read(&path).ok()?;
        if hash(&content) == build.unpacked {
            return Some(path);
        }
        let _ = fs::remove_file(&path);
        None
    }

    /// Turns it off: deletes it, with those of former versions. Windows refuses while it is in use:
    /// stop the videos first.
    pub fn remove(&self) -> io::Result<()> {
        match fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `bzip2` of "not a codec\n".
    const PACKED: &[u8] = &[
        66, 90, 104, 57, 49, 65, 89, 38, 83, 89, 180, 180, 168, 72, 0, 0, 4, 81, 128, 0, 16, 64, 0, 46, 1, 132, 0, 32,
        0, 34, 3, 71, 164, 32, 201, 136, 198, 151, 83, 1, 175, 23, 114, 69, 56, 80, 144, 180, 180, 168, 72,
    ];
    const SMALL: Build = Build {
        name: "small.so",
        size: PACKED.len() as u64,
        packed: "da5c5010952c72cc05ff078e3e1a529efd5cfd8a70da462d4c016eefe4925a1c",
        unpacked_size: 12,
        unpacked: "20eb195860f4c60e1b496c45f11819dcffb97b7eef3e8ae1cb03480f14d147de",
    };

    #[test]
    fn only_the_expected_file_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let codec = OpenH264 { build: Some(SMALL), ..OpenH264::new(folder.path().join("codecs")) };
        assert!(!codec.is_installed() && codec.library().is_none());
        codec.remove().expect("nothing to delete");

        let mut damaged = PACKED.to_vec();
        damaged[20] ^= 1;
        for wrong in [&damaged[..], &PACKED[..30], b""] {
            assert!(matches!(codec.install(wrong), Err(InstallError::Damaged)));
        }
        assert!(!codec.is_installed());

        codec.install(PACKED).unwrap();
        let library = codec.library().unwrap();
        assert_eq!(fs::read(&library).unwrap(), b"not a codec\n");

        fs::write(&library, b"something else").unwrap();
        assert_eq!(codec.library(), None);
        assert!(!codec.is_installed(), "deleted, to be offered again");

        // What cannot be written, on a full disk for instance, leaves nothing behind.
        fs::create_dir(folder.path().join("codecs").join(SMALL.name)).unwrap();
        assert!(matches!(codec.install(PACKED), Err(InstallError::Io(_))));
        assert_eq!(fs::read_dir(folder.path().join("codecs")).unwrap().count(), 1);
        fs::remove_dir(folder.path().join("codecs").join(SMALL.name)).unwrap();

        codec.install(PACKED).unwrap();
        codec.remove().unwrap();
        assert!(!codec.is_installed());
    }

    #[test]
    fn the_licence_is_the_one_of_cisco() {
        assert!(LICENCE.contains(NOTICE));
        if let Some(build) = BUILD {
            assert!(build.name.contains(VERSION) && build.url().starts_with("https://ciscobinary.openh264.org/"));
            assert_eq!((build.packed.len(), build.unpacked.len()), (64, 64));
        }
    }

    /// With the real one, downloaded by hand: `OPENH264=file.bz2 cargo test -- --ignored cisco`.
    #[test]
    #[ignore = "needs the file of Cisco"]
    fn the_file_of_cisco_is_accepted() {
        let packed = fs::read(std::env::var_os("OPENH264").expect("OPENH264")).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let codec = OpenH264::new(folder.path());
        codec.install(&packed).unwrap();
        assert!(codec.library().is_some());
    }
}
