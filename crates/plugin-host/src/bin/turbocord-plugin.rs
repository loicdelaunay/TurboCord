//! What plugin authors need besides Cargo. See `docs/PLUGINS.md`.

use anyhow::{Result, bail};
use std::{fs, path::Path};
use turbocord_plugin_host::build;

const USAGE: &str = "usage:
  turbocord-plugin new <folder>                     create a project
  turbocord-plugin build [folder]                   write dist/plugin.wasm
  turbocord-plugin key <file>                       create the key that signs releases
  turbocord-plugin release <key> [folder] [tag]     write the files to attach to a GitHub release";

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new", dir] => {
            build::create(Path::new(dir))?;
            println!("created {dir}; next: turbocord-plugin build {dir}");
        }
        ["build"] => run_build(".")?,
        ["build", dir] => run_build(dir)?,
        ["key", path] => {
            build::create_key(Path::new(path))?;
            println!("created {path}: keep it secret and safe, updates are impossible without it");
        }
        ["release", key] => run_release(key, ".", None)?,
        ["release", key, dir] => run_release(key, dir, None)?,
        ["release", key, dir, tag] => run_release(key, dir, Some(tag))?,
        _ => bail!(USAGE),
    }
    Ok(())
}

fn run_build(dir: &str) -> Result<()> {
    let (manifest, output) = build::build(Path::new(dir))?;
    println!("{} {}: {} ({} KB)", manifest.id, manifest.version, output.display(), fs::metadata(&output)?.len() / 1024);
    for permission in &manifest.permissions {
        println!("  {permission}");
    }
    Ok(())
}

fn run_release(key: &str, dir: &str, tag: Option<&str>) -> Result<()> {
    for file in build::release(Path::new(dir), Path::new(key), tag)? {
        println!("{}", file.display());
    }
    Ok(())
}
