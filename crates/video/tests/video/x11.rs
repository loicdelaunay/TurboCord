//! Real screens and windows, in an X server of our own.

use super::*;
use std::{
    io::Read,
    process::{Child, Command, Stdio},
};
use turbocord_video::{Offer, Source, numbered};
use x11rb::{
    COPY_DEPTH_FROM_PARENT,
    connection::Connection,
    protocol::xproto::{
        AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateGCAux, CreateWindowAux, Gcontext, ImageFormat,
        PropMode, StackMode, Window as Id, WindowClass,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

pub struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Before anything else in this program: the environment is only changed while it has one thread.
pub fn server() -> Option<Server> {
    let mut command = Command::new("Xvfb");
    // It would otherwise begin again each time that its last program leaves.
    command.args(["-noreset", "-displayfd", "1", "-screen", "0", "1280x720x24", "-nolisten", "tcp"]);
    let mut child = match command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
        Ok(child) => child,
        Err(_) => {
            eprintln!("skipped: no Xvfb");
            return None;
        }
    };
    let mut said = Vec::new();
    let mut output = child.stdout.take()?;
    while !said.contains(&b'\n') {
        let mut some = [0; 16];
        let count = output.read(&mut some).unwrap();
        assert!(count > 0, "Xvfb did not start");
        said.extend_from_slice(&some[..count]);
    }
    let display = format!(":{}", String::from_utf8(said).unwrap().trim());
    #[allow(unsafe_code)]
    // SAFETY: no other thread is there yet.
    unsafe {
        std::env::set_var("DISPLAY", display);
        std::env::remove_var("WAYLAND_DISPLAY");
    }
    Some(Server(child))
}

pub const TESTS: &[(&str, fn())] = &[
    ("screens_and_windows_are_listed", screens_and_windows_are_listed),
    ("a_screen_arrives_and_rests", a_screen_arrives_and_rests),
    ("a_window_is_seen_behind_others_until_it_closes", a_window_is_seen_behind_others_until_it_closes),
    ("the_pointer_is_there_when_asked", the_pointer_is_there_when_asked),
    ("a_window_that_took_the_number_of_another_is_not_shared", a_window_that_took_the_number_of_another_is_not_shared),
];

/// A window of another program: only its process number says that it is not ours.
struct Window {
    connection: Arc<RustConnection>,
    root: Id,
    id: Id,
    gc: Gcontext,
}

impl Window {
    fn open(title: &str, (x, y, width, height): (i16, i16, u16, u16)) -> Self {
        let (connection, screen) = x11rb::connect(None).unwrap();
        let root = connection.setup().roots[screen].root;
        let (id, gc) = (connection.generate_id().unwrap(), connection.generate_id().unwrap());
        let look = CreateWindowAux::new().background_pixel(0x0020_4060);
        connection
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                id,
                root,
                x,
                y,
                width,
                height,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &look,
            )
            .unwrap();
        connection.create_gc(gc, id, &CreateGCAux::new()).unwrap();
        let text = |name: AtomEnum, value: &[u8]| {
            connection.change_property8(PropMode::REPLACE, id, name, AtomEnum::STRING, value).unwrap();
        };
        text(AtomEnum::WM_NAME, title.as_bytes());
        text(AtomEnum::WM_CLASS, b"test\0Test program\0");
        connection.map_window(id).unwrap();
        connection.sync().unwrap();
        Self { connection: Arc::new(connection), root, id, gc }
    }

    fn draw(&self, number: u32) {
        let area = self.connection.get_geometry(self.id).unwrap().reply().unwrap();
        let image = numbered::draw(number, (area.width.into(), area.height.into()), 0);
        self.connection
            .put_image(ImageFormat::Z_PIXMAP, self.id, self.gc, area.width, area.height, 0, 0, 0, 24, &image.pixels)
            .unwrap()
            .check()
            .unwrap();
    }

    fn change(&self, how: ConfigureWindowAux) {
        self.connection.configure_window(self.id, &how).unwrap().check().unwrap();
    }

    /// Says whose it is, as every toolkit does.
    fn belongs_to(&self, process: u32) {
        let name = self.connection.intern_atom(false, b"_NET_WM_PID").unwrap().reply().unwrap().atom;
        let set = self.connection.change_property32(PropMode::REPLACE, self.id, name, AtomEnum::CARDINAL, &[process]);
        set.unwrap().check().unwrap();
    }

    fn source(&self) -> Source {
        Source::Window(turbocord_video::SourceId(self.id.to_string()))
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.connection.destroy_window(self.id).unwrap().check().unwrap();
    }
}

fn system() -> System {
    System::built(this_program(), Painter::default())
}

fn screen(system: &System) -> Offer {
    system.offers().unwrap().screens.remove(0)
}

fn screens_and_windows_are_listed() {
    let ours = Window::open("Ours", (0, 0, 10, 10));
    ours.belongs_to(std::process::id());
    let theirs = Window::open("Théirs".trim(), (100, 50, 640, 360));
    let system = system();
    let offers = system.offers().unwrap();
    assert!(!offers.chooser);
    let [screen] = &offers.screens[..] else { panic!("{offers:?}") };
    assert_eq!((screen.size, screen.name.is_empty()), (Some((1280, 720)), false));
    let [window] = &offers.windows[..] else { panic!("{offers:?}") };
    assert_eq!((&window.source, window.size), (&theirs.source(), Some((640, 360))));
    assert_eq!(window.application.as_deref(), Some("Test program"));

    theirs.draw(1234);
    let still = system.preview(&window.source, (320, 320)).unwrap();
    assert_eq!((still.width, still.height, testing::number(&still)), (320, 180, Some(1234)));
    let still = system.preview(&screen.source, (160, 90)).unwrap();
    assert_eq!((still.width, still.height), (160, 90));
    assert_eq!(system.preview(&Source::Window(turbocord_video::SourceId("77".into())), (9, 9)), Err(Error::NoSource));
}

/// A capture of `source`, shown by a decoder.
fn show(system: &System, source: Source, settings: Settings) -> (Box<dyn Recording>, Log<Sent>, Log<Seen>) {
    let (sent, seen) = (Log::<Sent>::default(), Log::<Seen>::default());
    let watching: Arc<dyn Watching> = system.watch(Box::new(seen.clone())).unwrap().into();
    watching.show(Some((1280, 720)));
    sent.change(|sent| sent.to = Some(watching));
    let recording = system.record(source, settings, Controls::default(), Box::new(sent.clone())).unwrap();
    (recording, sent, seen)
}

#[track_caller]
fn arrives(seen: &Log<Seen>, number: u32) -> Image {
    seen.wait("the picture", |seen| seen.images.pop().filter(|image| testing::number(image) == Some(number)))
}

/// As a real program does when it is asked: what it drew while it was hidden, or in another size,
/// is not kept.
#[track_caller]
fn redraws(window: &Window, seen: &Log<Seen>, number: u32, width: u32) -> Image {
    let end = Instant::now() + LONG;
    loop {
        window.draw(number);
        std::thread::sleep(Duration::from_millis(50));
        let image = seen.get().images.pop();
        if let Some(image) = image.filter(|image| image.width == width && testing::number(image) == Some(number)) {
            return image;
        }
        assert!(Instant::now() < end, "never: {number}");
    }
}

fn a_screen_arrives_and_rests() {
    let system = system();
    let window = Window::open("Whole screen", (0, 0, 1280, 720));
    window.draw(1);
    let settings = Settings { cursor: false, ..Settings::default() };
    let (recording, sent, seen) = show(&system, screen(&system).source, settings);
    for number in 1..20 {
        window.draw(number);
        let image = arrives(&seen, number);
        assert_eq!((image.width, image.height), (1280, 720));
    }
    // Nothing moves any more: no picture is even read, and the last one is only sent again.
    let before = sent.get().pictures.len();
    let from = sent.get().pictures.last().unwrap().timestamp;
    sent.wait("four seconds", |sent| (sent.pictures.last()?.timestamp - from > 4 * 90_000).then_some(()));
    assert!(sent.get().pictures.len() - before < 14);
    window.draw(77);
    arrives(&seen, 77);
    // Nobody looks: nothing is read either, until somebody does.
    recording.control(Controls { wanted: [false; 2], ..Controls::default() });
    window.draw(78);
    recording.control(Controls::default());
    arrives(&seen, 78);
    // Its size is known before anybody looks: that is how they learn that there is something.
    let nobody = Controls { wanted: [false; 2], ..Controls::default() };
    let unseen = Log::<Sent>::default();
    let other = system.record(window.source(), settings, nobody, Box::new(unseen.clone())).unwrap();
    unseen.wait("its size", formats);
    assert!(unseen.get().pictures.is_empty());
    drop(other);
}

fn a_window_is_seen_behind_others_until_it_closes() {
    let system = system();
    let window = Window::open("Behind", (40, 40, 640, 360));
    window.draw(5);
    let above = Window::open("Above", (0, 0, 1280, 720));
    let (_recording, sent, seen) = show(&system, window.source(), Settings { cursor: false, ..Settings::default() });
    redraws(&window, &seen, 6, 640);
    window.change(ConfigureWindowAux::new().x(300).stack_mode(StackMode::BELOW));
    window.draw(7);
    arrives(&seen, 7);
    window.change(ConfigureWindowAux::new().width(800).height(600));
    assert_eq!(redraws(&window, &seen, 8, 800).height, 600);
    // Minimized: the last picture stays, and it goes on afterwards.
    window.connection.unmap_window(window.id).unwrap().check().unwrap();
    window.connection.map_window(window.id).unwrap().check().unwrap();
    redraws(&window, &seen, 9, 800);
    drop(window);
    let error = sent.wait("its end", |sent| match sent.events.last()? {
        Event::Stopped(error) => Some(error.clone()),
        Event::Formats(_) => None,
    });
    assert_eq!(error, Error::Lost);
    drop(above);
}

fn the_pointer_is_there_when_asked() {
    let system = system();
    let window = Window::open("Plain", (0, 0, 1280, 720));
    window.draw(0);
    let warp = |x, y| {
        window.connection.warp_pointer(x11rb::NONE, window.root, 0, 0, 0, 0, x, y).unwrap().check().unwrap();
    };
    warp(400, 300);
    for cursor in [false, true] {
        let (_recording, _, seen) = show(&system, screen(&system).source, Settings { cursor, ..Settings::default() });
        let plain = numbered::draw(0, (1280, 720), 0);
        let far = |image: &Image, (x, y): (usize, usize)| {
            let square = (y..y + 12).flat_map(|y| (x..x + 12).map(move |x| (y * 1280 + x) * 4 + 1));
            square.map(|at| u32::from(image.pixels[at].abs_diff(plain.pixels[at]))).max().unwrap()
        };
        let image = arrives(&seen, 0);
        // A black cross on a dark square, with a white border: only its border is seen.
        println!("cursor {cursor}: {}", far(&image, (396, 296)));
        assert_eq!(far(&image, (396, 296)) > 40, cursor);
        if cursor {
            warp(700, 500);
            seen.wait("the pointer elsewhere", |seen| {
                let image = seen.images.pop()?;
                (far(&image, (696, 496)) > 40 && far(&image, (396, 296)) < 40).then_some(())
            });
        }
    }
}

/// The server gives the numbers of a program that left to the next one that comes: what was chosen
/// may have become somebody else's window by the time of the click.
fn a_window_that_took_the_number_of_another_is_not_shared() {
    let system = system();
    let chosen = Window::open("Holidays", (0, 0, 640, 360));
    chosen.belongs_to(4_000_001);
    let source = system.offers().unwrap().windows.remove(0).source;
    let id = chosen.id;
    // Still the same one, whatever it is called now.
    system.preview(&source, (9, 9)).unwrap();
    drop(chosen);
    let mut others = Vec::new();
    let other = loop {
        let other = Window::open("Bank", (0, 0, 640, 360));
        if other.id == id {
            break other;
        }
        others.push(other);
        assert!(others.len() < 100, "the number never came back");
    };
    other.belongs_to(4_000_002);
    assert_eq!(system.preview(&source, (9, 9)), Err(Error::NoSource));
    let sent = Log::<Sent>::default();
    let recording = system.record(source, Settings::default(), Controls::default(), Box::new(sent.clone())).unwrap();
    let event = sent.wait("a refusal", |sent| sent.events.pop());
    assert_eq!(event, Event::Stopped(Error::NoSource));
    assert!(sent.get().pictures.is_empty());
    drop(recording);
}
