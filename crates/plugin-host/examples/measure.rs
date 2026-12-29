//! Cost of a call, of loading and of idling, with the real extensions.
//!
//! `cargo run --release -p turbocord-plugin-host --example measure`

use std::{
    path::Path,
    time::{Duration, Instant},
};
use turbocord_model::{InstanceId, Key, Snowflake};
use turbocord_plugin_host::*;

fn key(id: u64) -> Key {
    Key::new(InstanceId(1), Snowflake(id))
}

/// Voluntary and involuntary context switches of all threads, and resident memory.
#[cfg(target_os = "linux")]
fn activity() -> (u64, String) {
    let field = |text: &str, name: &str| {
        text.lines().find_map(|l| l.strip_prefix(name)).map(|v| v.trim().to_owned()).unwrap_or_default()
    };
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let main = std::process::id().to_string();
    let threads = std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten();
    // The main thread is the one measuring.
    let switches = threads.filter(|t| t.file_name().to_str() != Some(&main)).map(|t| {
        let text = std::fs::read_to_string(t.path().join("status")).unwrap_or_default();
        let count = |name| field(&text, name).parse::<u64>().unwrap_or(0);
        count("voluntary_ctxt_switches:") + count("nonvoluntary_ctxt_switches:")
    });
    (switches.sum(), field(&status, "VmRSS:"))
}

#[cfg(not(target_os = "linux"))]
fn activity() -> (u64, String) {
    (0, "?".into())
}

fn time<R>(what: &str, f: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let result = f();
    println!("{what:<44}{:?}", start.elapsed());
    result
}

fn main() {
    run_compiler();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
    let dir = tempfile::tempdir().unwrap();
    let open = || {
        let compiler = Compiler::Child(std::env::current_exe().unwrap());
        let config = HostConfig { dir: dir.path().into(), compiler, language: "fr".into() };
        PluginHost::new(config, |_: &str, _: Action| {}).unwrap()
    };
    println!("{:<44}{}", "memory without the host", activity().1);
    let host = time("start, no plugin", open);
    host.settle();
    println!("{:<44}{}", "memory without plugins", activity().1);
    for name in ["typing-everywhere", "deleted-messages"] {
        build::build(&root.join(name)).unwrap();
        let package = Package::from_folder(&root.join(name)).unwrap();
        println!("{name}: {} KB", package.size() / 1024);
        let consent = package.manifest.permissions.clone();
        time("  install, compiled in a child process", || host.install(package, &consent, Origin::File).unwrap());
    }
    drop(host);
    let host = time("start, two plugins", || {
        let host = open();
        host.settle();
        host
    });
    println!("{:<44}{}", "memory with two plugins", activity().1);

    let user = |id| User { id: key(id), name: "Alice".into(), bot: false, me: false };
    const N: u64 = 20_000;
    let start = Instant::now();
    for i in 0..N {
        let typing = Typing { user: user(i % 40), channel: key(100 + i % 20), guild: Some(key(1)) };
        host.dispatch(if i % 80 < 40 { Event::TypingStart(typing) } else { Event::TypingStop(typing) });
        if i % 500 == 0 {
            host.settle();
        }
    }
    println!("{:<44}{:?}", "dispatch, seen by the caller, each", start.elapsed() / N as u32);
    host.settle();
    let mut decisions: Vec<_> = (0..5_000)
        .map(|i| {
            let author = user(1);
            let message =
                Message { id: key(i), channel: key(1), guild: None, author, content: "Hello".repeat(20), sent_at: 0 };
            let start = Instant::now();
            assert_eq!(host.decide_delete(message, 0), DeleteDecision::Keep);
            start.elapsed()
        })
        .collect();
    decisions.sort();
    println!(
        "{:<44}{:?} median, {:?} p99, {:?} max",
        "deletion decision, seen by the caller", decisions[2500], decisions[4950], decisions[4999]
    );
    let start = Instant::now();
    for i in 0..1_000_000 {
        std::hint::black_box(host.decorations(Target::Message(key(i))));
    }
    println!("{:<44}{:?}", "reading decorations, each", start.elapsed() / 1_000_000);
    for info in host.list() {
        let Stats { calls, total, longest, memory, failures } = info.stats;
        println!(
            "{}: {calls} calls, {:?} each, {longest:?} at most, {} KB, {failures} failures",
            info.manifest.id,
            total / calls.max(1) as u32,
            memory / 1024
        );
    }

    // Typing expires after ten seconds; then nothing may move any more.
    std::thread::sleep(Duration::from_secs(13));
    let (before, _) = activity();
    std::thread::sleep(Duration::from_secs(10));
    let (after, memory) = activity();
    println!("{:<44}{} wake-ups in 10 s, {memory}", "idle", after - before);
}
