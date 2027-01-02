//! Images: a cache bounded in bytes, and the element that shows them.
//!
//! Downloads and decoding happen off the UI thread, at the size shown. A
//! [`Picture`] holds a ticket on its cache entry for as long as it is in the
//! window (and one frame more): scrolling it away cancels its download, and only entries nobody shows
//! are evicted, along with their GPU textures.

mod decode;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod glyph;
mod picture;

pub use decode::whole;
pub use picture::Picture;

use anyhow::{Context as _, Result, bail, ensure};
use async_lock::Semaphore;
use futures::AsyncReadExt;
use gpui_kit::http_client::{AsyncBody, HttpClient, HttpRequestExt, RedirectPolicy, Request};
use gpui_kit::{App, AsyncApp, Context, Global, RenderImage, SharedString, Task, WeakEntity};
use picture::Player;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_DOWNLOAD: u64 = 32 << 20;
const DOWNLOADS: usize = 8;
/// Decoding needs the full-size image in memory: this bounds the peak.
const DECODES: usize = 2;
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// Entries without an image are cheap but still counted.
const MAX_ENTRIES: usize = 4096;

/// Where an image comes from.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Source {
    Url(SharedString),
    File(Arc<Path>),
    /// A Unicode emoji, where [`emoji_as_images`] says so.
    Emoji(SharedString),
}

impl From<SharedString> for Source {
    fn from(url: SharedString) -> Self {
        Self::Url(url)
    }
}

impl From<&'static str> for Source {
    fn from(url: &'static str) -> Self {
        Self::Url(url.into())
    }
}

impl From<String> for Source {
    fn from(url: String) -> Self {
        Self::Url(url.into())
    }
}

impl From<Arc<Path>> for Source {
    fn from(path: Arc<Path>) -> Self {
        Self::File(path)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Fit {
    /// Fills the box, cropping what sticks out.
    #[default]
    Cover,
    /// Shows everything, leaving empty space.
    Contain,
}

/// Whether Unicode emoji are better shown as [`Source::Emoji`] than as text.
pub fn emoji_as_images() -> bool {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    return glyph::has_font();
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    false
}

/// When animated images move. They never do in a window without focus, nor when
/// the system asks for less motion.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Animate {
    #[default]
    Always,
    OnHover,
    Never,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Key {
    source: Source,
    /// In device pixels.
    size: (u32, u32),
    fit: Fit,
    animated: bool,
}

enum State {
    Idle,
    Loading(#[allow(dead_code, reason = "dropping it cancels the load")] Task<()>),
    Ready(Arc<RenderImage>, usize),
    Failed(Instant),
}

struct Entry {
    state: RefCell<State>,
    /// Pictures showing this entry.
    users: Cell<usize>,
    /// Those to redraw once it is loaded.
    players: RefCell<Vec<WeakEntity<Player>>>,
    /// Order of last use.
    used: Cell<u64>,
    /// Of the picture itself, whatever the size it was decoded at.
    dimensions: Cell<Option<(u32, u32)>>,
}

impl Entry {
    fn bytes(&self) -> usize {
        match &*self.state.borrow() {
            State::Ready(_, bytes) => *bytes,
            _ => 0,
        }
    }
}

/// Keeps an entry alive while something shows it.
struct Ticket(Rc<Entry>);

impl Ticket {
    fn new(entry: Rc<Entry>) -> Self {
        entry.users.set(entry.users.get() + 1);
        Self(entry)
    }

    fn is_failed(&self) -> bool {
        matches!(*self.0.state.borrow(), State::Failed(_))
    }

    fn image(&self) -> Option<Arc<RenderImage>> {
        match &*self.0.state.borrow() {
            State::Ready(image, _) => Some(image.clone()),
            _ => None,
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let users = self.0.users.get() - 1;
        self.0.users.set(users);
        if users == 0 && matches!(*self.0.state.borrow(), State::Loading(_)) {
            self.0.state.replace(State::Idle);
        }
    }
}

/// Figures for the performance overlay.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MediaStats {
    pub images: usize,
    pub bytes: usize,
    pub loading: usize,
}

/// The image cache, a GPUI global.
pub struct Media {
    http: Arc<dyn HttpClient>,
    max_bytes: usize,
    animate: Animate,
    entries: HashMap<Key, Rc<Entry>>,
    bytes: usize,
    clock: u64,
    downloads: Arc<Semaphore>,
    decodes: Arc<Semaphore>,
}

impl Global for Media {}

impl Media {
    /// `http` performs every download: the application decides about proxies,
    /// disk cache and allowed hosts there. `max_bytes` bounds decoded images.
    pub fn init(http: Arc<dyn HttpClient>, max_bytes: usize, animate: Animate, cx: &mut App) {
        cx.set_global(Self {
            http,
            max_bytes,
            animate,
            entries: HashMap::new(),
            bytes: 0,
            clock: 0,
            downloads: Arc::new(Semaphore::new(DOWNLOADS)),
            decodes: Arc::new(Semaphore::new(DECODES)),
        });
    }

    /// When animated images move, as the application chose.
    pub fn animate(cx: &App) -> Animate {
        cx.global::<Self>().animate
    }

    pub fn set_animate(animate: Animate, cx: &mut App) {
        cx.global_mut::<Self>().animate = animate;
        cx.refresh_windows();
    }

    /// Changes the budget, evicting at once what no longer fits.
    pub fn set_max_bytes(max_bytes: usize, cx: &mut App) {
        cx.global_mut::<Self>().max_bytes = max_bytes;
        Self::trim(max_bytes, cx);
    }

    /// Forgets every image that is not on screen, for when the window closes.
    pub fn clear(cx: &mut App) {
        Self::trim(0, cx);
    }

    /// Forgets at once what nothing shows and `unwanted` picks, by the size in device
    /// pixels it was decoded at. For large pictures, rather than waiting for the budget.
    pub fn forget(cx: &mut App, unwanted: impl Fn(&Source, (u32, u32)) -> bool) {
        let media = cx.global_mut::<Self>();
        let keys = media.entries.iter().filter(|(k, e)| e.users.get() == 0 && unwanted(&k.source, k.size));
        let keys: Vec<_> = keys.map(|(k, _)| k.clone()).collect();
        Self::evict(keys, cx);
    }

    /// The size of the picture itself, once it was loaded at any size.
    pub fn dimensions(source: &Source, cx: &App) -> Option<(u32, u32)> {
        let mut entries = cx.global::<Self>().entries.iter();
        entries.find_map(|(k, e)| e.dimensions.get().filter(|_| k.source == *source))
    }

    /// The budget of decoded images.
    pub fn max_bytes(cx: &App) -> usize {
        cx.global::<Self>().max_bytes
    }

    pub fn stats(cx: &App) -> MediaStats {
        let media = cx.global::<Self>();
        let count = |f: fn(&State) -> bool| media.entries.values().filter(|e| f(&e.state.borrow())).count();
        MediaStats {
            images: count(|s| matches!(s, State::Ready(..))),
            bytes: media.bytes,
            loading: count(|s| matches!(s, State::Loading(_))),
        }
    }

    fn request(key: &Key, cx: &mut Context<Player>) -> Ticket {
        let player = cx.weak_entity();
        let media = cx.global_mut::<Self>();
        media.clock += 1;
        let entry = media
            .entries
            .entry(key.clone())
            .or_insert_with(|| {
                Rc::new(Entry {
                    state: RefCell::new(State::Idle),
                    users: Cell::new(0),
                    players: RefCell::default(),
                    used: Cell::new(0),
                    dimensions: Cell::new(None),
                })
            })
            .clone();
        entry.used.set(media.clock);
        let start = match &*entry.state.borrow() {
            State::Idle => true,
            State::Failed(at) => at.elapsed() > RETRY_AFTER,
            State::Loading(_) | State::Ready(..) => false,
        };
        if start {
            let task = Self::load(key.clone(), Rc::downgrade(&entry), cx);
            entry.state.replace(State::Loading(task));
        }
        if matches!(*entry.state.borrow(), State::Loading(_)) {
            entry.players.borrow_mut().push(player);
        }
        Ticket::new(entry)
    }

    fn load(key: Key, entry: std::rc::Weak<Entry>, cx: &App) -> Task<()> {
        let media = cx.global::<Self>();
        let (http, downloads, decodes) = (media.http.clone(), media.downloads.clone(), media.decodes.clone());
        let work = cx.background_executor().spawn(async move {
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            if let Source::Emoji(emoji) = &key.source {
                return Ok((glyph::load(emoji, key.size)?, None));
            }
            let bytes = {
                let _permit = downloads.acquire().await;
                fetch(&key.source, http).await?
            };
            let _permit = decodes.acquire().await;
            anyhow::Ok((decode::decode(&bytes, key.size, key.fit, key.animated)?, decode::dimensions(&bytes)))
        });
        cx.spawn(async move |cx: &mut AsyncApp| {
            let (state, dimensions) = match work.await {
                Ok((frames, dimensions)) => {
                    let bytes = frames.iter().map(|f| f.buffer().len()).sum();
                    (State::Ready(Arc::new(RenderImage::new(frames)), bytes), dimensions)
                }
                Err(_) => (State::Failed(Instant::now()), None),
            };
            cx.update(|cx| {
                let Some(entry) = entry.upgrade() else { return };
                if let State::Ready(_, bytes) = &state {
                    cx.global_mut::<Self>().bytes += bytes;
                }
                entry.state.replace(state);
                entry.dimensions.set(dimensions);
                for player in entry.players.take() {
                    player.update(cx, |_, cx| cx.notify()).ok();
                }
                let max = cx.global::<Self>().max_bytes;
                Self::trim(max, cx);
            });
        })
    }

    /// Evicts the least recently used entries that nothing shows.
    fn trim(max_bytes: usize, cx: &mut App) {
        let media = cx.global_mut::<Self>();
        if media.bytes <= max_bytes && media.entries.len() <= MAX_ENTRIES {
            return;
        }
        let mut unused: Vec<_> = media
            .entries
            .iter()
            .filter(|(_, e)| e.users.get() == 0)
            .map(|(key, e)| (e.used.get(), key.clone()))
            .collect();
        unused.sort_unstable_by_key(|(used, _)| *used);
        let (mut bytes, mut count) = (media.bytes, media.entries.len());
        let over = unused.into_iter().map(|(_, key)| key).take_while(|key| {
            // Going a little under both limits avoids sorting again at the next image.
            let over = bytes > max_bytes / 8 * 7 || count > MAX_ENTRIES / 8 * 7;
            bytes -= media.entries.get(key).map_or(0, |e| e.bytes());
            count -= 1;
            over
        });
        let over: Vec<_> = over.collect();
        Self::evict(over, cx);
    }

    fn evict(keys: Vec<Key>, cx: &mut App) {
        let media = cx.global_mut::<Self>();
        let mut evicted = Vec::new();
        for key in keys {
            if let Some(entry) = media.entries.remove(&key)
                && let State::Ready(image, bytes) = &*entry.state.borrow()
            {
                media.bytes -= bytes;
                evicted.push(image.clone());
            }
        }
        for image in evicted {
            cx.drop_image(image, None);
        }
    }
}

async fn fetch(source: &Source, http: Arc<dyn HttpClient>) -> Result<Vec<u8>> {
    let url = match source {
        Source::File(path) => {
            use std::io::Read;
            let size = std::fs::metadata(path)?;
            ensure!(size.is_file() && size.len() <= MAX_DOWNLOAD, "not an image file of a reasonable size");
            // Some files of the system hold more than the size they tell.
            let mut bytes = Vec::new();
            std::fs::File::open(path)?.take(MAX_DOWNLOAD + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 <= MAX_DOWNLOAD, "image over {MAX_DOWNLOAD} bytes");
            return Ok(bytes);
        }
        Source::Url(url) => url,
        Source::Emoji(emoji) => bail!("no picture of {emoji}"),
    };
    let request = Request::get(url.as_ref())
        .follow_redirects(RedirectPolicy::FollowAll)
        .body(AsyncBody::default())
        .context("invalid image address")?;
    let response = http.send(request).await?;
    ensure!(response.status().is_success(), "image server answered {}", response.status());
    let mut bytes = Vec::new();
    response.into_body().take(MAX_DOWNLOAD + 1).read_to_end(&mut bytes).await?;
    ensure!(bytes.len() as u64 <= MAX_DOWNLOAD, "image over {MAX_DOWNLOAD} bytes");
    Ok(bytes)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
