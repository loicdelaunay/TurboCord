//! A player that plays nothing, to look at the media controls without any music:
//!
//! ```sh
//! cargo run -p turbocord --example fake_player -- NAME TITLE [ARTIST] [SECONDS] [COVER]
//! ```
//! It says which orders it receives, and stops with Ctrl+C. With `HANGS=1` it is there but
//! never answers.

#[cfg(target_os = "linux")]
#[path = "../src/player/fake.rs"]
mod fake;

#[cfg(target_os = "linux")]
#[tokio::main(flavor = "current_thread")]
async fn main() -> zbus::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize, default: &'static str| args.get(i).map_or(default, String::as_str);
    let name = arg(0, "Fake");
    let track = fake::track(arg(1, "A title"), arg(2, "Someone"), arg(3, "240").parse().unwrap_or(0), arg(4, ""));
    let player = fake::Fake::start(zbus::connection::Builder::session(), name, name, track).await?;
    player.hang(std::env::var_os("HANGS").is_some());
    let mut told = 0;
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        for call in player.calls().iter().skip(told) {
            println!("{call}, read {} times", player.reads());
            told += 1;
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("only for the players of Linux");
}
