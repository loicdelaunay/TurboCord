//! The distributed file: a WebAssembly component carrying its own manifest.
//!
//! One file means one hash: the permissions shown to the user cannot come from
//! anywhere but the code that will use them.

use crate::manifest::{Manifest, ManifestError};
use wasmparser::{BinaryReaderError, Encoding, Operator, Parser, Payload};

const SECTION: &str = "turbocord:manifest";

pub const MAX_PACKAGE: usize = 8 << 20;
const MAX_MANIFEST: usize = 64 << 10;
/// Compiler bugs that escape the sandbox have so far needed extreme inputs,
/// which no reasonable plugin contains.
const MAX_FUNCTIONS: usize = 30_000;
const MAX_FUNCTION_SIZE: usize = 256 << 10;
const MAX_JUMP_TABLE: u32 = 8_192;
const MAX_NESTED: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    #[error("the file is larger than {} MB", MAX_PACKAGE >> 20)]
    TooLarge,
    #[error("not a WebAssembly component")]
    NotAComponent,
    #[error("invalid WebAssembly: {0}")]
    Malformed(#[from] BinaryReaderError),
    #[error("the code exceeds a limit: {0}")]
    Excessive(&'static str),
    #[error("the component carries no manifest, or several")]
    NoManifest,
    #[error("the file does not have the expected SHA-256")]
    Hash,
    #[error(transparent)]
    Manifest(#[from] ManifestError),
}

/// Appends the manifest to a component.
#[cfg(feature = "tool")]
pub fn embed(component: &[u8], manifest: &str) -> Vec<u8> {
    fn number(out: &mut Vec<u8>, mut n: usize) {
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }
    let mut content = Vec::with_capacity(manifest.len() + 32);
    number(&mut content, SECTION.len());
    content.extend_from_slice(SECTION.as_bytes());
    content.extend_from_slice(manifest.as_bytes());
    let mut out = component.to_vec();
    out.push(0);
    number(&mut out, content.len());
    out.extend(content);
    out
}

/// Checks everything that can be checked without compiling, and returns the manifest.
pub fn inspect(bytes: &[u8]) -> Result<Manifest, PackageError> {
    if bytes.len() > MAX_PACKAGE {
        return Err(PackageError::TooLarge);
    }
    if !Parser::is_component(bytes) {
        return Err(PackageError::NotAComponent);
    }
    let (mut depth, mut nested, mut functions) = (0usize, 0usize, 0usize);
    let mut manifest: Option<&[u8]> = None;
    for payload in Parser::new(0).parse_all(bytes) {
        match payload? {
            Payload::Version { encoding: Encoding::Component | Encoding::Module, .. } => {}
            Payload::ModuleSection { .. } | Payload::ComponentSection { .. } => {
                depth += 1;
                nested += 1;
                if nested > MAX_NESTED {
                    return Err(PackageError::Excessive("nested modules"));
                }
            }
            Payload::End(_) => depth = depth.saturating_sub(1),
            Payload::CustomSection(section) if depth == 0 && section.name() == SECTION => {
                if section.data().len() > MAX_MANIFEST || manifest.is_some() {
                    return Err(PackageError::NoManifest);
                }
                manifest = Some(section.data());
            }
            Payload::CodeSectionEntry(body) => {
                functions += 1;
                if functions > MAX_FUNCTIONS {
                    return Err(PackageError::Excessive("number of functions"));
                }
                if body.range().len() > MAX_FUNCTION_SIZE {
                    return Err(PackageError::Excessive("size of a function"));
                }
                let mut operators = body.get_operators_reader()?;
                while !operators.eof() {
                    if let Operator::BrTable { targets } = operators.read()?
                        && targets.len() > MAX_JUMP_TABLE
                    {
                        return Err(PackageError::Excessive("size of a jump table"));
                    }
                }
            }
            _ => {}
        }
    }
    let manifest = manifest.ok_or(PackageError::NoManifest)?;
    let source = std::str::from_utf8(manifest).map_err(|_| PackageError::NoManifest)?;
    Ok(Manifest::parse(source)?)
}

/// A verified plugin file, ready to be shown to the user and installed.
#[cfg(feature = "runtime")]
#[derive(Clone, Debug)]
pub struct Package {
    pub manifest: Manifest,
    /// Lower-case hexadecimal.
    pub sha256: String,
    pub(crate) bytes: Vec<u8>,
}

#[cfg(feature = "runtime")]
impl Package {
    /// `expected` is the SHA-256 announced by the signed update manifest or the
    /// user; without one the file is only checked for being well formed.
    pub fn open(bytes: Vec<u8>, expected: Option<&str>) -> Result<Self, PackageError> {
        if bytes.len() > MAX_PACKAGE {
            return Err(PackageError::TooLarge);
        }
        let sha256 = sha256(&bytes);
        if expected.is_some_and(|e| !e.eq_ignore_ascii_case(&sha256)) {
            return Err(PackageError::Hash);
        }
        Ok(Self { manifest: inspect(&bytes)?, sha256, bytes })
    }

    pub fn size(&self) -> usize {
        self.bytes.len()
    }
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    Sha256::digest(bytes).iter().fold(String::with_capacity(64), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}
