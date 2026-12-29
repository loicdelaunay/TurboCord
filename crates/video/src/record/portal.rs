//! Under Wayland the desktop asks which screen or window to share, through its portal, and hands the
//! pictures over by PipeWire. That library is only looked for here: without it, there is nothing to
//! share, and everything else works.
//!
//! Pictures come through memory that we share with the desktop, not as those of the graphics card,
//! which each driver lays out in its own way: they are copied once more.

use super::slot::{self, Reader, Writer};
use crate::{Error, Result, Settings, picture};
use ashpd::desktop::{
    PersistMode, ResponseError, Session,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use futures::StreamExt;
use kodecs_pipewire::{
    channel::{self, Receiver, Sender},
    context::ContextRc,
    core::CoreRc,
    keys,
    main_loop::MainLoopRc,
    properties::properties,
    spa::{
        buffer::{ChunkFlags, DataType},
        param::{
            ParamType,
            format::{FormatProperties as F, MediaSubtype, MediaType},
            video::{VideoFormat, VideoInfoRaw},
        },
        pod::{self, ChoiceValue, Object, Pod, PodBuf, Property, Value},
        utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Rectangle, SpaTypes},
    },
    stream::{Connect, InputStream, StreamFlags, StreamState},
};
use moq_video::{Color, I420, Size};
use std::{cell::Cell, os::fd::OwnedFd, rc::Rc, sync::Arc, thread, time::Instant};

/// Four bytes each, whose last one is of no use.
const FORMATS: [VideoFormat; 4] = [VideoFormat::BGRx, VideoFormat::RGBx, VideoFormat::BGRA, VideoFormat::RGBA];

fn other(error: impl std::fmt::Display) -> Error {
    Error::Other(error.to_string())
}

/// Of the portal: without one, or an old one, nothing can be shared.
fn refused(error: ashpd::Error) -> Error {
    match error {
        ashpd::Error::Response(ResponseError::Cancelled) => Error::Cancelled,
        ashpd::Error::Response(ResponseError::Other) => Error::Refused,
        ashpd::Error::PortalNotFound(_) => Error::Unsupported,
        other => self::other(other),
    }
}

/// Closed when it goes: the desktop then stops saying that the screen is shared.
struct Open(Arc<Session<Screencast>>);

impl Drop for Open {
    fn drop(&mut self) {
        let session = self.0.clone();
        let close = move || {
            let _ = futures::executor::block_on(session.close());
        };
        let _ = thread::Builder::new().name("portal".into()).spawn(close);
    }
}

struct Stop(Sender<()>);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// Waits for the user to choose, however long that takes.
pub async fn start(settings: &Settings) -> Result<Reader> {
    kodecs_pipewire::load().map_err(|e| {
        tracing::warn!("PipeWire: {e}");
        Error::Unsupported
    })?;
    let portal = Screencast::new().await.map_err(refused)?;
    let session = portal.create_session(Default::default()).await.map_err(refused)?;
    let session = Open(Arc::new(session));
    let cursor = if settings.cursor { CursorMode::EMBEDDED } else { CursorMode::HIDDEN };
    let options = SelectSourcesOptions::default()
        .set_cursor_mode(cursor)
        .set_sources(SourceType::MONITOR | SourceType::WINDOW)
        .set_multiple(false)
        // Asked each time: nothing is shared without a choice.
        .set_persist_mode(PersistMode::DoNot);
    let current = &*session.0;
    portal.select_sources(current, options).await.and_then(|request| request.response()).map_err(refused)?;
    let chosen = portal.start(current, None, Default::default()).await.and_then(|request| request.response());
    let chosen = chosen.map_err(refused)?;
    let node = chosen.streams().first().ok_or(Error::Cancelled)?.pipe_wire_node_id();
    let remote = portal.open_pipe_wire_remote(current, Default::default()).await.map_err(refused)?;

    let (stop, stopped) = channel::channel().map_err(other)?;
    let theirs = session.0.clone();
    let (writer, reader) = slot::slot((Stop(stop), session));
    let writer = Arc::new(writer);
    let ended = Arc::downgrade(&writer);
    // The user can end it from the desktop.
    tokio::spawn(async move {
        let Ok(mut closed) = theirs.receive_closed().await else { return };
        closed.next().await;
        if let Some(writer) = ended.upgrade() {
            writer.end(Error::Lost);
        }
    });
    let framerate = settings.framerate.max(1);
    let run = move || {
        if let Err(error) = run(remote, node, framerate, writer.clone(), stopped) {
            writer.end(error);
        }
    };
    thread::Builder::new().name("screen".into()).spawn(run).map_err(other)?;
    Ok(reader)
}

/// What arrives is only checked where it is read: the desktop is trusted, its numbers are not.
#[derive(Clone, Copy)]
struct Layout {
    format: VideoFormat,
    size: Size,
}

fn run(remote: OwnedFd, node: u32, framerate: u32, writer: Arc<Writer>, stopped: Receiver<()>) -> Result<()> {
    let main_loop = MainLoopRc::new(None).map_err(other)?;
    let context = ContextRc::new(&main_loop, None).map_err(other)?;
    let core = context.connect_fd_rc(remote, None).map_err(other)?;
    let quit = main_loop.clone();
    let _stopped = stopped.attach(main_loop.loop_(), move |()| quit.quit());
    let failed = Rc::new(Cell::new(None));
    let _stream = listen(&core, node, framerate, writer, {
        let (failed, main_loop) = (failed.clone(), main_loop.clone());
        move |error| {
            failed.set(Some(error));
            main_loop.quit();
        }
    })?;
    main_loop.run();
    failed.take().map_or(Ok(()), Err)
}

fn listen(
    core: &CoreRc,
    node: u32,
    framerate: u32,
    writer: Arc<Writer>,
    fail: impl Fn(Error) + 'static,
) -> Result<impl Sized> {
    let properties = properties! {
        *keys::NODE_NAME => "TurboCord",
        *keys::MEDIA_TYPE => "Video",
        *keys::MEDIA_CATEGORY => "Capture",
        *keys::MEDIA_ROLE => "Screen",
    };
    let stream = InputStream::new(core.clone(), "TurboCord", properties).map_err(other)?;
    let layout: Rc<Cell<Option<Layout>>> = Rc::default();
    let agreed = layout.clone();
    let start = Instant::now();
    let listener = stream
        .add_listener_local()
        .param_changed(move |stream, id, param| {
            let Some(param) = param.filter(|_| id == ParamType::Format) else { return };
            let mut info = VideoInfoRaw::new();
            if info.parse(param).is_err() || !FORMATS.contains(&info.format()) {
                return;
            }
            agreed.set(Some(Layout { format: info.format(), size: Size::new(info.size().width, info.size().height) }));
            if let Some(buffers) = buffers() {
                let _ = stream.update_params(&[&buffers]);
            }
        })
        .state_changed(move |_, _, state| match state {
            StreamState::Error(error) => {
                tracing::warn!("PipeWire: {error}");
                fail(Error::Lost);
            }
            StreamState::Unconnected => fail(Error::Lost),
            _ => {}
        })
        .process(move |stream| {
            // Only the last one is worth reading: the others go back at once.
            let mut last = None;
            while let Some(buffer) = stream.dequeue_buffer() {
                last = Some(buffer);
            }
            let (Some(buffer), Some(layout)) = (last, layout.get()) else { return };
            let seen = buffer.crop().map(|crop| {
                let (at, size) = (crop.position, crop.size);
                (at.x.max(0) as u32, at.y.max(0) as u32, size.width, size.height)
            });
            let Some(data) = buffer.datas().first() else { return };
            let (Some(chunk), Some(bytes)) = (data.chunk(), data.data()) else { return };
            // A buffer that only says that the pointer moved, or a damaged one.
            if chunk.size() == 0 || chunk.flags().contains(ChunkFlags::CORRUPTED) {
                return;
            }
            let bytes = bytes.get(chunk.offset() as usize..).unwrap_or_default();
            if let Some(planar) = layout.planar(bytes, chunk.stride(), seen)
                && let Some(frame) = picture::frame(planar, start.elapsed().as_micros() as u64)
            {
                writer.put(frame);
            }
        })
        .register();
    let offers: Vec<PodBuf> = FORMATS.into_iter().filter_map(|format| offer(format, framerate)).collect();
    let offers: Vec<&Pod> = offers.iter().map(|offer| &**offer).collect();
    let options =
        Connect { id: Some(node), flags: StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS, params: &offers };
    stream.connect(options).map_err(other)?;
    Ok((stream, listener))
}

impl Layout {
    /// `seen` is the part that holds a window, in a picture as large as the screen.
    fn planar(self, bytes: &[u8], stride: i32, seen: Option<(u32, u32, u32, u32)>) -> Option<I420> {
        let stride = u32::try_from(stride).ok().filter(|stride| *stride > 0).unwrap_or(self.size.width * 4);
        let whole = (0, 0, self.size.width, self.size.height);
        let (x, y, width, height) = seen.filter(|seen| seen.2 > 1 && seen.3 > 1).unwrap_or(whole);
        let (width, height) =
            (width.min(self.size.width.checked_sub(x)?), height.min(self.size.height.checked_sub(y)?));
        let size = Size::new(width & !1, height & !1);
        if size.width == 0 || size.height == 0 || x.checked_add(width)? > stride / 4 {
            return None;
        }
        let from = (y as usize).checked_mul(stride as usize)?.checked_add(x as usize * 4)?;
        let bytes = bytes.get(from..)?;
        let color = Color::infer(size);
        // The last row may stop short of the stride, which the conversion refuses.
        let needed = (stride as usize).checked_mul(size.height as usize)?;
        let mut longer;
        let bytes = if bytes.len() >= needed {
            bytes
        } else if bytes.len() >= needed - stride as usize + size.width as usize * 4 {
            longer = bytes.to_vec();
            longer.resize(needed, 0);
            &longer
        } else {
            return None;
        };
        match self.format {
            VideoFormat::BGRx | VideoFormat::BGRA => I420::from_bgra(bytes, stride, size, color).ok(),
            _ => I420::from_rgba(bytes, stride, size, color).ok(),
        }
    }
}

fn offer(format: VideoFormat, framerate: u32) -> Option<PodBuf> {
    let side = |length| Rectangle { width: length, height: length };
    let rate = |num| Fraction { num, denom: 1 };
    let object = pod::object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        pod::property!(F::MediaType, Id, MediaType::Video),
        pod::property!(F::MediaSubtype, Id, MediaSubtype::Raw),
        pod::property!(F::VideoFormat, Id, format),
        pod::property!(
            F::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle { width: 1920, height: 1080 },
            side(1),
            side(16384)
        ),
        // 0 is a picture each time that something changes, at most as often as the next line says.
        pod::property!(F::VideoFramerate, Choice, Range, Fraction, rate(0), rate(0), rate(1000)),
        pod::property!(F::VideoMaxFramerate, Choice, Range, Fraction, rate(framerate), rate(1), rate(framerate)),
    );
    PodBuf::new(&Value::Object(object)).ok()
}

/// Of `spa_param_buffers`: how many, in how many parts, in which kind of memory.
const BUFFERS: u32 = 1;
const BLOCKS: u32 = 2;
const DATA_TYPE: u32 = 6;

/// In memory that both can read.
fn buffers() -> Option<PodBuf> {
    let choice = |choice| Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), choice)));
    let kinds = (1 << DataType::MemFd.as_raw()) | (1 << DataType::MemPtr.as_raw());
    let object = Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![
            Property::new(BUFFERS, choice(ChoiceEnum::Range { default: 4, min: 2, max: 16 })),
            Property::new(BLOCKS, Value::Int(1)),
            Property::new(DATA_TYPE, choice(ChoiceEnum::Flags { default: kinds, flags: Vec::new() })),
        ],
    };
    PodBuf::new(&Value::Object(object)).ok()
}
