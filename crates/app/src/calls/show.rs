//! The pictures of the videos on screen. Each video is received once, whatever the number of places
//! that show it, and not at all when no place is painted any more: behind the settings, in a window
//! that nobody sees, or scrolled away.

use crate::shared::AppExt;
use gpui_kit::{prelude::*, *};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use turbocord_core::{VideoFeed, state::VideoId, video::Image};
use turbocord_ui::video::{frame, mirrored, picture};

/// A place where a picture has waited that long to be painted is not seen.
const UNSEEN: Duration = Duration::from_millis(1500);
/// Without a graphics card, every picture has the processor draw the whole window again: fewer.
const SLOWLY: Duration = Duration::from_millis(80);
/// Sizes are asked in steps, for a window being resized not to ask for one more with each pixel.
const STEP: u32 = 32;

/// One video on screen.
pub struct Show {
    video: VideoId,
    /// Ours, from a camera: as in a mirror.
    mirror: bool,
    picture: Option<Arc<RenderImage>>,
    /// Where it is painted: how large, in real pixels, and since when a picture waits to be.
    places: HashMap<EntityId, ((u32, u32), Option<Instant>)>,
    size: Option<(u32, u32)>,
    /// The window is drawn by the processor.
    slow: bool,
    reading: Option<Task<()>>,
    /// To the one who reads: the feed is theirs.
    resize: Option<futures::channel::mpsc::UnboundedSender<Option<(u32, u32)>>>,
}

/// The videos on screen, for as long as something shows them.
#[derive(Default)]
struct Shows(HashMap<VideoId, WeakEntity<Show>>);

impl Global for Shows {}

impl Show {
    /// The pictures of a video, shared by all those who show it.
    pub fn of(video: VideoId, cx: &mut App) -> Entity<Self> {
        let shows = cx.default_global::<Shows>();
        shows.0.retain(|_, show| show.upgrade().is_some());
        if let Some(show) = shows.0.get(&video).and_then(WeakEntity::upgrade) {
            return show;
        }
        let me = cx.core().read(|s| s.instance(video.person.instance).is_some_and(|i| i.me.id == video.person.id));
        let show = cx.new(|cx| {
            cx.on_release(|this: &mut Self, cx| {
                if let Some(picture) = this.picture.take() {
                    cx.drop_image(picture, None);
                }
            })
            .detach();
            Self {
                video,
                mirror: me && !video.screen,
                picture: None,
                places: HashMap::new(),
                size: None,
                slow: false,
                reading: None,
                resize: None,
            }
        });
        cx.default_global::<Shows>().0.insert(video, show.downgrade());
        show
    }

    /// Whether there is a picture to show already.
    pub fn is_there(&self) -> bool {
        self.picture.is_some()
    }

    /// A place was just painted.
    fn painted(&mut self, place: EntityId, size: (u32, u32), window: &Window, cx: &mut Context<Self>) {
        if self.places.is_empty() {
            self.slow = window.gpu_specs().is_some_and(|gpu| gpu.is_software_emulated);
        }
        self.places.insert(place, (size, None));
        self.settle(cx);
    }

    /// Asks for the size of the largest place, and for nothing when there is none.
    fn settle(&mut self, cx: &mut Context<Self>) {
        let up = |side: u32| side.div_ceil(STEP) * STEP;
        let sizes = || self.places.values().map(|(size, _)| size);
        let size = (sizes().map(|s| up(s.0)).max(), sizes().map(|s| up(s.1)).max());
        let size = size.0.zip(size.1).filter(|(width, height)| *width > 0 && *height > 0);
        // The task ends with the video: the next painting tries again, if there is one again.
        let reads = self.resize.as_ref().is_some_and(|resize| !resize.is_closed());
        match size {
            Some(size) if !reads => self.read(size, cx),
            size if size != self.size => {
                if let Some(resize) = &self.resize {
                    let _ = resize.unbounded_send(size);
                }
            }
            _ => {}
        }
        self.size = size;
    }

    fn read(&mut self, size: (u32, u32), cx: &mut Context<Self>) {
        let Ok(feed) = cx.core().video(self.video, size) else { return };
        let (resize, sizes) = futures::channel::mpsc::unbounded();
        self.resize = Some(resize);
        self.reading = Some(cx.spawn(async move |this, cx| read(this, feed, sizes, cx).await));
    }

    fn put(&mut self, new: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(former) = std::mem::replace(&mut self.picture, new) {
            cx.drop_image(former, None);
        }
        let before = self.places.len();
        let now = Instant::now();
        self.places.retain(|_, (_, waits)| now.duration_since(*waits.get_or_insert(now)) < UNSEEN);
        if self.places.len() < before {
            self.settle(cx);
        }
        cx.notify();
    }
}

/// One picture of a video, as it is shown or as it will be: for that, it is received for a moment.
pub async fn still(video: VideoId, size: (u32, u32), cx: &mut AsyncApp) -> Option<Arc<RenderImage>> {
    let show = cx.update(|cx| Show::of(video, cx));
    for _ in 0..20 {
        let picture = show.update(cx, |show, cx| {
            // A place that nobody paints: it is forgotten after a while, unless asked for again.
            show.places.insert(cx.entity_id(), (size, None));
            show.settle(cx);
            show.picture.clone()
        });
        if picture.is_some() {
            show.update(cx, |show, cx| {
                show.places.remove(&cx.entity_id());
                show.settle(cx);
            });
            return picture;
        }
        cx.background_executor().timer(Duration::from_millis(250)).await;
    }
    None
}

/// How many videos are received for the window.
#[cfg(test)]
pub fn received(cx: &App) -> usize {
    let shows = cx.try_global::<Shows>().into_iter().flat_map(|shows| shows.0.values());
    shows.filter_map(WeakEntity::upgrade).filter(|show| show.read(cx).size.is_some()).count()
}

/// Takes the pictures one by one, until the video is over or nobody shows it any more.
async fn read(
    this: WeakEntity<Show>,
    mut feed: VideoFeed,
    mut sizes: futures::channel::mpsc::UnboundedReceiver<Option<(u32, u32)>>,
    cx: &mut AsyncApp,
) {
    enum Next {
        Picture(Option<Image>),
        Size(Option<Option<(u32, u32)>>),
    }
    use futures::{FutureExt, StreamExt};
    loop {
        let next = futures::select_biased! {
            size = sizes.next() => Next::Size(size),
            image = feed.next().fuse() => Next::Picture(image),
        };
        let image = match next {
            Next::Size(Some(size)) => {
                feed.resize(size);
                continue;
            }
            Next::Size(None) => return,
            Next::Picture(Some(image)) => image,
            Next::Picture(None) => {
                let _ = this.update(cx, |this, cx| {
                    this.resize = None;
                    this.put(None, cx);
                });
                return;
            }
        };
        let Ok((mirror, slow)) = this.read_with(cx, |this, _| (this.mirror, this.slow)) else { return };
        let (width, height) = (image.width, image.height);
        let pixels = if mirror {
            cx.background_executor().spawn(async move { mirrored(width, image.pixels) }).await
        } else {
            image.pixels
        };
        let Some(picture) = picture(width, height, pixels) else { continue };
        if this.update(cx, |this, cx| this.put(Some(picture), cx)).is_err() {
            return;
        }
        if slow {
            // Those that come meanwhile are lost, except the last one.
            cx.background_executor().timer(SLOWLY).await;
        }
    }
}

/// A place that shows a video, and fills the room it is given. Drawn alone with each picture.
pub struct Screen {
    show: Entity<Show>,
    /// Cut to fill the room, as faces are, rather than whole.
    cover: bool,
    _observe: Subscription,
}

impl Screen {
    pub fn new(video: VideoId, cover: bool, cx: &mut Context<Self>) -> Self {
        let show = Show::of(video, cx);
        let observe = cx.observe(&show, |_, _, cx| cx.notify());
        Self { show, cover, _observe: observe }
    }

    pub fn is_there(&self, cx: &App) -> bool {
        self.show.read(cx).is_there()
    }
}

impl Render for Screen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (show, place) = (self.show.downgrade(), cx.entity_id());
        let measure = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            // Scrolled away, or in a pane too small for it.
            if !bounds.intersects(&window.content_mask().bounds) {
                return;
            }
            let real = |side: Pixels| (f32::from(side) * window.scale_factor()).round().max(0.0) as u32;
            let size = (real(bounds.size.width), real(bounds.size.height));
            let _ = show.update(cx, |show, cx| show.painted(place, size, window, cx));
        };
        div()
            .relative()
            .size_full()
            .child(frame(self.show.read(cx).picture.clone(), self.cover))
            .child(canvas(measure, |_, (), _, _| ()).absolute().inset_0())
    }
}
