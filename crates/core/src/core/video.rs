//! Screens and cameras in the call: ours, and those of the others. What is asked for is checked
//! here, then handed to the task that holds the call: the rest is in `core::shows`. The pictures
//! come back through [`VideoFeed`], without passing through the state.

use super::{Core, Inner, call::Order, shows::Ask};
use crate::{
    Error, Key, Result,
    state::{Share, VideoEnd, VideoId},
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::sync::{Notify, oneshot};
use turbocord_audio::share::{Heard, Listener, Sharing, Why};
use turbocord_model::{Snowflake, gateway::StreamKey};
use turbocord_video::{
    self as video, Backend, Codecs, Content, Controls, Encoded, Event, Host, Image, Offers, OpenH264, Recording,
    Settings, Source, SourceId, System, openh264::InstallError,
};

/// Some systems ask the user first, others never answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// The devices of the computer, with this program as their decoder.
pub(super) fn system(codec: &OpenH264) -> Arc<dyn Backend> {
    Arc::new(System::new(video::this_program(), codec.clone()))
}

/// Where the codec of Cisco goes, in the data directory.
pub const CODECS: &str = "codecs";

pub(super) fn codec(data_dir: &Path) -> OpenH264 {
    OpenH264::new(data_dir.join(CODECS))
}

/// Records what the computer plays, or invents it in tests. May take a second. What it gives stops
/// when it is dropped.
pub type SharedSounds = Arc<dyn Fn(Heard, u32, Box<dyn Listener>) -> Result<Box<dyn Send>, Why> + Send + Sync>;

pub(super) fn shared_sounds() -> SharedSounds {
    Arc::new(|heard, bitrate, listener| Ok(Box::new(Sharing::start(heard, bitrate, listener)?)))
}

impl Core {
    // ---- What this computer can do ----

    /// The screens, windows and cameras to choose from. To be asked when the choice opens.
    pub async fn video_offers(&self) -> Result<Offers> {
        self.ask_video(|backend| backend.offers()).await
    }

    /// What a screen or a window shows, for the same choice.
    pub async fn video_preview(&self, source: Source, size: (u32, u32)) -> Result<Image> {
        self.ask_video(move |backend| backend.preview(&source, size)).await
    }

    /// Who encodes and decodes, or why nobody can.
    pub async fn video_codecs(&self) -> Result<Codecs> {
        self.ask_video(|backend| Ok(backend.codecs())).await
    }

    async fn ask_video<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&dyn Backend) -> video::Result<T> + Send + 'static,
    ) -> Result<T> {
        let (backend, (answer, answered)) = (self.0.video.clone(), oneshot::channel());
        // A thread of its own, to be left behind if the system never answers.
        std::thread::Builder::new().name("video-devices".into()).spawn(move || {
            let _ = answer.send(ask(&*backend));
        })?;
        let wait = self.run(async move { tokio::time::timeout(PATIENCE, answered).await }).await?;
        let found = wait.ok().and_then(|answer| answer.ok()).unwrap_or(Err(video::Error::NoAnswer));
        found.map_err(|error| VideoEnd::from(error).into())
    }

    /// The codec that Cisco publishes, downloaded or not. Downloading it is for the application, once
    /// the user agreed.
    pub fn codec(&self) -> &OpenH264 {
        &self.0.codec
    }

    /// Keeps the codec that was downloaded. The videos that waited for one start.
    pub async fn install_codec(&self, packed: Vec<u8>) -> Result<(), InstallError> {
        let codec = self.0.codec.clone();
        self.0.rt.spawn_blocking(move || codec.install(&packed)).await.map_err(io::Error::other)??;
        self.show(Ask::Retry);
        Ok(())
    }

    /// Deletes it. The videos that used it stop first, ours for good.
    pub async fn remove_codec(&self) -> io::Result<()> {
        let (done, released) = oneshot::channel();
        self.show(Ask::Release(done));
        let codec = self.0.codec.clone();
        let removed = self.0.rt.spawn(async move {
            let _ = released.await;
            // The processes that used it take a moment to be gone, and Windows refuses until then.
            for _ in 0..20 {
                if codec.remove().is_ok() {
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            codec.remove()
        });
        let removed = removed.await.map_err(io::Error::other)?;
        self.show(Ask::Retry);
        removed
    }

    fn show(&self, ask: Ask) {
        self.0.order(Order::Show(ask));
    }

    // ---- What we show ----

    /// Shares a screen or a window with the call of [`Share::channel`], instead of what was shared. Only on a
    /// click. The settings are lowered to [`crate::state::Instance::allowed_video`]. Returns at once:
    /// what follows is in [`crate::state::Videos::screen`], or a [`crate::Notice::VideoEnded`].
    pub fn start_sharing(&self, share: Share) -> Result<()> {
        if share.source.is_camera() {
            return Err(VideoEnd::Failed(video::Error::NoSource).into());
        }
        if self.may_share()? != share.channel {
            return Err(VideoEnd::NoCall.into());
        }
        self.show(Ask::Share(Box::new(share)));
        Ok(())
    }

    /// The call goes on.
    pub fn stop_sharing(&self) {
        self.show(Ask::StopSharing);
    }

    /// Turns our camera on, or changes it, with [`Source::Camera`]; `None` turns it off. Only on a
    /// click, never kept from one call to the next. Returns at once, as [`Self::start_sharing`].
    pub fn turn_camera(&self, camera: Option<(Source, Settings)>) -> Result<()> {
        let camera = match camera {
            Some((source, _)) if !source.is_camera() => {
                return Err(VideoEnd::Failed(video::Error::NoSource).into());
            }
            Some((source, settings)) => Some((self.may_share()?, source, settings)),
            None => None,
        };
        self.show(Ask::Camera(camera));
        Ok(())
    }

    /// The channel where we may be seen.
    fn may_share(&self) -> Result<Key> {
        self.read(|state| match (state.sharing_refused(), &state.call) {
            (None, Some(call)) => Ok(call.channel),
            (why, _) => Err(why.unwrap_or(VideoEnd::NoCall).into()),
        })
    }

    /// Looks through a camera without showing it to anybody, to choose one: only on a click, and
    /// until what is returned is dropped. `size` is how large it is drawn, in real pixels.
    pub fn try_camera(&self, camera: Option<SourceId>, size: (u32, u32)) -> Result<CameraTest> {
        let (feed, failed) = (Arc::<Feed>::default(), Arc::<Mutex<Option<video::Error>>>::default());
        let blur = self.read(|s| s.settings.video.camera_blur);
        let settings =
            Settings { width: size.0, height: size.1, content: Content::Motion, blur, ..Settings::default() };
        let controls = Controls { wanted: [false; video::MAX_LAYERS], preview: Some(size), ..Controls::default() };
        let mirror = Box::new(Mirror { feed: feed.clone(), failed: failed.clone() });
        let recording = self.0.video.record(Source::Camera(camera), settings, controls, mirror);
        let _recording = recording.map_err(VideoEnd::from)?;
        Ok(CameraTest { feed, failed, _recording })
    }

    // ---- What the others show ----

    /// Watches what someone of our call shares. Joins their stream, whether it is on screen or not:
    /// its sound is then heard. Returns at once: what follows is in [`crate::state::Videos::watched`].
    pub fn watch(&self, person: Key) -> Result<()> {
        if let Some(why) = self.read(|state| state.watching_refused(person)) {
            return Err(why.into());
        }
        self.show(Ask::Watch(person));
        Ok(())
    }

    pub fn stop_watching(&self, person: Key) {
        self.show(Ask::StopWatching(person));
    }

    fn stream(&self, channel: Key, user: Snowflake) -> StreamKey {
        StreamKey { guild: self.read(|s| s.guild_of(channel)).map(|guild| guild.id), channel: channel.id, user }
    }

    /// The address of a recent picture of someone's shared screen, without watching it. `None` when
    /// there is none.
    pub async fn stream_preview(&self, channel: Key, user: Snowflake) -> Result<Option<String>> {
        let stream = self.stream(channel, user);
        self.request(channel.instance, move |rest| async move { rest.stream_preview(stream).await }).await
    }

    /// The same of ours, for the others: a PNG or a JPEG.
    pub async fn set_stream_preview(&self, picture: Vec<u8>) -> Result<()> {
        let here = self.read(|s| {
            let call = s.call.as_ref().filter(|_| s.videos.screen.is_some())?;
            Some((call.channel, s.instance(call.channel.instance)?.me.id))
        });
        let Some((channel, me)) = here else { return Err(Error::Video(VideoEnd::NothingShared)) };
        let picture = turbocord_client::ImageData::new(&picture)?;
        let stream = self.stream(channel, me);
        self.request(channel.instance, move |rest| async move { rest.set_stream_preview(stream, &picture).await }).await
    }

    /// The pictures of a video, ours included, for as long as the feed is kept: without one, nothing
    /// is received nor decoded. `size` is how large it is drawn, in real pixels.
    ///
    /// One feed for each video: another one ends the former. Panes that show the same video share
    /// its view.
    pub fn video(&self, video: VideoId, size: (u32, u32)) -> Result<VideoFeed> {
        let known = self.read(|state| {
            let (videos, ours) =
                (&state.videos, state.instance(video.person.instance).is_some_and(|i| i.me.id == video.person.id));
            match (ours, video.screen) {
                (true, true) => videos.screen.is_some(),
                (true, false) => videos.camera.is_some(),
                (false, true) => videos.watched.contains_key(&video.person),
                (false, false) => videos.cameras.contains_key(&video.person),
            }
        });
        if !known {
            return Err(Error::Video(VideoEnd::NothingShared));
        }
        let feed = self.0.feeds.open(video, size);
        self.show(Ask::Look);
        Ok(VideoFeed { feed, video, inner: Arc::downgrade(&self.0) })
    }
}

/// Pictures of one video, for the view that draws them. Outside of [`crate::Change`], which would
/// wake every view thirty times a second.
pub struct VideoFeed {
    feed: Arc<Feed>,
    video: VideoId,
    inner: Weak<Inner>,
}

/// What our camera sees, for us alone.
pub struct CameraTest {
    feed: Arc<Feed>,
    failed: Arc<Mutex<Option<video::Error>>>,
    _recording: Box<dyn Recording>,
}

impl CameraTest {
    /// The next picture, from any executor, or why there is none any more.
    pub async fn next(&mut self) -> Result<Image, video::Error> {
        let lost = || self.failed.lock().clone().unwrap_or(video::Error::Lost);
        self.feed.next().await.ok_or_else(lost)
    }
}

/// Is given what the camera sees during a [`CameraTest`].
struct Mirror {
    feed: Arc<Feed>,
    failed: Arc<Mutex<Option<video::Error>>>,
}

impl Host for Mirror {
    fn encoded(&mut self, _: Encoded<'_>) {}

    fn preview(&mut self, image: Image) {
        self.feed.put(image);
    }

    fn event(&mut self, event: Event) {
        if let Event::Stopped(error) = event {
            *self.failed.lock() = Some(error);
            self.feed.close();
        }
    }
}

impl VideoFeed {
    /// The last picture not taken yet, or the next one, from any executor. Those that came in
    /// between are lost. `None` once the video is over.
    pub async fn next(&mut self) -> Option<Image> {
        self.feed.next().await
    }

    /// It is drawn larger or smaller, or not any more: `None` stops everything until the next size.
    pub fn resize(&self, size: Option<(u32, u32)>) {
        if std::mem::replace(&mut self.feed.slot.lock().size, size) != size {
            self.look();
        }
    }

    fn look(&self) {
        if let Some(inner) = self.inner.upgrade() {
            inner.order(Order::Show(Ask::Look));
        }
    }
}

impl Drop for VideoFeed {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            inner.feeds.leave(self.video, &self.feed);
            inner.order(Order::Show(Ask::Look));
        }
    }
}

/// The videos on screen. Written by those who decode, without the state.
#[derive(Default)]
pub(super) struct Feeds(Mutex<HashMap<VideoId, Arc<Feed>>>);

#[derive(Default)]
struct Feed {
    slot: Mutex<Slot>,
    wake: Notify,
}

#[derive(Default)]
struct Slot {
    /// The last one only: a view that is late skips those before.
    image: Option<Image>,
    size: Option<(u32, u32)>,
    closed: bool,
}

/// Tells one feed of a video from the next.
#[derive(Clone)]
pub(super) struct Look {
    feed: Arc<Feed>,
    /// `None` while it is hidden.
    pub size: Option<(u32, u32)>,
}

impl PartialEq for Look {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.feed, &other.feed)
    }
}

impl Feeds {
    fn open(&self, video: VideoId, size: (u32, u32)) -> Arc<Feed> {
        let feed = Arc::new(Feed { slot: Mutex::new(Slot { size: Some(size), ..Slot::default() }), ..Feed::default() });
        let former = self.0.lock().insert(video, feed.clone());
        former.into_iter().for_each(|former| former.close());
        feed
    }

    fn leave(&self, video: VideoId, feed: &Arc<Feed>) {
        let feeds = &mut *self.0.lock();
        if feeds.get(&video).is_some_and(|known| Arc::ptr_eq(known, feed)) {
            feeds.remove(&video);
        }
    }

    pub fn close(&self, video: VideoId) {
        let feed = self.0.lock().remove(&video);
        feed.into_iter().for_each(|feed| feed.close());
    }

    pub fn close_all(&self) {
        let feeds = std::mem::take(&mut *self.0.lock());
        feeds.values().for_each(|feed| feed.close());
    }

    pub fn put(&self, video: VideoId, image: Image) {
        let feed = self.0.lock().get(&video).cloned();
        if let Some(feed) = feed {
            feed.put(image);
        }
    }

    pub fn look(&self, video: VideoId) -> Option<Look> {
        let feed = self.0.lock().get(&video).cloned()?;
        let size = feed.slot.lock().size;
        Some(Look { feed, size })
    }
}

impl Feed {
    async fn next(&self) -> Option<Image> {
        loop {
            {
                let slot = &mut *self.slot.lock();
                if let Some(image) = slot.image.take() {
                    return Some(image);
                }
                if slot.closed {
                    return None;
                }
            }
            self.wake.notified().await;
        }
    }

    fn put(&self, image: Image) {
        let former = self.slot.lock().image.replace(image);
        self.wake.notify_one();
        // Megabytes: not while the lock is held.
        drop(former);
    }

    fn close(&self) {
        self.slot.lock().closed = true;
        self.wake.notify_one();
    }
}
