//! Translates the lines of the standard input and says what it cost.
//!
//!     cargo run --release -p turbocord-translate --example measure -- /tmp/packs fr en < text
//!
//! Downloads the packs that are missing from the folder. An empty line makes no request.

use futures::executor::block_on;
use std::{io::BufRead, time::Instant};
use turbocord_translate::{Ask, Language, Packs, Translator};

/// Resident memory, in megabytes, where the system says it that way.
fn memory() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS"))?;
    Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? >> 10)
}

#[tokio::main]
async fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [dir, from, to] = arguments.as_slice() else { panic!("a folder, a language and another one") };
    let language = |code: &str| Language::from_code(code).expect("a language that has a pack");
    let (from, to) = (language(from), language(to));
    let packs = Packs::new(dir);
    for missing in packs.missing(from, to) {
        eprintln!("downloading {}, {} bytes", missing.code(), Packs::size(missing));
        packs.download(&reqwest::Client::new(), missing, |_| ()).await.expect("a pack");
    }
    let before = memory();
    let translator = Translator::new(packs);
    for line in std::io::stdin().lock().lines().map_while(Result::ok).filter(|l| !l.trim().is_empty()) {
        let start = Instant::now();
        let found = Language::of(&line).map_or("?", Language::code);
        let ask =
            Ask { texts: vec![line.clone()], from: Some(from), guess: None, to, known: Vec::new(), automatic: false };
        let answer = block_on(translator.ask(ask));
        let text = answer.map(|a| a.map(|t| t.texts.concat()));
        println!(
            "{:>6} ms  {found:<2}  {}",
            start.elapsed().as_millis(),
            text.map_or_else(|_| "given up".into(), |t| t.unwrap_or_else(|e| format!("{e:?}")))
        );
    }
    let during = memory();
    drop(translator);
    std::thread::sleep(std::time::Duration::from_millis(200));
    eprintln!("memory in MB: {before:?} before, {during:?} with the models, {:?} after", memory());
}
