//! Screens and windows of X11. The server tells when something was drawn, and only then is the
//! picture read, through memory that we share with it.
//!
//! Under Wayland nothing of this is allowed to programs: the desktop asks the user, see `portal`.

#![allow(unsafe_code, reason = "memory shared with the display server")]

use super::{
    Need,
    slot::{self, Reader, Writer},
};
use crate::{Error, Offer, Result, Source, SourceId, picture};
use moq_video::{Color, Frame, I420, Size};
use std::{
    io::{Read, Write},
    os::{
        fd::{AsFd, AsRawFd, OwnedFd},
        unix::net::UnixStream,
    },
    ptr::NonNull,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    connection::{Connection, RequestConnection},
    errors::{ConnectError, ConnectionError, ReplyError, ReplyOrIdError},
    protocol::{
        Event,
        composite::{self, ConnectionExt as _},
        damage::{self, ConnectionExt as _},
        randr::{self, ConnectionExt as _},
        shm::{self, ConnectionExt as _},
        xfixes::{self, ConnectionExt as _},
        xproto::{
            Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, ImageFormat, ImageOrder,
            MapState, Window,
        },
    },
    rust_connection::RustConnection,
};

/// A size that changes makes another encoder and a whole picture: once it stays the same for this
/// long, rather than thirty times a second. The last picture stays meanwhile.
const SETTLED: Duration = Duration::from_millis(250);
/// Titles come from other programs.
const LONGEST: usize = 512;

/// Whether the desktop keeps the screen to itself.
fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty())
}

pub fn offers() -> Result<(Vec<Offer>, Vec<Offer>, bool)> {
    if wayland() {
        return Ok((Vec::new(), Vec::new(), true));
    }
    let display = Display::open()?;
    let screens = display.monitors()?.into_iter().map(|monitor| Offer {
        source: Source::Screen(SourceId(monitor.name.clone())),
        name: monitor.name,
        application: None,
        process: None,
        size: Some((monitor.area.2.into(), monitor.area.3.into())),
        is_default: monitor.primary,
    });
    Ok((screens.collect(), display.windows()?, false))
}

/// What a screen or a window shows now.
pub fn still(source: &Source) -> Result<Frame> {
    let mut capture = Capture::open(source, false)?;
    capture.look()?;
    capture.fetch(0)?.ok_or(Error::Lost)
}

pub fn start(source: &Source, cursor: bool, framerate: u32, need: Arc<Need>) -> Result<Reader> {
    let mut capture = Capture::open(source, cursor)?;
    let other = |e: std::io::Error| Error::Other(e.to_string());
    let (stop, told) = UnixStream::pair().map_err(other)?;
    told.set_nonblocking(true).map_err(other)?;
    let wake = stop.try_clone().map_err(other)?;
    need.on_change(move || {
        let _ = (&wake).write_all(&[CHANGED]);
    });
    let (writer, reader) = slot::slot(Stop(stop));
    let every = Duration::from_secs(1) / framerate.max(1);
    let run = move || {
        if let Err(error) = capture.run(&writer, &told, every, &need) {
            writer.end(error);
        }
    };
    thread::Builder::new().name("screen".into()).spawn(run).map_err(|e| Error::Other(e.to_string()))?;
    Ok(reader)
}

/// What wakes the thread that waits for the server.
const STOP: u8 = 0;
const CHANGED: u8 = 1;

struct Stop(UnixStream);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.write_all(&[STOP]);
    }
}

/// The server is gone, or refuses.
struct Failed(Error);

impl From<Failed> for Error {
    fn from(failed: Failed) -> Self {
        failed.0
    }
}

macro_rules! failures {
    ($($from:ty => $error:expr),* $(,)?) => { $(
        impl From<$from> for Failed {
            fn from(error: $from) -> Self {
                tracing::debug!("X11: {error}");
                Self($error)
            }
        }
    )* };
}

failures! {
    ConnectError => Error::Unsupported,
    ConnectionError => Error::Lost,
    // Mostly a window that went away meanwhile.
    ReplyError => Error::Lost,
    ReplyOrIdError => Error::Lost,
}

type Asked<T> = std::result::Result<T, Failed>;

struct Display {
    connection: RustConnection,
    root: Window,
}

struct Monitor {
    name: String,
    /// Left, top, width, height.
    area: (i16, i16, u16, u16),
    primary: bool,
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_WM_NAME,
        _NET_WM_PID,
        UTF8_STRING,
    }
}

impl Display {
    fn open() -> Asked<Self> {
        let (connection, screen) = x11rb::connect(None)?;
        let root = connection.setup().roots[screen].root;
        Ok(Self { connection, root })
    }

    fn monitors(&self) -> Asked<Vec<Monitor>> {
        let reply = self.connection.randr_get_monitors(self.root, true)?.reply()?;
        let mut monitors = Vec::new();
        for monitor in reply.monitors {
            let name = self.connection.get_atom_name(monitor.name)?.reply()?;
            monitors.push(Monitor {
                name: String::from_utf8_lossy(&name.name).into_owned(),
                area: (monitor.x, monitor.y, monitor.width, monitor.height),
                primary: monitor.primary,
            });
        }
        Ok(monitors)
    }

    fn atoms(&self) -> Asked<Atoms> {
        Ok(Atoms::new(&self.connection)?.reply()?)
    }

    fn text(&self, window: Window, name: Atom, kind: Atom) -> Option<String> {
        let property = self.connection.get_property(false, window, name, kind, 0, LONGEST as u32 / 4).ok()?;
        let value = property.reply().ok()?.value;
        (!value.is_empty()).then(|| String::from_utf8_lossy(&value).into_owned())
    }

    fn number(&self, window: Window, name: Atom) -> Option<u32> {
        let property = self.connection.get_property(false, window, name, AtomEnum::CARDINAL, 0, 1).ok()?;
        property.reply().ok()?.value32()?.next()
    }

    /// Those that the window manager lists: what it does not is a menu, a panel or invisible.
    fn windows(&self) -> Asked<Vec<Offer>> {
        let atoms = self.atoms()?;
        let list = atoms._NET_CLIENT_LIST;
        let list = self.connection.get_property(false, self.root, list, AtomEnum::WINDOW, 0, 4096)?.reply()?;
        let ids: Vec<Window> = match list.value32() {
            Some(ids) => ids.collect(),
            None => self.connection.query_tree(self.root)?.reply()?.children,
        };
        let mut windows = Vec::new();
        for id in ids {
            let seen = self.connection.get_window_attributes(id)?.reply();
            let area = self.connection.get_geometry(id)?.reply();
            let (Ok(seen), Ok(area)) = (seen, area) else { continue };
            let process = self.number(id, atoms._NET_WM_PID);
            if seen.map_state != MapState::VIEWABLE || process == Some(std::process::id()) {
                continue;
            }
            let name = self
                .text(id, atoms._NET_WM_NAME, atoms.UTF8_STRING)
                .or_else(|| self.text(id, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into()));
            // Two texts that end with a zero: the instance, and the application.
            let class = self.text(id, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into());
            let application = class.and_then(|class| Some(class.split('\0').nth(1)?.to_owned()));
            let Some(name) = name.or_else(|| application.clone()) else { continue };
            windows.push(Offer {
                source: Source::Window(name_of(id, process)),
                name,
                application: application.filter(|name| !name.is_empty()),
                process,
                size: Some((area.width.into(), area.height.into())),
                is_default: false,
            });
        }
        Ok(windows)
    }
}

/// The number of a window goes to the next program that comes once its own has left: whose window it
/// was says whether it is still the one that was chosen.
fn name_of(window: Window, process: Option<u32>) -> SourceId {
    SourceId(process.map_or_else(|| window.to_string(), |process| format!("{window} {process}")))
}

fn named(SourceId(name): &SourceId) -> Option<(Window, Option<u32>)> {
    let Some((window, process)) = name.split_once(' ') else { return Some((name.parse().ok()?, None)) };
    Some((window.parse().ok()?, Some(process.parse().ok()?)))
}

enum Target {
    /// Read from the root window, which holds what every other one shows.
    Monitor(String),
    /// Read from the picture that the server keeps of it, even behind others.
    Window { window: Window, pixmap: Option<u32> },
}

struct Capture {
    display: Display,
    target: Target,
    /// Within what is read.
    area: (i16, i16, u16, u16),
    memory: Option<Shared>,
    damage: damage::Damage,
    cursor: Option<Cursor>,
    pixels: Vec<u8>,
    start: Instant,
    /// The window or the screen changed place, size or state.
    moved: bool,
    /// When the window last changed size: someone is still pulling its border.
    pulled: Option<Instant>,
    /// Something was drawn since the last picture.
    drawn: bool,
    /// No picture was given in this size yet: one is, even when nobody looks, for the size to be
    /// known and announced to those who may.
    first: bool,
}

struct Cursor {
    image: xfixes::GetCursorImageReply,
    /// Where it was drawn last, in the picture. `None` outside.
    at: Option<(i32, i32)>,
}

impl Capture {
    fn open(source: &Source, cursor: bool) -> Result<Self> {
        if wayland() {
            return Err(Error::Unsupported);
        }
        let display = Display::open()?;
        let capture = Self::prepare(display, source, cursor);
        capture.map_err(|Failed(error)| if error == Error::Lost { Error::NoSource } else { error })
    }

    fn prepare(display: Display, source: &Source, cursor: bool) -> Asked<Self> {
        let connection = &display.connection;
        let setup = connection.setup();
        // Every desktop for twenty years: 32 bits, blue first.
        let layout = setup.pixmap_formats.iter().find(|format| format.depth == 24);
        if setup.image_byte_order != ImageOrder::LSB_FIRST || layout.is_none_or(|layout| layout.bits_per_pixel != 32) {
            return Err(Failed(Error::Unsupported));
        }
        for extension in [damage::X11_EXTENSION_NAME, composite::X11_EXTENSION_NAME, xfixes::X11_EXTENSION_NAME] {
            if connection.extension_information(extension)?.is_none() {
                return Err(Failed(Error::Unsupported));
            }
        }
        connection.xfixes_query_version(5, 0)?.reply()?;
        connection.damage_query_version(1, 1)?.reply()?;
        connection.composite_query_version(0, 4)?.reply()?;
        let (target, drawable) = match source {
            Source::Screen(SourceId(name)) => {
                let events = randr::NotifyMask::SCREEN_CHANGE | randr::NotifyMask::CRTC_CHANGE;
                connection.randr_select_input(display.root, events)?;
                (Target::Monitor(name.clone()), display.root)
            }
            Source::Window(id) => {
                let (window, process) = named(id).ok_or(Failed(Error::NoSource))?;
                // Told of its end before anything is asked about it: another window may get its number.
                let events = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
                connection.change_window_attributes(window, &events)?.check()?;
                if display.number(window, display.atoms()?._NET_WM_PID) != process {
                    return Err(Failed(Error::NoSource));
                }
                connection.composite_redirect_window(window, composite::Redirect::AUTOMATIC)?.check()?;
                (Target::Window { window, pixmap: None }, window)
            }
            _ => return Err(Failed(Error::Unsupported)),
        };
        let damage = connection.generate_id()?;
        connection.damage_create(damage, drawable, damage::ReportLevel::NON_EMPTY)?.check()?;
        let cursor = if cursor {
            connection.xfixes_select_cursor_input(display.root, xfixes::CursorNotifyMask::DISPLAY_CURSOR)?;
            Some(Cursor { image: connection.xfixes_get_cursor_image()?.reply()?, at: None })
        } else {
            None
        };
        Ok(Self {
            display,
            target,
            area: (0, 0, 0, 0),
            memory: None,
            damage,
            cursor,
            pixels: Vec::new(),
            start: Instant::now(),
            moved: true,
            pulled: None,
            drawn: true,
            first: true,
        })
    }

    fn run(&mut self, writer: &Writer, told: &UnixStream, every: Duration, need: &Need) -> Result<()> {
        let mut due = Instant::now();
        loop {
            self.events()?;
            let now = Instant::now();
            let needed = need.get() || self.first;
            if now >= due && needed {
                due = if now.duration_since(due) < every { due + every } else { now + every };
                if self.moved && self.pulled.is_none_or(|at| now.duration_since(at) > SETTLED) {
                    self.look()?;
                }
                if self.point()? || self.drawn {
                    let micros = now.duration_since(self.start).as_micros() as u64;
                    if let Some(frame) = self.fetch(micros)? {
                        self.first = false;
                        writer.put(frame);
                    }
                }
            }
            // The server does not say that the pointer moved: with one, its place is asked as many
            // times a second as there are pictures. Else, only something new wakes this thread.
            let busy = needed && (self.cursor.is_some() || self.drawn || self.moved);
            let wait = busy.then(|| due.saturating_duration_since(Instant::now()));
            self.display.connection.flush().map_err(Failed::from)?;
            if !wait_for(&self.display.connection, told, wait) {
                return Ok(());
            }
        }
    }

    /// Everything that the server said since.
    fn events(&mut self) -> Asked<()> {
        while let Some(event) = self.display.connection.poll_for_event()? {
            match event {
                Event::DamageNotify(_) => self.drawn = true,
                Event::ConfigureNotify(event) => {
                    if (event.width & !1, event.height & !1) != (self.area.2, self.area.3) {
                        self.pulled = (self.area.2 > 0).then(Instant::now);
                        (self.moved, self.first) = (true, true);
                    }
                }
                Event::MapNotify(_) | Event::UnmapNotify(_) => (self.moved, self.pulled) = (true, None),
                Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_) => self.moved = true,
                Event::DestroyNotify(event) => {
                    if matches!(&self.target, Target::Window { window, .. } if *window == event.window) {
                        return Err(Failed(Error::Lost));
                    }
                }
                Event::XfixesCursorNotify(_) => {
                    if let Some(cursor) = &mut self.cursor {
                        cursor.image = self.display.connection.xfixes_get_cursor_image()?.reply()?;
                        self.drawn |= cursor.at.is_some();
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Where what we capture is now, and how large.
    fn look(&mut self) -> Asked<()> {
        (self.moved, self.pulled) = (false, None);
        let connection = &self.display.connection;
        let area = match &mut self.target {
            Target::Monitor(name) => {
                let monitors = self.display.monitors()?;
                let Some(monitor) = monitors.into_iter().find(|monitor| monitor.name == *name) else {
                    return Err(Failed(Error::Lost));
                };
                monitor.area
            }
            Target::Window { window, pixmap } => {
                if let Some(pixmap) = pixmap.take() {
                    connection.free_pixmap(pixmap)?;
                }
                let seen = connection.get_window_attributes(*window)?.reply()?;
                if seen.map_state != MapState::VIEWABLE {
                    // Minimized: the last picture stays until it comes back.
                    self.area = (0, 0, 0, 0);
                    return Ok(());
                }
                let named = connection.generate_id()?;
                connection.composite_name_window_pixmap(*window, named)?.check()?;
                *pixmap = Some(named);
                let area = connection.get_geometry(*window)?.reply()?;
                let border = area.border_width as i16;
                (border, border, area.width, area.height)
            }
        };
        // Colours are shared by four points.
        let area = (area.0, area.1, area.2 & !1, area.3 & !1);
        if area.2 != self.area.2 || area.3 != self.area.3 {
            let size = usize::from(area.2) * usize::from(area.3) * 4;
            if let Some(former) = self.memory.take() {
                connection.shm_detach(former.segment)?;
            }
            // Not there through a network, for instance: pictures then come with the answers.
            self.memory = if size > 0 { Shared::new(&self.display.connection, size) } else { None };
        }
        self.area = area;
        self.drawn = true;
        Ok(())
    }

    /// Whether the pointer moved, over what we capture.
    fn point(&mut self) -> Asked<bool> {
        let Some(cursor) = &mut self.cursor else { return Ok(false) };
        let window = match self.target {
            Target::Monitor(_) => self.display.root,
            Target::Window { window, .. } => window,
        };
        let pointer = self.display.connection.query_pointer(window)?.reply()?;
        let (mut x, mut y) = (i32::from(pointer.win_x), i32::from(pointer.win_y));
        if let Target::Monitor(_) = self.target {
            (x, y) = (x - i32::from(self.area.0), y - i32::from(self.area.1));
        }
        let inside = (0..i32::from(self.area.2)).contains(&x) && (0..i32::from(self.area.3)).contains(&y);
        let at = (inside && pointer.same_screen).then_some((x, y));
        Ok(std::mem::replace(&mut cursor.at, at) != at)
    }

    /// `None` while there is nothing to see.
    fn fetch(&mut self, micros: u64) -> Result<Option<Frame>> {
        let (x, y, width, height) = self.area;
        if width == 0 || height == 0 {
            self.drawn = false;
            return Ok(None);
        }
        let drawable = match self.target {
            Target::Monitor(_) => self.display.root,
            Target::Window { pixmap: Some(pixmap), .. } => pixmap,
            Target::Window { .. } => return Ok(None),
        };
        // Before reading: what is drawn meanwhile will be told again.
        self.drawn = false;
        match self.read(drawable, (x, y, width, height)) {
            Ok(()) => {}
            // Resized between two requests: the server is about to say so.
            Err(_) if !matches!(self.target, Target::Monitor(_)) && self.still_there() => {
                self.moved = true;
                return Ok(None);
            }
            Err(Failed(error)) => return Err(error),
        }
        let size = Size::new(width.into(), height.into());
        let pixels = match &mut self.memory {
            Some(memory) => memory.bytes(),
            None => &mut self.pixels[..],
        };
        if let Some(Cursor { image, at: Some(at) }) = &self.cursor {
            draw(pixels, (width.into(), height.into()), image, *at);
        }
        let planar = I420::from_bgra(pixels, u32::from(width) * 4, size, Color::infer(size));
        Ok(picture::frame(planar.map_err(|e| Error::Other(e.to_string()))?, micros))
    }

    fn still_there(&self) -> bool {
        let Target::Window { window, .. } = self.target else { return false };
        self.display.connection.get_window_attributes(window).is_ok_and(|asked| asked.reply().is_ok())
    }

    fn read(&mut self, drawable: u32, (x, y, width, height): (i16, i16, u16, u16)) -> Asked<()> {
        let connection = &self.display.connection;
        connection.damage_subtract(self.damage, x11rb::NONE, x11rb::NONE)?;
        let format = ImageFormat::Z_PIXMAP;
        if let Some(memory) = &self.memory {
            let segment = memory.segment;
            connection.shm_get_image(drawable, x, y, width, height, !0, format.into(), segment, 0)?.reply()?;
            return Ok(());
        }
        self.pixels = connection.get_image(format, drawable, x, y, width, height, !0)?.reply()?.data;
        if self.pixels.len() < usize::from(width) * usize::from(height) * 4 {
            return Err(Failed(Error::Unsupported));
        }
        Ok(())
    }
}

/// The pointer, whose colours are already multiplied by how opaque they are.
fn draw(pixels: &mut [u8], (width, height): (i32, i32), image: &xfixes::GetCursorImageReply, at: (i32, i32)) {
    let (left, top) = (at.0 - i32::from(image.xhot), at.1 - i32::from(image.yhot));
    let rows = image.cursor_image.chunks_exact(usize::from(image.width).max(1));
    for (y, row) in (top..).zip(rows) {
        if !(0..height).contains(&y) {
            continue;
        }
        for (x, color) in (left..).zip(row).filter(|(x, _)| (0..width).contains(x)) {
            let [blue, green, red, opaque] = color.to_le_bytes();
            if opaque == 0 {
                continue;
            }
            let from = (y * width + x) as usize * 4;
            let Some(pixel) = pixels.get_mut(from..from + 3) else { continue };
            for (under, over) in pixel.iter_mut().zip([blue, green, red]) {
                *under = over.saturating_add((u32::from(*under) * u32::from(255 - opaque) / 255) as u8);
            }
        }
    }
}

/// `false` when it is time to stop.
fn wait_for(connection: &RustConnection, told: &UnixStream, most: Option<Duration>) -> bool {
    let poll = |fd: &dyn AsRawFd| libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let mut files = [poll(&connection.stream().as_fd()), poll(told)];
    // Rounded up: a hair too early would turn in circles until it is time.
    let most = most.map_or(-1, |most| most.as_micros().div_ceil(1000).min(60_000) as i32);
    // SAFETY: two files that live as long as this call.
    unsafe { libc::poll(files.as_mut_ptr(), 2, most) };
    let mut said = [CHANGED; 16];
    let read = (&*told).read(&mut said).unwrap_or(1);
    read > 0 && !said.contains(&STOP)
}

/// Memory that the display server writes and we read.
struct Shared {
    at: NonNull<u8>,
    size: usize,
    segment: shm::Seg,
    _file: OwnedFd,
}

// SAFETY: this memory belongs to whoever holds the value.
unsafe impl Send for Shared {}

impl Shared {
    /// `None` where the server is on another computer, or too old.
    fn new(connection: &RustConnection, size: usize) -> Option<Self> {
        let version = connection.shm_query_version().ok()?.reply().ok()?;
        if (version.major_version, version.minor_version) < (1, 2) {
            return None;
        }
        let segment = connection.generate_id().ok()?;
        let reply = connection.shm_create_segment(segment, size as u32, false).ok()?.reply().ok()?;
        let file = reply.shm_fd;
        let mode = libc::PROT_READ | libc::PROT_WRITE;
        // SAFETY: a new file of that size, that nothing makes shorter: the server only fills it.
        let at = unsafe { libc::mmap(std::ptr::null_mut(), size, mode, libc::MAP_SHARED, file.as_raw_fd(), 0) };
        if at == libc::MAP_FAILED {
            return None;
        }
        Some(Self { at: NonNull::new(at.cast())?, size, segment, _file: file })
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: mapped until `self` goes. The server only writes there between a request and its
        // answer, for which we wait before coming here.
        unsafe { std::slice::from_raw_parts_mut(self.at.as_ptr(), self.size) }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: mapped once, unmapped once.
        unsafe { libc::munmap(self.at.as_ptr().cast(), self.size) };
    }
}
