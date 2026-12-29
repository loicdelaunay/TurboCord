//! PulseAudio, and PipeWire which speaks its language: each program that plays is recorded by
//! itself, where it enters the speaker, and mixed with the others. So ours is simply not asked for,
//! and nothing changes in what the user hears.

use super::{Heard, Why};
use crate::{Error, Format, Input, Result, SAMPLE_RATE, system::pulse::Link};
use pulseaudio::protocol::{
    self, ChannelMap, Command, CreateRecordStreamReply, Prop, Props, RecordStreamParams, SampleFormat, SampleSpec,
    SinkInputInfoList, SubscriptionMask, TagStructReader,
    stream::{BufferAttr, StreamFlags},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::Read,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
};

const FORMAT: Format = Format { channels: 2, rate: SAMPLE_RATE };
/// Bytes of 10 ms.
const PERIOD: usize = 480 * 2 * 4;
/// What one program may be ahead of the others, in samples of both channels: 100 ms.
const AHEAD: usize = 2 * 4800;
/// Programs at once.
const MOST: usize = 32;
/// Of a message, in bytes.
const LARGEST: usize = 1 << 20;

pub fn open(heard: Heard, input: Box<dyn Input>) -> Result<Box<dyn Send>, Why> {
    // Without a sound server there is nothing to record from: a sound card only plays.
    record(Link::open().map_err(|_| Why::Unsupported)?, heard, input)
}

fn record(mut link: Link, heard: Heard, input: Box<dyn Input>) -> Result<Box<dyn Send>, Why> {
    let mask = SubscriptionMask::SINK_INPUT;
    link.order(&Command::Subscribe(mask))?;
    link.order(&Command::GetSinkInputInfoList)?;
    let socket = link.endless()?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let mut mixer = Mixer { link, heard, input, asked: HashMap::new(), playing: HashMap::new(), mixed: Vec::new() };
    let run = move || {
        let result = mixer.run();
        if !stopped.load(Relaxed)
            && let Err(error) = result
        {
            mixer.input.failed(error);
        }
    };
    let thread = thread::Builder::new().name("shared-sound".into()).spawn(run).map_err(|_| Error::Lost)?;
    Ok(Box::new(Recorder { socket, stop, thread: Some(thread) }))
}

struct Recorder {
    socket: UnixStream,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        // Wakes the thread; the server forgets the streams along with the connection.
        let _ = self.socket.shutdown(Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Mixer {
    link: Link,
    heard: Heard,
    input: Box<dyn Input>,
    /// Questions about a program, without an answer yet: which one it is.
    asked: HashMap<u32, u32>,
    /// By the number of its recording.
    playing: HashMap<u32, Playing>,
    mixed: Vec<f32>,
}

struct Playing {
    /// Its number in the server.
    program: u32,
    waiting: VecDeque<f32>,
}

impl Mixer {
    fn run(&mut self) -> Result<()> {
        let mut message = Vec::new();
        loop {
            let header = protocol::read_descriptor(self.link.reader()).map_err(|_| Error::Lost)?;
            let length = header.length as usize;
            if length > LARGEST {
                return Err(Error::Lost);
            }
            message.resize(length, 0);
            self.link.reader().read_exact(&mut message).map_err(|_| Error::Lost)?;
            if header.channel != u32::MAX {
                self.sound(header.channel, &message);
                continue;
            }
            let mut rest = &message[..];
            let Ok((number, command)) = Command::read_tag_prefixed(&mut rest, self.link.version()) else { continue };
            match command {
                Command::SubscribeEvent(_) => {
                    // One plays, stops, or changes: the whole list says it all, whatever was missed.
                    self.link.order(&Command::GetSinkInputInfoList)?;
                }
                Command::RecordStreamKilled(channel) => {
                    self.playing.remove(&channel);
                }
                Command::Reply => {
                    let mut reader = TagStructReader::new(&mut rest, self.link.version());
                    if let Some(program) = self.asked.remove(&number) {
                        if let Ok(reply) = reader.read::<CreateRecordStreamReply>() {
                            let playing = Playing { program, waiting: VecDeque::new() };
                            self.playing.insert(reply.channel, playing);
                        }
                    } else if let Ok(all) = reader.read::<SinkInputInfoList>() {
                        self.follow(&all)?;
                    }
                }
                // One that went away between the list and our question.
                Command::Error(_) => {
                    self.asked.remove(&number);
                }
                _ => {}
            }
        }
    }

    /// Records those that began to play. The server ends by itself the recording of the others.
    fn follow(&mut self, all: &SinkInputInfoList) -> Result<()> {
        let known: HashSet<u32> =
            self.playing.values().map(|playing| playing.program).chain(self.asked.values().copied()).collect();
        for program in all.iter().filter(|program| !known.contains(&program.index)) {
            if self.asked.len() + self.playing.len() >= MOST {
                break;
            }
            // One whose process is not said is left out: it may be us through another door.
            let Some(process) = process(&program.props) else { continue };
            // Us alone, not what we started: a browser may have been, by a click on a link.
            let ours = process == std::process::id();
            if ours || matches!(self.heard, Heard::Program(wanted) if !is_within(process, wanted)) {
                continue;
            }
            let mut props = Props::new();
            props.set(Prop::MediaName, c"Shared sound");
            let number = self.link.order(&Command::CreateRecordStream(RecordStreamParams {
                sample_spec: SampleSpec {
                    format: SampleFormat::Float32Le,
                    channels: FORMAT.channels as u8,
                    sample_rate: FORMAT.rate,
                },
                channel_map: ChannelMap::stereo(),
                buffer_attr: BufferAttr { fragment_size: PERIOD as u32, ..Default::default() },
                flags: StreamFlags { adjust_latency: true, ..Default::default() },
                // Of the speaker where that program plays, whichever it is.
                direct_on_input_index: Some(program.index),
                props,
                ..Default::default()
            }))?;
            self.asked.insert(number, program.index);
        }
        let there: HashSet<u32> = all.iter().map(|program| program.index).collect();
        self.playing.retain(|_, playing| there.contains(&playing.program));
        Ok(())
    }

    fn sound(&mut self, channel: u32, bytes: &[u8]) {
        let Some(playing) = self.playing.get_mut(&channel) else { return };
        playing.waiting.extend(bytes.as_chunks::<4>().0.iter().map(|bytes| f32::from_le_bytes(*bytes)));
        // They play into the same speaker, at the same pace: what all of them have is mixed at once.
        // One that has nothing for a while, paused, does not hold the others back for long.
        let most = self.playing.values().map(|playing| playing.waiting.len()).max().unwrap_or(0);
        let least = self.playing.values().map(|playing| playing.waiting.len()).min().unwrap_or(0);
        let count = least.max(most.saturating_sub(AHEAD)) & !1;
        if count == 0 {
            return;
        }
        self.mixed.clear();
        self.mixed.resize(count, 0.0);
        for playing in self.playing.values_mut() {
            let count = count.min(playing.waiting.len());
            for (mixed, sample) in self.mixed.iter_mut().zip(playing.waiting.drain(..count)) {
                *mixed += sample;
            }
        }
        self.mixed.iter_mut().for_each(|sample| *sample = sample.clamp(-1.0, 1.0));
        self.input.heard(FORMAT, &self.mixed);
    }
}

fn process(props: &Props) -> Option<u32> {
    let text = props.get(Prop::ApplicationProcessId)?;
    std::str::from_utf8(text).ok()?.trim_end_matches('\0').parse().ok()
}

/// Whether a process is that one, or was started by it: browsers play from another one than that of
/// their window.
fn is_within(process: u32, parent: u32) -> bool {
    let mut current = process;
    for _ in 0..32 {
        if current == parent {
            return true;
        }
        // "number (name) state parent …", where the name may hold anything.
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{current}/stat")) else { return false };
        let above = stat.rsplit(')').next().and_then(|rest| rest.split_whitespace().nth(1)?.parse().ok());
        match above {
            Some(above) if above > 1 => current = above,
            _ => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Output,
        share::{
            BITRATE, Encoder,
            tests::{Log, strength},
        },
    };
    use std::{
        f32::consts::TAU,
        path::PathBuf,
        process::{Child, Command as Program, Stdio},
        time::{Duration, Instant},
    };

    /// Stops with the test.
    struct Running(Child);

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A sound server of our own, whose speaker is silent.
    struct Server {
        _running: Running,
        folder: tempfile::TempDir,
        socket: PathBuf,
    }

    impl Server {
        fn start() -> Option<Self> {
            let folder = tempfile::tempdir().unwrap();
            let socket = folder.path().join("socket");
            let door = format!("module-native-protocol-unix auth-anonymous=1 socket={}", socket.display());
            let mut server = Program::new("pulseaudio");
            server.args(["-n", "--daemonize=no", "--exit-idle-time=-1", "--use-pid-file=no", "-L", &door]);
            server.args(["-L", "module-null-sink sink_name=speakers", "-L", "module-null-sink sink_name=other"]);
            for name in ["HOME", "XDG_RUNTIME_DIR", "PULSE_RUNTIME_PATH", "PULSE_STATE_PATH"] {
                server.env(name, folder.path());
            }
            let Ok(child) = server.stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
                eprintln!("skipped: no pulseaudio");
                return None;
            };
            let running = Running(child);
            let end = Instant::now() + Duration::from_secs(60);
            while Link::open_at(&socket).is_err() {
                assert!(Instant::now() < end, "pulseaudio did not start");
                thread::sleep(Duration::from_millis(20));
            }
            Some(Self { _running: running, folder, socket })
        }

        /// Another program that plays a tone. `through` a shell, whose number is not the one that
        /// plays.
        fn plays(&self, tone: f32, sink: &str, through: bool) -> Running {
            let path = self.folder.path().join(format!("{tone}"));
            let samples = (0..48_000 * 60).flat_map(|i| {
                let sample = (0.2 * (TAU * tone * i as f32 / 48_000.0).sin() * 32767.0) as i16;
                [sample, sample].into_iter().flat_map(i16::to_le_bytes)
            });
            std::fs::write(&path, samples.collect::<Vec<u8>>()).unwrap();
            let args = format!("--rate=48000 --channels=2 --format=s16le --device={sink} --latency-msec=30");
            let line = format!("pacat --server=unix:{} -p {args} {}", self.socket.display(), path.display());
            let line = if through { format!("{line} & wait") } else { format!("exec {line}") };
            let mut shell = Program::new("sh");
            Running(shell.args(["-c", &line]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
        }

        fn share(&self, heard: Heard) -> (Box<dyn Send>, Log) {
            let log = Log::default();
            let encoder = Encoder::new(BITRATE, Box::new(log.clone())).unwrap();
            (record(Link::open_at(&self.socket).unwrap(), heard, Box::new(encoder)).unwrap(), log)
        }
    }

    /// What this program plays: the voices of a call.
    struct Voices(f32, usize);

    impl Output for Voices {
        fn fill(&mut self, format: Format, samples: &mut [f32]) {
            for instant in samples.chunks_mut(usize::from(format.channels)) {
                instant.fill(0.2 * (TAU * self.0 * self.1 as f32 / format.rate as f32).sin());
                self.1 += 1;
            }
        }
        fn failed(&mut self, _: Error) {}
    }

    /// Until the last half second holds these tones, and not those.
    #[track_caller]
    fn hears(log: &Log, with: &[f32], without: &[f32]) {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let [left, right] = log.heard(25);
            let (left, right) = (|tone| strength(&left[4800.min(left.len())..], tone), |tone| strength(&right, tone));
            if with.iter().all(|tone| left(*tone) > 0.15 && right(*tone) > 0.1)
                && without.iter().all(|tone| left(*tone) < 0.01)
            {
                return;
            }
            let all: Vec<_> = with.iter().chain(without).map(|tone| (*tone, left(*tone))).collect();
            assert!(Instant::now() < end, "with {with:?}, without {without:?}: {all:?}");
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn everything_but_the_call_is_shared() {
        let Some(server) = Server::start() else { return };
        let _call = Link::open_at(&server.socket).unwrap().play(None, Box::new(Voices(3000.0, 0))).unwrap();
        let film = server.plays(500.0, "speakers", false);
        let (_computer, everything) = server.share(Heard::Computer);
        hears(&everything, &[500.0], &[3000.0]);
        // From another speaker, started later, by a program of a program.
        let music = server.plays(1300.0, "other", true);
        hears(&everything, &[500.0, 1300.0], &[3000.0]);

        let (_one, alone) = server.share(Heard::Program(music.0.id()));
        hears(&alone, &[1300.0], &[500.0, 3000.0]);
        // Even when we are asked for ourselves, with those that we started.
        let (_us, ours) = server.share(Heard::Program(std::process::id()));
        hears(&ours, &[500.0, 1300.0], &[3000.0]);
        drop(film);
        hears(&everything, &[1300.0], &[500.0, 3000.0]);
        assert_eq!(everything.0.lock().failed, None);

        let frames = &everything.0.lock().frames;
        let gaps = frames.windows(2).filter(|two| two[1].0.wrapping_sub(two[0].0) != 960).count();
        println!("{} frames, {gaps} pauses", frames.len());
        drop(server);
    }

    #[test]
    fn a_server_that_stops_is_said() {
        let Some(server) = Server::start() else { return };
        let (_all, log) = server.share(Heard::Computer);
        drop(server);
        let end = Instant::now() + Duration::from_secs(60);
        while log.0.lock().failed != Some(Error::Lost) {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(5));
        }
    }
}
