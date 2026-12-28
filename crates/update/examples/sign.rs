//! Signs the releases of the app, for `.github/workflows/release.yml`. See
//! `docs/RELEASING.md`. Plugins have their own tool, `turbocord-plugin`.
//!
//! The secret key is read from the `TURBOCORD_SIGNING_KEY` environment variable
//! and never written anywhere but by `keygen`, to a file that must not exist.

use anyhow::{Context, Result, bail, ensure};
use minisign::{KeyAlgorithm, KeyPair, PublicKey, SecretKey, SecretKeyBox};
use semver::Version;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use turbocord_update::{Asset, Kind, Manifest, Repo, SCHEMA};

const USAGE: &str = "\
Usage:
  sign keygen --public <file.pub> --secret <file.key>
      Creates a key pair. Keep the secret file out of the repository.

  sign app --version <x.y.z> --repo <owner/repo> --out <folder>
           --asset <target>=<file> [--asset ..]
           [--notes <file>] [--published <RFC 3339>] [--min-host <x.y.z>] [--trusted <file.pub>]
      Writes turbocord.json and turbocord.json.minisig.
      Targets: linux-x86_64, linux-x86_64-appimage, windows-x86_64, macos-aarch64, macos-x86_64.

  sign verify --trusted <file.pub> <turbocord.json>

`--trusted` fails if the secret key does not match one of the public keys of that file.
The secret key comes from the TURBOCORD_SIGNING_KEY environment variable.";

fn main() -> Result<()> {
    let mut args = Args::parse(std::env::args().skip(1))?;
    match args.command.as_str() {
        "keygen" => keygen(&args.path("public")?, &args.path("secret")?)?,
        "app" => app(&mut args)?,
        "verify" => {
            let trusted = args.path("trusted")?;
            let file = args.positional.pop().context(USAGE)?;
            verify(Path::new(&file), &trusted)?;
            println!("{file}: valid signature");
        }
        _ => bail!(USAGE),
    }
    args.finish()
}

fn keygen(public: &Path, secret: &Path) -> Result<()> {
    let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(secret).with_context(|| format!("cannot create {}", secret.display()))?;
    file.write_all(pair.sk.to_box(Some("TurboCord signing key: KEEP SECRET"))?.into_string().as_bytes())?;
    fs::write(public, pair.pk.to_box()?.into_string())?;
    println!("Public key:  {}", public.display());
    println!("Secret key:  {}  <- back it up offline, then store its content as a CI secret", secret.display());
    Ok(())
}

fn app(args: &mut Args) -> Result<()> {
    let version: Version = args.one("version")?.parse()?;
    let repo: Repo = args.one("repo")?.parse()?;
    let (out, trusted) = (args.path("out")?, args.optional("trusted")?);
    let mut assets = BTreeMap::new();
    for asset in args.many("asset") {
        let (target, file) = asset.split_once('=').context("--asset expects <target>=<file>")?;
        let file = describe(&repo, &version, Path::new(file))?;
        ensure!(assets.insert(target.to_owned(), file).is_none(), "{target} given twice");
    }
    ensure!(!assets.is_empty(), "no --asset");
    let notes = args.optional("notes")?.map(fs::read_to_string).transpose().context("cannot read the notes")?;
    let manifest = Manifest {
        schema: SCHEMA,
        kind: Kind::App,
        id: "turbocord".into(),
        version,
        published: args.optional("published")?,
        min_host: args.optional("min-host")?.map(|v| v.parse()).transpose()?,
        notes: notes.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()),
        permissions: BTreeSet::new(),
        assets,
    };

    let secret = secret_key()?;
    let json = serde_json::to_string_pretty(&manifest)?;
    let comment = format!("{repo} {}", manifest.version);
    let public = PublicKey::from_secret_key(&secret)?;
    let signature = minisign::sign(Some(&public), &secret, json.as_bytes(), Some(&comment), None)?;
    fs::create_dir_all(&out)?;
    let path = out.join("turbocord.json");
    fs::write(&path, json)?;
    fs::write(out.join("turbocord.json.minisig"), signature.into_string())?;
    if let Some(trusted) = trusted {
        verify(&path, Path::new(&trusted)).context("installed apps would refuse this release")?;
    }
    println!("turbocord {}: signed, {} file(s)", manifest.version, manifest.assets.len());
    Ok(())
}

fn describe(repo: &Repo, version: &Version, file: &Path) -> Result<Asset> {
    let bytes = fs::read(file).with_context(|| format!("cannot read {}", file.display()))?;
    let name = file.file_name().and_then(|n| n.to_str()).context("the file needs a plain name")?;
    // GitHub renames other files, and the address would be wrong.
    ensure!(
        name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')),
        "`{name}`: use letters, digits, `.`, `-` and `_` only"
    );
    Ok(Asset {
        url: format!("{}/releases/download/v{version}/{name}", repo.url()),
        size: bytes.len() as u64,
        sha256: Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect(),
    })
}

fn secret_key() -> Result<SecretKey> {
    let text = std::env::var("TURBOCORD_SIGNING_KEY").context("TURBOCORD_SIGNING_KEY is not set")?;
    let key = SecretKeyBox::from_string(text.trim())?;
    Ok(key.into_unencrypted_secret_key()?)
}

/// Checks with the code of the app, and any key of the file.
fn verify(manifest: &Path, trusted: &Path) -> Result<()> {
    let bytes = fs::read(manifest)?;
    let signature = fs::read_to_string(manifest.with_added_extension("minisig"))?;
    let signature = minisign_verify::Signature::decode(&signature)?;
    let keys = fs::read_to_string(trusted).with_context(|| format!("cannot read {}", trusted.display()))?;
    let valid = keys
        .lines()
        .filter_map(|line| minisign_verify::PublicKey::from_base64(line.trim()).ok())
        .any(|key| key.verify(&bytes, &signature, false).is_ok());
    ensure!(valid, "the signature matches no key of {}", trusted.display());
    Ok(())
}

struct Args {
    command: String,
    options: Vec<(String, String)>,
    positional: Vec<String>,
}

impl Args {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let command = args.next().context(USAGE)?;
        let (mut options, mut positional) = (Vec::new(), Vec::new());
        while let Some(arg) = args.next() {
            match arg.strip_prefix("--") {
                Some(name) => {
                    options.push((name.to_owned(), args.next().with_context(|| format!("{arg} needs a value"))?))
                }
                None => positional.push(arg),
            }
        }
        Ok(Self { command, options, positional })
    }

    fn many(&mut self, name: &str) -> Vec<String> {
        self.options.extract_if(.., |(n, _)| n == name).map(|(_, value)| value).collect()
    }

    fn optional(&mut self, name: &str) -> Result<Option<String>> {
        let mut values = self.many(name);
        ensure!(values.len() <= 1, "--{name} given twice");
        Ok(values.pop())
    }

    fn one(&mut self, name: &str) -> Result<String> {
        self.optional(name)?.with_context(|| format!("--{name} is missing\n\n{USAGE}"))
    }

    fn path(&mut self, name: &str) -> Result<PathBuf> {
        Ok(self.one(name)?.into())
    }

    /// A misspelled option must not go unnoticed in a release.
    fn finish(self) -> Result<()> {
        ensure!(self.options.is_empty() && self.positional.is_empty(), "unexpected arguments: {:?}", self.options);
        Ok(())
    }
}
