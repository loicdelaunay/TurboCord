//! With `ffmpeg`, where it is installed: most Linux systems have it, or one command away.

use super::{About, Plan, SOUND};
use crate::{Control, Failure};
use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Child, Command, Stdio},
    sync::OnceLock,
    thread,
    time::Duration,
};

fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

/// The encoder of H.264 that it has. Some systems leave the best one out.
fn encoder() -> Option<&'static str> {
    static KNOWN: OnceLock<Option<&str>> = OnceLock::new();
    *KNOWN.get_or_init(|| {
        let list = command("ffmpeg").args(["-hide_banner", "-encoders"]).output().ok()?;
        let list = String::from_utf8_lossy(&list.stdout);
        ["libx264", "libopenh264"].into_iter().find(|name| list.split_whitespace().any(|word| word == *name))
    })
}

pub fn is_available() -> bool {
    encoder().is_some()
}

/// Whatever its name is, it is a file and not an option nor an address.
fn named(path: &Path) -> std::ffi::OsString {
    let mut name = std::ffi::OsString::from("file:");
    name.push(path);
    name
}

pub fn about(path: &Path) -> Result<About, Failure> {
    let entries = "stream=width,height:stream_side_data=rotation:format=duration";
    let output = command("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", entries, "-of", "default=noprint_wrappers=1"])
        .arg(named(path))
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let value =
        |name: &str| text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('=')?.parse::<f64>().ok());
    let known = (value("width"), value("height"), value("duration").filter(|seconds| *seconds > 0.0));
    let (Some(width), Some(height), Some(seconds)) = known else { return Err(Failure::Unreadable) };
    let turned = value("rotation").is_some_and(|turn| (turn.abs() / 90.0) as i32 % 2 == 1);
    let size = (width as u32, height as u32);
    Ok(About { seconds, size: if turned { (size.1, size.0) } else { size } })
}

/// Goes away with its owner.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn encode(path: &Path, to: &Path, about: &About, plan: &Plan, control: &Control) -> Result<(), Failure> {
    let encoder = encoder().ok_or(Failure::NoTool)?;
    let (width, height) = plan.size;
    let bits = |rate: u32| rate.to_string();
    let mut command = command("ffmpeg");
    command.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"]).arg(named(path));
    // The first picture and the first sound: neither subtitles, nor what the file says of itself.
    command.args(["-map", "0:v:0", "-map", "0:a:0?", "-map_metadata", "-1", "-map_chapters", "-1"]);
    command.args(["-c:v", encoder, "-b:v", &bits(plan.bitrate)]);
    command.args(["-maxrate", &bits(plan.bitrate / 2 * 3), "-bufsize", &bits(plan.bitrate * 2)]);
    if encoder == "libx264" {
        command.args(["-preset", "veryfast"]);
    }
    command.args(["-vf", &format!("scale={width}:{height}"), "-pix_fmt", "yuv420p"]);
    command.args(["-c:a", "aac", "-b:a", &bits(SOUND), "-ac", "2"]);
    command.args(["-movflags", "+faststart", "-progress", "pipe:1", "-f", "mp4"]).arg(named(to));
    let mut running = Running(command.spawn()?);
    let (said, errors) = (running.0.stdout.take(), running.0.stderr.take());
    let errors = thread::spawn(move || {
        let mut text = String::new();
        // Enough to know why, however much it says.
        let _ = errors.map(|errors| errors.take(4000).read_to_string(&mut text));
        text
    });
    let follow = control.clone();
    let seconds = about.seconds;
    let reader = thread::spawn(move || {
        for line in BufReader::new(said?).lines().map_while(Result::ok) {
            if let Some(at) = line.strip_prefix("out_time_us=").and_then(|at| at.parse::<f64>().ok()) {
                let _ = follow.reached((at / 1e6 / seconds) as f32);
            }
        }
        Some(())
    });
    let status = loop {
        if let Some(status) = running.0.try_wait()? {
            break status;
        }
        if control.is_stopped() {
            return Err(Failure::Stopped);
        }
        thread::sleep(Duration::from_millis(30));
    };
    let _ = reader.join();
    if status.success() {
        return Ok(());
    }
    Err(Failure::Broken(errors.join().unwrap_or_default().trim().to_owned()))
}
