//! Writes what is said in a WAV file of 16 kHz, in one channel:
//!
//! ```sh
//! cargo run --release -p turbocord-speech --example hear -- <folder of the models> <file.wav> [usual languages]
//! ```

use futures::executor::block_on;
use std::{env, fs, sync::Arc, time::Instant};
use turbocord_speech::{Ask, Language, Listener, Packs};

fn main() {
    let mut words = env::args().skip(1);
    let (Some(models), Some(file)) = (words.next(), words.next()) else { return println!("hear <models> <file.wav>") };
    let bytes = fs::read(file).expect("a file");
    let start = bytes.windows(4).position(|w| w == b"data").expect("a WAV file") + 8;
    let (samples, _) = bytes[start..].as_chunks::<2>();
    let sound: Arc<[f32]> = samples.iter().map(|s| f32::from(i16::from_le_bytes(*s)) / 32768.0).collect();
    let (from, seconds) = (Instant::now(), sound.len() / 16_000);
    let listener = Listener::new(Packs::new(models));
    let ask = Ask {
        sound,
        language: None,
        likely: words.filter_map(|code| Language::from_code(&code)).collect(),
        names: Vec::new(),
        automatic: false,
    };
    println!("{:?}\n{seconds} s in {:?}", block_on(listener.ask(ask)), from.elapsed());
}
