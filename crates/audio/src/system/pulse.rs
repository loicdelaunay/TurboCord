//! PulseAudio, and PipeWire through the door it keeps for PulseAudio's clients.
//!
//! `cpal` can do it too, but does not say when the server moves us to another microphone, which can
//! be the sound of our own speakers; and it keeps several threads busy for each stream. Only the
//! messages come from the crate `pulseaudio`: one connection and one thread for each device here.

use crate::{Device, DeviceId, Devices, Error, Format, Input, OpenDevice, Output, Result, SAMPLE_RATE};
use pulseaudio::protocol::{
    self, AuthParams, AuthReply, ChannelMap, Command, CommandReply, CreatePlaybackStreamReply, CreateRecordStreamReply,
    DESCRIPTOR_SIZE, GetSinkInfo, GetSourceInfo, PlaybackStreamParams, Prop, Props, ProtocolError, PulseError,
    RecordStreamParams, SampleFormat, SampleSpec, ServerInfo, SetClientNameReply, SinkInfo, SinkInfoList, SourceInfo,
    SourceInfoList, SubscriptionEvent, SubscriptionEventFacility, SubscriptionMask, TagStructReader,
    stream::{BufferAttr, StreamFlags},
};
use std::ffi::{CStr, CString};
use std::io::{BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Instants given or taken at once: 10 ms.
const PERIOD: u32 = SAMPLE_RATE / 100;
/// A server that takes longer is stuck.
const PATIENCE: Duration = Duration::from_secs(2);
/// Of a message, in bytes. The largest are blocks of sound.
const LARGEST: usize = 1 << 20;
const SAMPLE: usize = size_of::<f32>();

pub struct Link {
    socket: BufReader<UnixStream>,
    version: u16,
    /// The number of the last question.
    asked: u32,
}

impl Link {
    pub fn open() -> Result<Self> {
        Self::open_at(&pulseaudio::socket_path_from_env().ok_or(Error::NoDevice)?)
    }

    pub fn open_at(path: &Path) -> Result<Self> {
        let cookie = pulseaudio::cookie_path_from_env().and_then(|path| std::fs::read(path).ok());
        let socket = UnixStream::connect(path).map_err(gone)?;
        socket.set_read_timeout(Some(PATIENCE)).map_err(gone)?;
        socket.set_write_timeout(Some(PATIENCE)).map_err(gone)?;
        let mut link = Self { socket: BufReader::new(socket), version: protocol::MAX_VERSION, asked: 0 };
        let auth = AuthParams {
            version: protocol::MAX_VERSION,
            supports_shm: false,
            supports_memfd: false,
            cookie: cookie.unwrap_or_default(),
        };
        let reply: AuthReply = link.ask(&Command::Auth(auth))?;
        link.version = reply.version.min(protocol::MAX_VERSION);
        let mut names = Props::new();
        names.set(Prop::ApplicationName, c"TurboCord");
        // For our own sound to be left out of what we share.
        names.set(Prop::ApplicationProcessId, CString::new(std::process::id().to_string()).unwrap_or_default());
        names.set(Prop::ApplicationIconName, c"io.github.loicdelaunay.TurboCord");
        let _: SetClientNameReply = link.ask(&Command::SetClientName(names))?;
        Ok(link)
    }

    /// Only before any stream: messages that come by themselves would be in the way.
    fn ask<R: CommandReply>(&mut self, command: &Command) -> Result<R> {
        self.asked += 1;
        protocol::write_command_message(self.socket.get_mut(), self.asked, command, self.version).map_err(refused)?;
        let (_, reply) = protocol::read_reply_message(&mut self.socket, self.version).map_err(refused)?;
        Ok(reply)
    }

    /// A question whose answer comes among everything else, with the number that is returned.
    pub fn order(&mut self, command: &Command) -> Result<u32> {
        self.asked += 1;
        protocol::write_command_message(self.socket.get_mut(), self.asked, command, self.version).map_err(refused)?;
        Ok(self.asked)
    }

    pub fn reader(&mut self) -> &mut BufReader<UnixStream> {
        &mut self.socket
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    /// To wait for as long as nothing happens. Closing the socket that it gives ends the wait.
    pub fn endless(&mut self) -> Result<UnixStream> {
        self.socket.get_ref().set_read_timeout(None).map_err(gone)?;
        self.socket.get_ref().try_clone().map_err(gone)
    }

    pub fn devices(mut self) -> Result<Devices> {
        let server: ServerInfo = self.ask(&Command::GetServerInfo)?;
        let sources: SourceInfoList = self.ask(&Command::GetSourceInfoList)?;
        let sinks: SinkInfoList = self.ask(&Command::GetSinkInfoList)?;
        let device = |name: &CStr, description: Option<CString>, default: &Option<CString>| Device {
            id: DeviceId(text(name)),
            name: text(description.as_deref().unwrap_or(name)),
            is_default: default.as_deref() == Some(name),
        };
        Ok(Devices {
            inputs: sources
                .into_iter()
                .filter(|source| !is_monitor(source))
                .map(|source| device(&source.name, source.description, &server.default_source_name))
                .collect(),
            outputs: sinks
                .into_iter()
                .map(|sink| device(&sink.name, sink.description, &server.default_sink_name))
                .collect(),
        })
    }

    /// The default microphone, unless it is what a speaker plays: then any real one.
    fn default_source(&mut self) -> Result<SourceInfo> {
        let server: ServerInfo = self.ask(&Command::GetServerInfo)?;
        let mut sources: SourceInfoList = self.ask(&Command::GetSourceInfoList)?;
        sources.retain(|source| !is_monitor(source));
        let default = sources.iter().position(|source| Some(&source.name) == server.default_source_name.as_ref());
        if sources.is_empty() { Err(Error::NoDevice) } else { Ok(sources.swap_remove(default.unwrap_or(0))) }
    }

    pub fn record(mut self, device: Option<&DeviceId>, input: Box<dyn Input>) -> Result<Box<dyn OpenDevice>> {
        let source = match device {
            Some(device) => self
                .ask::<SourceInfo>(&Command::GetSourceInfo(GetSourceInfo { index: None, name: Some(name(device)?) }))?,
            None => self.default_source()?,
        };
        if is_monitor(&source) {
            return Err(Error::NoDevice);
        }
        let format = Format { channels: u16::from(source.sample_spec.channels.clamp(1, 2)), rate: SAMPLE_RATE };
        let reply: CreateRecordStreamReply = self.ask(&Command::CreateRecordStream(RecordStreamParams {
            sample_spec: spec(format),
            channel_map: map(format),
            source_name: Some(source.name.clone()),
            buffer_attr: BufferAttr { fragment_size: PERIOD * frame(format) as u32, ..Default::default() },
            flags: StreamFlags {
                // The server must never replace a microphone that goes away: what it takes instead
                // is often what the speakers play. The stream ends, and the engine opens another.
                no_move: true,
                adjust_latency: true,
                ..Default::default()
            },
            props: title(c"Voice"),
            ..Default::default()
        }))?;
        let follows = device.is_none().then(|| source.name.clone());
        let name = source.description.as_deref().unwrap_or(&source.name);
        self.run(text(name), reply.channel, Way::In { input, format, samples: Vec::new() }, follows)
    }

    pub fn play(mut self, device: Option<&DeviceId>, output: Box<dyn Output>) -> Result<Box<dyn OpenDevice>> {
        let wanted = match device {
            Some(device) => {
                let sink = GetSinkInfo { index: None, name: Some(name(device)?) };
                Some(self.ask::<SinkInfo>(&Command::GetSinkInfo(sink))?.name)
            }
            None => None,
        };
        let format = Format { channels: 2, rate: SAMPLE_RATE };
        let period = PERIOD * frame(format) as u32;
        let reply: CreatePlaybackStreamReply = self.ask(&Command::CreatePlaybackStream(PlaybackStreamParams {
            sample_spec: spec(format),
            channel_map: map(format),
            // Without a name, the server takes the default one, and moves the stream when it changes.
            sink_name: wanted,
            buffer_attr: BufferAttr {
                target_length: 2 * period,
                pre_buffering: period,
                minimum_request_length: period,
                ..Default::default()
            },
            flags: StreamFlags { adjust_latency: true, ..Default::default() },
            props: title(c"Voice"),
            ..Default::default()
        }))?;
        // Only to show it: a server may not know yet where it plays.
        let sink = GetSinkInfo { index: Some(reply.sink_index), name: None };
        let name = match self.ask::<SinkInfo>(&Command::GetSinkInfo(sink)) {
            Ok(sink) => text(sink.description.as_deref().unwrap_or(&sink.name)),
            Err(_) => reply.sink_name.as_deref().map(text).unwrap_or_default(),
        };
        // What it asks for at first is only its own reserve.
        write_sound(self.socket.get_mut(), reply.channel, &vec![0; (reply.requested_bytes as usize).min(LARGEST)])
            .map_err(gone)?;
        self.run(name, reply.channel, Way::Out { output, format, samples: Vec::new() }, None)
    }

    /// Hands the connection to a thread.
    fn run(
        mut self,
        name: String,
        channel: u32,
        mut way: Way,
        follows: Option<CString>,
    ) -> Result<Box<dyn OpenDevice>> {
        if follows.is_some() {
            self.asked += 1;
            let command = Command::Subscribe(SubscriptionMask::SERVER);
            protocol::write_command_message(self.socket.get_mut(), self.asked, &command, self.version)
                .map_err(refused)?;
        }
        // From now on silence is normal, and the engine watches over it.
        self.socket.get_ref().set_read_timeout(None).map_err(gone)?;
        let socket = self.socket.get_ref().try_clone().map_err(gone)?;
        let (stop, outdated) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (stopped, changed) = (stop.clone(), outdated.clone());
        let thread = thread::Builder::new()
            .name("voice-pulse".into())
            .spawn(move || {
                let result = self.serve(channel, &mut way, follows.as_deref(), &changed);
                if !stopped.load(Relaxed)
                    && let Err(error) = result
                {
                    match way {
                        Way::In { mut input, .. } => input.failed(error),
                        Way::Out { mut output, .. } => output.failed(error),
                    }
                }
            })
            .map_err(gone)?;
        Ok(Box::new(Stream { name, socket, stop, outdated, thread: Some(thread) }))
    }

    /// Until something ends it.
    fn serve(&mut self, channel: u32, way: &mut Way, follows: Option<&CStr>, outdated: &AtomicBool) -> Result<()> {
        let mut message = Vec::new();
        let mut question = None;
        loop {
            let header = protocol::read_descriptor(&mut self.socket).map_err(refused)?;
            let length = header.length as usize;
            if length > LARGEST {
                return Err(Error::Lost);
            }
            message.resize(length, 0);
            self.socket.read_exact(&mut message).map_err(gone)?;
            if header.channel == channel {
                // One period often comes in several pieces: they wake the engine once.
                way.heard(&message, self.socket.buffer().is_empty());
                continue;
            }
            let mut rest = &message[..];
            // Some are unknown to the crate: nothing that matters here.
            let Ok((number, command)) = Command::read_tag_prefixed(&mut rest, self.version) else { continue };
            match command {
                Command::Request(request) if request.channel == channel => {
                    way.fill(self.socket.get_mut(), channel, request.length as usize)?;
                }
                Command::PlaybackStreamKilled(_) | Command::RecordStreamKilled(_) => return Err(Error::Lost),
                Command::SubscribeEvent(SubscriptionEvent {
                    event_facility: SubscriptionEventFacility::Server,
                    ..
                }) => {
                    self.asked += 1;
                    question = Some(self.asked);
                    let command = Command::GetServerInfo;
                    protocol::write_command_message(self.socket.get_mut(), self.asked, &command, self.version)
                        .map_err(refused)?;
                }
                Command::Reply if Some(number) == question => {
                    let server = TagStructReader::new(&mut rest, self.version).read::<ServerInfo>();
                    if let Ok(server) = server
                        && let Some(default) = server.default_source_name
                        && follows.is_some_and(|name| name != &*default)
                        // Some servers call the speakers the default microphone when there is none.
                        && !default.to_bytes().ends_with(b".monitor")
                    {
                        outdated.store(true, Relaxed);
                    }
                }
                _ => {}
            }
        }
    }
}

enum Way {
    In { input: Box<dyn Input>, format: Format, samples: Vec<f32> },
    Out { output: Box<dyn Output>, format: Format, samples: Vec<f32> },
}

impl Way {
    fn heard(&mut self, bytes: &[u8], last: bool) {
        if let Self::In { input, format, samples } = self {
            samples.extend(bytes.as_chunks::<SAMPLE>().0.iter().map(|bytes| f32::from_le_bytes(*bytes)));
            if last || samples.len() > LARGEST {
                input.heard(*format, samples);
                samples.clear();
            }
        }
    }

    fn fill(&mut self, socket: &mut UnixStream, channel: u32, length: usize) -> Result<()> {
        if let Self::Out { output, format, samples } = self {
            samples.clear();
            samples.resize(length.min(LARGEST) / frame(*format) * usize::from(format.channels), 0.0);
            output.fill(*format, samples);
            let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
            write_sound(socket, channel, &bytes).map_err(gone)?;
        }
        Ok(())
    }
}

/// An open device.
struct Stream {
    name: String,
    socket: UnixStream,
    stop: Arc<AtomicBool>,
    outdated: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl OpenDevice for Stream {
    fn name(&self) -> &str {
        &self.name
    }

    fn outdated(&mut self) -> bool {
        self.outdated.load(Relaxed)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        // Wakes the thread; the server forgets the stream along with the connection.
        let _ = self.socket.shutdown(Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn write_sound(socket: &mut UnixStream, channel: u32, bytes: &[u8]) -> std::io::Result<()> {
    let mut message = Vec::with_capacity(DESCRIPTOR_SIZE + bytes.len());
    message.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    message.extend_from_slice(&channel.to_be_bytes());
    // Neither an offset nor flags.
    message.extend_from_slice(&[0; 12]);
    message.extend_from_slice(bytes);
    socket.write_all(&message)
}

fn is_monitor(source: &SourceInfo) -> bool {
    source.monitor_of_sink_index.is_some() || source.name.to_bytes().ends_with(b".monitor")
}

/// Bytes for all channels of one instant.
fn frame(format: Format) -> usize {
    usize::from(format.channels) * SAMPLE
}

fn spec(format: Format) -> SampleSpec {
    SampleSpec { format: SampleFormat::Float32Le, channels: format.channels as u8, sample_rate: format.rate }
}

fn map(format: Format) -> ChannelMap {
    if format.channels == 1 { ChannelMap::mono() } else { ChannelMap::stereo() }
}

fn title(name: &CStr) -> Props {
    let mut props = Props::new();
    props.set(Prop::MediaName, name);
    props
}

fn text(name: &CStr) -> String {
    name.to_string_lossy().into_owned()
}

fn name(device: &DeviceId) -> Result<CString> {
    CString::new(device.0.as_str()).map_err(|_| Error::NoDevice)
}

fn gone(_: std::io::Error) -> Error {
    Error::Lost
}

fn refused(error: ProtocolError) -> Error {
    match error {
        ProtocolError::ServerError(PulseError::NoEntity) => Error::NoDevice,
        ProtocolError::ServerError(PulseError::AccessDenied | PulseError::AuthKey) => Error::Refused,
        ProtocolError::ServerError(PulseError::Busy) => Error::Busy,
        ProtocolError::Io(_) | ProtocolError::Timeout => Error::Lost,
        error => Error::Other(error.to_string()),
    }
}
