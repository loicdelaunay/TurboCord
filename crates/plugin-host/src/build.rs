//! From a plugin project to the files of a GitHub release.

use crate::{manifest::Manifest, package};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const TARGET: &str = "wasm32-unknown-unknown";

/// Wraps a core WebAssembly module built with the SDK and its `plugin.toml`.
pub fn pack(module: &[u8], manifest: &str) -> Result<Vec<u8>> {
    Manifest::parse(manifest)?;
    let component = wit_component::ComponentEncoder::default()
        .validate(true)
        .module(module)
        .context("this module was not built with the TurboCord SDK")?
        .encode()?;
    let packed = package::embed(&component, manifest);
    package::inspect(&packed)?;
    Ok(packed)
}

/// Builds the project in `dir` and writes `dist/plugin.wasm`.
pub fn build(dir: &Path) -> Result<(Manifest, PathBuf)> {
    let source = fs::read_to_string(dir.join("plugin.toml")).context("cannot read plugin.toml")?;
    let manifest = Manifest::parse(&source)?;
    let packed = pack(&fs::read(compile(dir, None)?)?, &source)?;
    let output = dir.join("dist").join("plugin.wasm");
    fs::create_dir_all(dir.join("dist"))?;
    fs::write(&output, packed)?;
    Ok((manifest, output))
}

/// Returns the module Cargo built, in the usual target directory if `None`.
pub fn compile(dir: &Path, target_dir: Option<&Path>) -> Result<PathBuf> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    if let Some(target_dir) = target_dir {
        command.env("CARGO_TARGET_DIR", target_dir);
    }
    let output = command
        .current_dir(dir)
        .args(["build", "--release", "--target", TARGET, "--message-format", "json-render-diagnostics"])
        .stderr(Stdio::inherit())
        .output()
        .context("cannot start cargo")?;
    if !output.status.success() {
        bail!("the build failed; is the target installed? rustup target add {TARGET}");
    }
    // The last library built is the plugin, after its dependencies.
    let messages = output.stdout.split(|b| *b == b'\n').rev();
    messages
        .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .find_map(|message| {
            let files = message["filenames"].as_array()?.iter().filter_map(|f| f.as_str());
            files.filter(|f| f.ends_with(".wasm")).map(PathBuf::from).next()
        })
        .context("the project builds no `cdylib`")
}

/// Creates a project from `extensions/template`. The folder names the plugin.
pub fn create(dir: &Path) -> Result<()> {
    let id = dir.file_name().and_then(|n| n.to_str()).context("give the path of a new folder")?;
    let manifest = include_str!("../../../extensions/template/plugin.toml").replace("my-plugin", id);
    Manifest::parse(&manifest).context("the name of the folder cannot be the identifier of a plugin")?;
    let cargo = include_str!("../../../extensions/template/Cargo.toml")
        .replace("name = \"template\"", &format!("name = \"{id}\""))
        .replace("path = \"../../crates/plugin-sdk\"", concat!("git = \"", env!("CARGO_PKG_REPOSITORY"), "\""));
    ensure!(!dir.exists(), "{} already exists", dir.display());
    fs::create_dir_all(dir.join("src"))?;
    fs::write(dir.join("Cargo.toml"), cargo)?;
    fs::write(dir.join("plugin.toml"), manifest)?;
    fs::write(dir.join("src/lib.rs"), include_str!("../../../extensions/template/src/lib.rs"))?;
    fs::write(dir.join(".gitignore"), "/target\n/dist\n*.key\n")?;
    Ok(())
}

/// Creates the key that signs every release of the plugin.
pub fn create_key(path: &Path) -> Result<()> {
    let keys = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path).with_context(|| format!("cannot create {}", path.display()))?;
    file.write_all(keys.sk.to_box(Some("TurboCord plugin key"))?.into_string().as_bytes())?;
    Ok(())
}

/// Builds the project and writes the four files to attach to the GitHub release
/// `tag`, `v<version>` by default.
pub fn release(dir: &Path, key: &Path, tag: Option<&str>) -> Result<Vec<PathBuf>> {
    let key = fs::read_to_string(key).with_context(|| format!("cannot read {}", key.display()))?;
    let (manifest, plugin) = build(dir)?;
    let mut written = Vec::new();
    for (name, content) in release_files(&manifest, fs::read(plugin)?, &key, tag)? {
        let path = dir.join("dist").join(name);
        fs::write(&path, content)?;
        written.push(path);
    }
    Ok(written)
}

fn release_files(manifest: &Manifest, packed: Vec<u8>, key: &str, tag: Option<&str>) -> Result<[(String, Vec<u8>); 4]> {
    let repo = manifest.repo.as_deref().context("plugin.toml needs `repo`")?;
    // Several plugins may share the releases of a repository.
    let (repo, prefix, name) = match repo.split_once('#') {
        Some((repo, name)) => (repo, format!("{name}."), name),
        None => (repo, String::new(), "plugin"),
    };
    let tag = tag.map_or_else(|| format!("v{}", manifest.version), Into::into);
    let update = serde_json::to_string_pretty(&serde_json::json!({
        "schema": 1,
        "kind": "plugin",
        "id": manifest.id,
        "version": manifest.version,
        "permissions": manifest.permissions,
        "assets": { "plugin.wasm": {
            "url": format!("https://github.com/{repo}/releases/download/{tag}/{name}.wasm"),
            "size": packed.len(),
            "sha256": package::sha256(&packed),
        } },
    }))?;

    let secret = || minisign::SecretKeyBox::from_string(key);
    // The second form asks for the password of a key made with `minisign`.
    let secret = secret()?.into_unencrypted_secret_key().or_else(|_| secret()?.into_secret_key(None))?;
    let public = minisign::PublicKey::from_secret_key(&secret)?;
    let comment = format!("{} {}", manifest.id, manifest.version);
    let signature = minisign::sign(Some(&public), &secret, update.as_bytes(), Some(&comment), None)?;

    Ok([
        (format!("{name}.wasm"), packed),
        (format!("{prefix}turbocord.json"), update.into_bytes()),
        (format!("{prefix}turbocord.json.minisig"), signature.into_string().into_bytes()),
        (format!("{prefix}turbocord.pub"), public.to_box()?.into_string().into_bytes()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn creates_a_valid_project() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("dice-roller");
        create(&project).unwrap();
        let manifest = Manifest::parse(&fs::read_to_string(project.join("plugin.toml")).unwrap()).unwrap();
        assert_eq!(manifest.id, "dice-roller");
        let cargo = fs::read_to_string(project.join("Cargo.toml")).unwrap();
        assert!(cargo.contains("name = \"dice-roller\"") && cargo.contains("sdk = { git = \"https://"), "{cargo}");
        assert!(create(&project).is_err(), "never overwrites");
        assert!(create(&dir.path().join("Not Valid")).is_err());
    }

    #[test]
    fn releases_are_signed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("my.key");
        create_key(&path).unwrap();
        assert!(create_key(&path).is_err(), "never replaces a key");
        let key = fs::read_to_string(&path).unwrap();
        let source = include_str!("../../../extensions/typing-everywhere/plugin.toml");
        let manifest = Manifest::parse(source).unwrap();

        let files = release_files(&manifest, b"code".to_vec(), &key, Some("v9")).unwrap();
        let names: Vec<_> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "typing-everywhere.wasm",
                "typing-everywhere.turbocord.json",
                "typing-everywhere.turbocord.json.minisig",
                "typing-everywhere.turbocord.pub"
            ]
        );
        let update: serde_json::Value = serde_json::from_slice(&files[1].1).unwrap();
        let asset = &update["assets"]["plugin.wasm"];
        let base = "https://github.com/loicdelaunay/TurboCord/releases/download/v9";
        assert_eq!(asset["url"], format!("{base}/typing-everywhere.wasm"));
        assert_eq!((&asset["size"], &asset["sha256"]), (&4.into(), &package::sha256(b"code").into()));
        assert_eq!(update["permissions"], serde_json::json!(["typing", "ui.decorations"]));

        let text = |i: usize| str::from_utf8(&files[i].1).unwrap();
        let public = minisign::PublicKeyBox::from_string(text(3)).unwrap().into_public_key().unwrap();
        let signature = minisign::SignatureBox::from_string(text(2)).unwrap();
        minisign::verify(&public, &signature, Cursor::new(&files[1].1), true, false, false).unwrap();
        assert!(minisign::verify(&public, &signature, Cursor::new(b"other"), true, false, false).is_err());
    }
}
