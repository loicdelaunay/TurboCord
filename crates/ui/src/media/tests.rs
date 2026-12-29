use super::*;
use gpui_kit::http_client::Response;
use gpui_kit::{IntoElement, ParentElement, Render, Styled, TestAppContext, VisualTestContext, Window, div, px};
use image::{ImageFormat, RgbaImage};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

struct Server {
    requests: AtomicUsize,
    finished: Arc<AtomicUsize>,
    /// Requests wait for this before answering.
    gate: Arc<Semaphore>,
}

impl HttpClient for Server {
    fn user_agent(&self) -> Option<&gpui_kit::http_client::http::HeaderValue> {
        None
    }
    fn proxy(&self) -> Option<&gpui_kit::http_client::Url> {
        None
    }
    fn send(
        &self,
        request: Request<AsyncBody>,
    ) -> futures::future::BoxFuture<'static, Result<gpui_kit::http_client::Response<AsyncBody>>> {
        self.requests.fetch_add(1, SeqCst);
        let (gate, finished) = (self.gate.clone(), self.finished.clone());
        Box::pin(async move {
            gate.acquire().await;
            finished.fetch_add(1, SeqCst);
            if request.uri().path() == "/missing" {
                return Ok(Response::builder().status(404).body(AsyncBody::empty())?);
            }
            if request.uri().path() == "/gif" {
                let mut gif = Vec::new();
                let frames = (0..4).map(|_| {
                    image::Frame::from_parts(RgbaImage::new(8, 8), 0, 0, image::Delay::from_numer_denom_ms(100, 1))
                });
                image::codecs::gif::GifEncoder::new(&mut gif).encode_frames(frames)?;
                return Ok(Response::builder().status(200).body(AsyncBody::from(gif))?);
            }
            let mut png = std::io::Cursor::new(Vec::new());
            RgbaImage::new(64, 64).write_to(&mut png, ImageFormat::Png)?;
            Ok(Response::builder().status(200).body(AsyncBody::from(png.into_inner()))?)
        })
    }
}

/// Bytes of one 64 by 64 image.
const IMAGE: usize = 64 * 64 * 4;

#[derive(Default)]
struct Gallery {
    paths: Vec<String>,
    animate: Option<Animate>,
    frames: usize,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.frames += 1;
        div().size_full().children(self.paths.iter().map(|path| {
            let url = SharedString::from(format!("https://images.test/{path}"));
            let picture = Picture::new(url.clone(), url, gpui_kit::size(px(64.0), px(64.0)));
            match self.animate {
                Some(animate) => picture.animate(animate),
                None => picture,
            }
        }))
    }
}

fn setup(
    cx: &mut TestAppContext,
    permits: usize,
    max: usize,
) -> (Arc<Server>, gpui_kit::Entity<Gallery>, &mut VisualTestContext) {
    let server = Arc::new(Server {
        requests: AtomicUsize::new(0),
        finished: Arc::default(),
        gate: Arc::new(Semaphore::new(permits)),
    });
    let http = server.clone();
    cx.update(|cx| {
        crate::init(Default::default(), Default::default(), crate::Strings::keys(), cx);
        Media::init(http, max, Animate::default(), cx);
    });
    let (view, cx) = cx.add_window_view(|_, _| Gallery::default());
    (server, view, cx)
}

fn show(view: &gpui_kit::Entity<Gallery>, paths: &[&str], cx: &mut VisualTestContext) {
    view.update(cx, |view, cx| {
        view.paths = paths.iter().map(|p| (*p).to_owned()).collect();
        cx.notify();
    });
    cx.run_until_parked();
    // What left the window is let go one frame later.
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn loads_once_and_reuses(cx: &mut TestAppContext) {
    let (server, view, cx) = setup(cx, 1, 100 * IMAGE);
    show(&view, &["a", "b"], cx);
    assert_eq!(server.requests.load(SeqCst), 2);
    cx.update(|_, cx| assert_eq!(Media::stats(cx), MediaStats { images: 2, bytes: 2 * IMAGE, loading: 0 }));
    show(&view, &[], cx);
    show(&view, &["b"], cx);
    assert_eq!(server.requests.load(SeqCst), 2, "still cached");
}

#[gpui_kit::test]
fn evicts_the_oldest_unused_images(cx: &mut TestAppContext) {
    let (server, view, cx) = setup(cx, 1, 2 * IMAGE);
    show(&view, &["a", "b", "c"], cx);
    cx.update(|_, cx| assert_eq!(Media::stats(cx).images, 3, "what is on screen is never evicted"));
    show(&view, &["c", "d"], cx);
    cx.update(|_, cx| assert_eq!(Media::stats(cx).bytes, 2 * IMAGE));
    assert_eq!(server.requests.load(SeqCst), 4);
    show(&view, &["c", "a"], cx);
    assert_eq!(server.requests.load(SeqCst), 5, "c was kept, a was not");
    show(&view, &[], cx);
    cx.update(|_, cx| {
        Media::clear(cx);
        assert_eq!(Media::stats(cx), MediaStats::default());
    });
}

#[gpui_kit::test]
fn large_pictures_leave_at_once(cx: &mut TestAppContext) {
    let (_, view, cx) = setup(cx, 1, 100 * IMAGE);
    show(&view, &["a", "b", "c"], cx);
    let source = |path: &str| Source::from(format!("https://images.test/{path}"));
    cx.update(|_, cx| assert_eq!(Media::dimensions(&source("a"), cx), Some((64, 64))));
    show(&view, &["a"], cx);
    cx.update(|_, cx| {
        Media::forget(cx, |s, size| *s != source("c") && size.0 >= 64);
        assert_eq!(Media::stats(cx).bytes, 2 * IMAGE, "a is shown, c was not asked to go");
        assert_eq!(Media::dimensions(&source("b"), cx), None);
    });
}

#[gpui_kit::test]
fn cancels_what_scrolled_away(cx: &mut TestAppContext) {
    let (server, view, cx) = setup(cx, 0, 100 * IMAGE);
    show(&view, &["a"], cx);
    cx.update(|_, cx| assert_eq!(Media::stats(cx).loading, 1));
    show(&view, &[], cx);
    cx.update(|_, cx| assert_eq!(Media::stats(cx).loading, 0));
    server.gate.add_permits(1);
    cx.run_until_parked();
    assert_eq!(server.finished.load(SeqCst), 0, "the request was dropped");
    show(&view, &["a"], cx);
    cx.update(|_, cx| assert_eq!(Media::stats(cx).images, 1, "coming back starts again"));
}

#[gpui_kit::test]
fn failures_do_not_loop(cx: &mut TestAppContext) {
    let (server, view, cx) = setup(cx, 1, 100 * IMAGE);
    show(&view, &["missing"], cx);
    show(&view, &[], cx);
    show(&view, &["missing"], cx);
    assert_eq!(server.requests.load(SeqCst), 1);
    cx.update(|_, cx| assert_eq!(Media::stats(cx), MediaStats::default()));
}

/// Frames drawn in two seconds.
fn frames_drawn(view: &gpui_kit::Entity<Gallery>, cx: &mut VisualTestContext) -> usize {
    let count = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.frames);
    cx.run_until_parked();
    let before = count(cx);
    for _ in 0..200 {
        cx.executor().advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
    }
    count(cx) - before
}

#[gpui_kit::test]
fn animations_only_run_when_someone_can_see_them(cx: &mut TestAppContext) {
    let (_, view, cx) = setup(cx, 1, 100 * IMAGE);
    cx.update(|window, _| window.activate_window());
    show(&view, &["gif"], cx);
    let playing = frames_drawn(&view, cx);
    assert!((12..=24).contains(&playing), "ten frames per second, on a common beat: {playing} in 2 s");
    cx.deactivate_window();
    assert_eq!(frames_drawn(&view, cx), 0, "without the focus");
    cx.update(|window, _| window.activate_window());
    assert!(frames_drawn(&view, cx) > 10, "starts again");
    let mut hover = |x: f32, animate: Animate| {
        cx.simulate_mouse_move(gpui_kit::point(px(x), px(9.0)), None, Default::default());
        view.update(cx, |view, cx| {
            view.animate = Some(animate);
            cx.notify();
        });
        frames_drawn(&view, cx) > 0
    };
    assert!(!hover(9.0, Animate::Never));
    assert!(!hover(300.0, Animate::OnHover));
    assert!(hover(9.0, Animate::OnHover));
    show(&view, &["a"], cx);
    assert_eq!(frames_drawn(&view, cx), 0, "scrolled away");
}
