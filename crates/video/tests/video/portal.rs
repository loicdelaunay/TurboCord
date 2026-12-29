//! What a desktop does under Wayland, played by the test: it chooses a screen for the user, and
//! hands pictures over by a PipeWire of our own.

use super::*;
use kodecs_pipewire::{
    context::ContextRc,
    core::CoreRc,
    keys,
    link::Link,
    main_loop::MainLoopRc,
    properties::properties,
    spa::{
        buffer::DataType,
        param::{
            ParamType,
            format::{FormatProperties as F, MediaSubtype, MediaType},
            video::VideoFormat,
        },
        pod::{self, ChoiceValue, Object, Pod, PodBuf, Property, Value},
        utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Rectangle, SpaTypes},
    },
    stream::{Connect, OutputStream, StreamFlags, StreamState},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io::{BufRead, BufReader},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
};
use turbocord_video::{Source, numbered};
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant, fdo, message::Header};

/// Only what a program needs, no device, and no bus. `ready` once all of it is there.
const CONFIG: &str = r#"
context.properties = { core.daemon = true core.name = pipewire-0 support.dbus = false mem.allow-mlock = false }
context.spa-libs = { support.* = support/libspa-support }
context.modules = [
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-access }
    { name = libpipewire-module-metadata }
    { name = libpipewire-module-spa-node-factory }
    { name = libpipewire-module-client-node }
    { name = libpipewire-module-link-factory }
]
context.objects = [ { factory = metadata args = { metadata.name = default } } ]
context.exec = [ { path = "echo" args = "ready" } ]
"#;

pub struct Servers {
    children: Vec<Child>,
    _folder: tempfile::TempDir,
}

impl Drop for Servers {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

static SOCKET: OnceLock<PathBuf> = OnceLock::new();

/// Starts a program and gives its first line, `None` when it is not on this computer.
fn first_line(command: &mut Command) -> Option<(Child, String)> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut line = String::new();
    BufReader::new(child.stdout.take()?).read_line(&mut line).unwrap();
    Some((child, line.trim().to_owned()))
}

/// Before anything else in this program: the environment is only changed while it has one thread.
pub fn servers() -> Option<Servers> {
    let folder = tempfile::Builder::new().prefix("tcv").tempdir_in("/tmp").unwrap();
    std::fs::write(folder.path().join("pipewire.conf"), CONFIG).unwrap();
    let mut pipewire = Command::new("pipewire");
    for name in ["XDG_RUNTIME_DIR", "PIPEWIRE_RUNTIME_DIR", "PIPEWIRE_CONFIG_DIR", "XDG_CONFIG_HOME"] {
        pipewire.env(name, folder.path());
    }
    let pipewire = first_line(pipewire.env("PIPEWIRE_LOG_SYSTEMD", "false").env_remove("DBUS_SESSION_BUS_ADDRESS"));
    let bus = first_line(Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]));
    let (Some((pipewire, ready)), Some((bus, address))) = (pipewire, bus) else {
        eprintln!("skipped: no pipewire, or no dbus-daemon");
        return None;
    };
    assert_eq!(ready, "ready");
    SOCKET.set(folder.path().join("pipewire-0")).unwrap();
    #[allow(unsafe_code)]
    // SAFETY: no other thread is there yet.
    unsafe {
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address);
    }
    Some(Servers { children: vec![pipewire, bus], _folder: folder })
}

pub const TESTS: &[(&str, fn())] = &[("what_the_desktop_chose_arrives", what_the_desktop_chose_arrives)];

const DESKTOP: &str = "/org/freedesktop/portal/desktop";

type Options = HashMap<String, OwnedVariant>;

/// Stands for the desktop.
struct Portal {
    accepts: Arc<AtomicBool>,
    /// The user did not choose yet.
    hesitates: Arc<AtomicBool>,
    node: u32,
    closed: Arc<AtomicBool>,
    /// The last one.
    session: Arc<Mutex<Option<OwnedObjectPath>>>,
}

/// As the portal names them: after who asks, and what they call it.
fn place(kind: &str, header: &Header<'_>, options: &Options) -> OwnedObjectPath {
    let name = if kind == "session" { "session_handle_token" } else { "handle_token" };
    let token = String::try_from(options[name].try_clone().unwrap()).unwrap();
    let sender = header.sender().unwrap().trim_start_matches(':').replace('.', "_");
    OwnedObjectPath::try_from(format!("{DESKTOP}/{kind}/{sender}/{token}")).unwrap()
}

async fn answer(
    header: &Header<'_>,
    bus: &Connection,
    options: &Options,
    code: u32,
    results: HashMap<&str, Variant<'_>>,
) -> OwnedObjectPath {
    let place = place("request", header, options);
    let to = header.sender().cloned();
    let answer = (code, results);
    bus.emit_signal(to, &place, "org.freedesktop.portal.Request", "Response", &answer).await.unwrap();
    place
}

#[zbus::interface(name = "org.freedesktop.portal.ScreenCast")]
impl Portal {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        5
    }

    async fn create_session(
        &self,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        let session = place("session", &header, &options);
        bus.object_server().at(&session, Session(self.closed.clone())).await.unwrap();
        *self.session.lock() = Some(session.clone());
        let results = HashMap::from([("session_handle", session.as_str().into())]);
        Ok(answer(&header, bus, &options, 0, results).await)
    }

    async fn select_sources(
        &self,
        session: OwnedObjectPath,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        assert_eq!(Some(session), *self.session.lock());
        // A screen or a window, the pointer drawn in the picture.
        assert_eq!(u32::try_from(&options["types"]), Ok(3));
        assert_eq!(u32::try_from(&options["cursor_mode"]), Ok(2));
        Ok(answer(&header, bus, &options, 0, HashMap::new()).await)
    }

    async fn start(
        &self,
        _session: OwnedObjectPath,
        _parent: String,
        options: Options,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> fdo::Result<OwnedObjectPath> {
        if self.hesitates.load(Ordering::Acquire) {
            return Ok(place("request", &header, &options));
        }
        let about: HashMap<&str, Variant<'_>> = HashMap::from([("source_type", 1u32.into())]);
        let results = HashMap::from([("streams", vec![(self.node, about)].into())]);
        let code = u32::from(!self.accepts.load(Ordering::Acquire));
        Ok(answer(&header, bus, &options, code, results).await)
    }

    #[zbus(name = "OpenPipeWireRemote")]
    async fn open_pipe_wire_remote(&self, _session: OwnedObjectPath, _options: Options) -> fdo::Result<zbus::OwnedFd> {
        let socket = UnixStream::connect(SOCKET.get().unwrap()).unwrap();
        Ok(OwnedFd::from(socket).into())
    }
}

struct Session(Arc<AtomicBool>);

#[zbus::interface(name = "org.freedesktop.portal.Session")]
impl Session {
    async fn close(&self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Larger than the window that it holds, with room between rows: as some desktops do.
const SCREEN: (u32, u32) = (800, 600);
const STRIDE: u32 = 832 * 4;

/// What a desktop gives: a picture with the number that the test says, thirty times a second. Tells
/// its name in PipeWire, then runs until the program ends.
fn screen(number: Arc<AtomicU32>, tell: std::sync::mpsc::Sender<u32>) {
    let main_loop = MainLoopRc::new(None).unwrap();
    let context = ContextRc::new(&main_loop, None).unwrap();
    let socket = UnixStream::connect(SOCKET.get().unwrap()).unwrap();
    let core = context.connect_fd_rc(socket.into(), None).unwrap();
    let properties = properties! { *keys::MEDIA_TYPE => "Video", *keys::NODE_NAME => "screen" };
    let stream = OutputStream::new(core.clone(), "screen", properties).unwrap();
    let _listener = stream
        .add_listener_local()
        .param_changed(|stream, id, param| {
            if id == ParamType::Format && param.is_some() {
                stream.update_params(&[&buffers()]).unwrap();
            }
        })
        .process(move |stream| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let image = numbered::draw(number.load(Ordering::Acquire), SCREEN, 0);
            let data = buffer.data_mut(0).unwrap();
            for (to, row) in data.chunks_mut(STRIDE as usize).zip(image.pixels.chunks(SCREEN.0 as usize * 4)) {
                to[..row.len()].copy_from_slice(row);
            }
            let chunk = buffer.chunk_mut(0).unwrap();
            *chunk.offset_mut() = 0;
            *chunk.size_mut() = STRIDE * SCREEN.1;
            *chunk.stride_mut() = STRIDE as i32;
        })
        .register();
    let offer = format();
    let offers: [&Pod; 1] = [&offer];
    let flags = StreamFlags::DRIVER | StreamFlags::MAP_BUFFERS;
    stream.connect(Connect { flags, params: &offers, ..Default::default() }).unwrap();

    // There is no session manager to join the two: the test does what one would.
    let registry = core.get_registry_rc().unwrap();
    let readers = Rc::new(RefCell::new(Vec::new()));
    let _readers = registry
        .add_listener_local()
        .global({
            let readers = readers.clone();
            move |global| {
                let name = global.props.and_then(|props| props.get("node.name"));
                if name == Some("TurboCord") {
                    readers.borrow_mut().push(global.id);
                }
            }
        })
        .register();
    let (links, told) = (RefCell::new(Vec::<Link>::new()), Cell::new(false));
    let source = stream.downgrade();
    let clock = main_loop.loop_().add_timer(move |_| {
        let stream = source.upgrade().unwrap();
        if !told.get() && matches!(stream.state(), StreamState::Paused | StreamState::Streaming) {
            told.set(true);
            tell.send(stream.node_id()).unwrap();
        }
        for reader in readers.borrow_mut().drain(..) {
            links.borrow_mut().push(join(&core, stream.node_id(), reader));
        }
        if stream.state() == StreamState::Streaming {
            let _ = stream.trigger_process();
        }
    });
    let every = Duration::from_millis(33);
    clock.update_timer(Some(every), Some(every)).into_result().unwrap();
    main_loop.run();
}

fn join(core: &CoreRc, from: u32, to: u32) -> Link {
    let properties = properties! {
        "link.output.node" => from.to_string(),
        "link.input.node" => to.to_string(),
    };
    core.create_object("link-factory", &properties).unwrap()
}

fn format() -> PodBuf {
    let object = pod::object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        pod::property!(F::MediaType, Id, MediaType::Video),
        pod::property!(F::MediaSubtype, Id, MediaSubtype::Raw),
        pod::property!(F::VideoFormat, Id, VideoFormat::BGRx),
        pod::property!(F::VideoSize, Rectangle, Rectangle { width: SCREEN.0, height: SCREEN.1 }),
        pod::property!(F::VideoFramerate, Fraction, Fraction { num: 0, denom: 1 }),
        pod::property!(F::VideoMaxFramerate, Fraction, Fraction { num: 30, denom: 1 }),
    );
    PodBuf::new(&Value::Object(object)).unwrap()
}

fn buffers() -> PodBuf {
    let kinds = 1 << DataType::MemFd.as_raw();
    let kinds = Choice(ChoiceFlags::empty(), ChoiceEnum::Flags { default: kinds, flags: Vec::new() });
    let number = |key, value: u32| Property::new(key, Value::Int(value as i32));
    let object = Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        // How many, in how many parts, of what size, with what between rows, in which memory.
        properties: vec![
            number(1, 4),
            number(2, 1),
            number(3, STRIDE * SCREEN.1),
            number(4, STRIDE),
            Property::new(6, Value::Choice(ChoiceValue::Int(kinds))),
        ],
    };
    PodBuf::new(&Value::Object(object)).unwrap()
}

fn what_the_desktop_chose_arrives() {
    kodecs_pipewire::load().unwrap();
    assert!(Path::new(SOCKET.get().unwrap()).exists());
    let number = Arc::new(AtomicU32::new(1));
    let (tell, told) = std::sync::mpsc::channel();
    let drawn = number.clone();
    thread::spawn(move || screen(drawn, tell));
    let node = told.recv_timeout(LONG).unwrap();
    let (accepts, closed) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let session = Arc::<Mutex<Option<OwnedObjectPath>>>::default();
    let hesitates = Arc::new(AtomicBool::new(false));
    let portal = Portal {
        accepts: accepts.clone(),
        hesitates: hesitates.clone(),
        node,
        closed: closed.clone(),
        session: session.clone(),
    };
    let desktop = futures::executor::block_on(async {
        let bus = zbus::connection::Builder::session();
        bus.serve_at(DESKTOP, portal).name("org.freedesktop.portal.Desktop").build().await.unwrap()
    });

    let system = System::built(this_program(), Painter::default());
    let record = |sent: &Log<Sent>| {
        system.record(Source::Chooser, Settings::default(), Controls::default(), Box::new(sent.clone())).unwrap()
    };
    let stopped = |sent: &mut Sent| match sent.events.last()? {
        Event::Stopped(error) => Some(error.clone()),
        Event::Formats(_) => None,
    };
    let sent = Log::<Sent>::default();
    let _refused = record(&sent);
    assert_eq!(sent.wait("a refusal", stopped), Error::Cancelled);

    accepts.store(true, Ordering::Release);
    let (sent, seen) = (Log::<Sent>::default(), Log::<Seen>::default());
    let watching: Arc<dyn Watching> = system.watch(Box::new(seen.clone())).unwrap().into();
    watching.show(Some((1280, 720)));
    sent.change(|sent| sent.to = Some(watching));
    let recording = record(&sent);
    for next in 2..10 {
        number.store(next, Ordering::Release);
        let image =
            seen.wait("the picture", |seen| seen.images.pop().filter(|image| testing::number(image) == Some(next)));
        assert_eq!((image.width, image.height), SCREEN);
    }
    // The user ends it from the desktop.
    let session = session.lock().clone().unwrap();
    let details = (Options::new(),);
    let end = desktop.emit_signal(None::<&str>, &session, "org.freedesktop.portal.Session", "Closed", &details);
    futures::executor::block_on(end).unwrap();
    assert_eq!(sent.wait("its end", stopped), Error::Lost);

    // Or from here: the desktop is told, also while it still asks the user.
    drop(recording);
    for asking in [false, true] {
        hesitates.store(asking, Ordering::Release);
        closed.store(false, Ordering::Release);
        let sent = Log::default();
        let recording = record(&sent);
        thread::sleep(Duration::from_millis(100));
        drop(recording);
        let end = Instant::now() + LONG;
        while !closed.load(Ordering::Acquire) {
            assert!(Instant::now() < end, "the desktop still says that the screen is shared, or asks which one");
            thread::sleep(Duration::from_millis(5));
        }
        assert!(sent.get().events.iter().all(|event| !matches!(event, Event::Stopped(_))));
    }
}
