//! Screens and cameras in the call: ours, and those of the others. Beside `core::call`, whose task
//! holds the call they belong to.
//!
//! Only the contract is there. What is asked is checked, and nothing goes further: no button leads
//! here before steps 6 to 8 of `docs/VOICE.md`.

use super::Core;
use crate::{
    Error, Key, Result,
    state::{VideoEnd, VideoId},
};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::sync::oneshot;
use turbocord_video::{self as video, Backend, Codecs, Image, Offers, OpenH264, Settings, Source, System};

/// Some systems ask the user first, others never answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// The devices of the computer, with this program as their decoder.
pub(super) fn system(data_dir: &Path) -> Arc<dyn Backend> {
    Arc::new(System::new(video::this_program(), OpenH264::new(data_dir.join(CODECS))))
}

/// Where the codec of Cisco goes, in the data directory.
pub const CODECS: &str = "codecs";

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

    // ---- What we show ----

    /// Shares a screen or a window with the call where we are, instead of what was shared. Only on a
    /// click. The settings are lowered to [`crate::state::Instance::allowed_video`]. Returns at once:
    /// what follows is in [`crate::state::Videos::screen`], or a [`crate::Notice::VideoEnded`].
    pub fn start_sharing(&self, source: Source, _settings: Settings) -> Result<()> {
        if source.is_camera() {
            return Err(VideoEnd::Failed(video::Error::NoSource).into());
        }
        self.may_share()?;
        todo!("step 7 of docs/VOICE.md")
    }

    /// The call goes on.
    pub fn stop_sharing(&self) {
        if self.read(|state| state.videos.screen.is_some()) {
            todo!("step 7 of docs/VOICE.md")
        }
    }

    /// Turns our camera on, or changes it, with [`Source::Camera`]; `None` turns it off. Only on a
    /// click, never kept from one call to the next. Returns at once, as [`Self::start_sharing`].
    pub fn turn_camera(&self, camera: Option<(Source, Settings)>) -> Result<()> {
        match camera {
            None if self.read(|state| state.videos.camera.is_none()) => return Ok(()),
            Some((source, _)) if !source.is_camera() => return Err(VideoEnd::Failed(video::Error::NoSource).into()),
            Some(_) => self.may_share()?,
            None => {}
        }
        todo!("step 8 of docs/VOICE.md")
    }

    fn may_share(&self) -> Result<()> {
        self.read(|state| state.sharing_refused()).map_or(Ok(()), |why| Err(why.into()))
    }

    // ---- What the others show ----

    /// Watches what someone of our call shares. Joins their stream, whether it is on screen or not.
    /// Returns at once: what follows is in [`crate::state::Videos::watched`].
    pub fn watch(&self, person: Key) -> Result<()> {
        if let Some(why) = self.read(|state| state.watching_refused(person)) {
            return Err(why.into());
        }
        todo!("step 6 of docs/VOICE.md")
    }

    pub fn stop_watching(&self, person: Key) {
        if self.read(|state| state.videos.watched.contains_key(&person)) {
            todo!("step 6 of docs/VOICE.md")
        }
    }

    /// The pictures of a video, ours included, for as long as the feed is kept: without one, nothing
    /// is received nor decoded. `size` is how large it is drawn, in real pixels.
    ///
    /// One feed for each video: another one ends the former. Panes that show the same video share
    /// its view.
    pub fn video(&self, video: VideoId, _size: (u32, u32)) -> Result<VideoFeed> {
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
        todo!("step 6 of docs/VOICE.md")
    }
}

/// Pictures of one video, for the view that draws them. Outside of [`crate::Change`], which would
/// wake every view thirty times a second.
pub struct VideoFeed(());

impl VideoFeed {
    /// The last picture not taken yet, or the next one, from any executor. Those that came in
    /// between are lost. `None` once the video is over.
    pub async fn next(&mut self) -> Option<Image> {
        todo!("step 6 of docs/VOICE.md")
    }

    /// It is drawn larger or smaller, or not any more: `None` stops everything until the next size.
    pub fn resize(&self, _size: Option<(u32, u32)>) {
        todo!("step 6 of docs/VOICE.md")
    }
}
