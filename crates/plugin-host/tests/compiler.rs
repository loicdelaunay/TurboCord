//! Compilation in a child process: this program starts itself again.

mod common;
use common::*;
use std::sync::Arc;
use turbocord_plugin_host::*;

fn main() {
    run_compiler();

    let dir = tempfile::tempdir().unwrap();
    let host = |program: std::path::PathBuf| {
        let config =
            HostConfig { dir: dir.path().join("plugins"), compiler: Compiler::Child(program), language: "en".into() };
        Arc::new(PluginHost::new(config, |_: &str, _: Action| {}).unwrap())
    };
    let package = guest(ALL);
    let consent = package.manifest.permissions.clone();

    // A compiler that fails leaves nothing behind.
    let broken = host("/nonexistent".into());
    assert!(matches!(broken.install(package.clone(), &consent, Origin::File), Err(Error::Load(_))));
    assert!(broken.list().is_empty() && !dir.path().join("plugins/guest").exists());
    drop(broken);

    let working = host(std::env::current_exe().unwrap());
    let info = working.install(package, &consent, Origin::File).unwrap();
    assert!(info.enabled && info.fault.is_none(), "{info:?}");
    assert_eq!(working.logs(0).0[0].text, "init");
    println!("compiled in a child process: ok");
}
