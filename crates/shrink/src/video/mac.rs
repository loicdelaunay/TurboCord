//! With `avconvert`, which comes with macOS. It knows a few sizes rather than bits: the largest one that fits is
//! kept. `ffmpeg` does better, for those who have it.

use super::{About, Plan, ffmpeg};
use crate::{Control, Failure};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

const TOOL: &str = "/usr/bin/avconvert";

pub fn is_available() -> bool {
    ffmpeg::is_available() || Path::new(TOOL).exists()
}

pub fn about(path: &Path) -> Result<About, Failure> {
    if ffmpeg::is_available() {
        return ffmpeg::about(path);
    }
    read(&mut File::open(path)?).ok_or(Failure::Unreadable)
}

pub fn encode(path: &Path, to: &Path, about: &About, plan: &Plan, control: &Control) -> Result<(), Failure> {
    if ffmpeg::is_available() {
        return ffmpeg::encode(path, to, about, plan, control);
    }
    const PRESETS: [(u32, &str); 4] =
        [(360, "PresetLowQuality"), (480, "Preset640x480"), (540, "Preset960x540"), (720, "Preset1280x720")];
    let preset = PRESETS.iter().find(|(side, _)| plan.side <= *side).map_or("Preset1920x1080", |(_, name)| name);
    // It does not replace a file.
    std::fs::remove_file(to)?;
    let mut running = Command::new(TOOL)
        .args(["--preset", preset, "--source"])
        .arg(path)
        .arg("--output")
        .arg(to)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let expected = f64::from(plan.bitrate) * about.seconds / 8.0;
    let status = loop {
        if let Some(status) = running.try_wait()? {
            break status;
        }
        let written = to.metadata().map_or(0, |file| file.len()) as f64;
        // It does not say how far it is: what is written gives an idea.
        if let Err(stopped) = control.reached((written / expected).min(0.95) as f32) {
            let _ = running.kill();
            let _ = running.wait();
            return Err(stopped);
        }
        thread::sleep(Duration::from_millis(50));
    };
    if !status.success() {
        let mut said = String::new();
        let _ = running.stderr.take().map(|errors| errors.take(2000).read_to_string(&mut said));
        return Err(Failure::Broken(format!("avconvert: {status} {}", said.trim())));
    }
    control.reached(1.0)
}

/// The length and the size, from the boxes of an MP4 or MOV file: the only ones this tool reads.
fn read(file: &mut (impl Read + Seek)) -> Option<About> {
    let end = file.seek(SeekFrom::End(0)).ok()?;
    let moov = find(file, (0, end), b"moov")?;
    let place = find(file, moov, b"mvhd")?;
    let mvhd = bytes(file, place, 40)?;
    let number = |at: usize, long: bool| -> Option<f64> {
        let all = mvhd.get(at..at + if long { 8 } else { 4 })?;
        Some(all.iter().fold(0u64, |sum, byte| sum << 8 | u64::from(*byte)) as f64)
    };
    let long = *mvhd.first()? == 1;
    let (scale, duration) =
        if long { (number(20, false)?, number(24, true)?) } else { (number(12, false)?, number(16, false)?) };
    let (mut from, mut size) = (moov.0, None);
    while let Some(trak) = find(file, (from, moov.1), b"trak") {
        from = trak.1;
        let place = find(file, trak, b"tkhd")?;
        let tkhd = bytes(file, place, 104)?;
        let start = if *tkhd.first()? == 1 { 52 } else { 40 };
        let part = |at: usize| Some(i32::from_be_bytes(tkhd.get(start + at..start + at + 4)?.try_into().ok()?));
        // In sixteenths of sixteen bits. A matrix that swaps the axes turns it.
        let (width, height, turned) = (part(36)? >> 16, part(40)? >> 16, part(0)? == 0 && part(4)? != 0);
        if width > 0 && height > 0 {
            let (width, height) = (width as u32, height as u32);
            size = Some(if turned { (height, width) } else { (width, height) });
            break;
        }
    }
    let seconds = duration / scale;
    Some(About { seconds, size: size? }).filter(|about| about.seconds.is_finite() && about.seconds > 0.0)
}

/// Where the content of a box is, within these places.
fn find(file: &mut (impl Read + Seek), (mut at, end): (u64, u64), name: &[u8; 4]) -> Option<(u64, u64)> {
    while at + 8 <= end {
        let head = bytes(file, (at, end), 16)?;
        let short = u64::from(u32::from_be_bytes(head.get(..4)?.try_into().ok()?));
        let (start, size) = match short {
            0 => (8, end - at),
            1 => (16, u64::from_be_bytes(head.get(8..16)?.try_into().ok()?)),
            size => (8, size),
        };
        let next = at.checked_add(size).filter(|next| size >= start && *next <= end)?;
        if &head[4..8] == name {
            return Some((at + start, next));
        }
        at = next;
    }
    None
}

/// The first bytes there, as many as there are.
fn bytes(file: &mut (impl Read + Seek), (from, to): (u64, u64), count: u64) -> Option<Vec<u8>> {
    let mut read = Vec::new();
    file.seek(SeekFrom::Start(from)).ok()?;
    file.take(count.min(to - from)).read_to_end(&mut read).ok()?;
    Some(read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_says_what_it_is() {
        let card = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/card.mp4");
        let about = read(&mut File::open(card).unwrap()).unwrap();
        assert!((about.seconds - 3.0).abs() < 0.2 && about.size == (640, 360), "{about:?}");
        assert_eq!(read(&mut std::io::Cursor::new(vec![0; 64])), None);
        assert_eq!(read(&mut std::io::Cursor::new(b"\0\0\0\x08moov\xff\xff\xff\xffmvhd".to_vec())), None);
    }
}
