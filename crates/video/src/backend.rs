use crate::{Codecs, Controls, Encoded, Event, Image, Offers, Received, Result, Settings, Source, ViewerEvent};

/// The screens, cameras and codecs of this computer, or invented ones for tests: [`crate::System`],
/// [`crate::synthetic::Synthetic`].
///
/// [`Self::offers`], [`Self::preview`] and [`Self::codecs`] can take seconds: never from the
/// interface. The two others return at once, and tell what happens later.
pub trait Backend: Send + Sync {
    /// To be read when the choice is open, not watched. Asks the user for nothing.
    fn offers(&self) -> Result<Offers>;

    /// What a screen or a window shows now, no larger than `size`, to choose among several. Never a
    /// camera: its light would come on.
    fn preview(&self, source: &Source, size: (u32, u32)) -> Result<Image>;

    /// Who encodes and decodes. Kept: only downloading or deleting a codec changes the answer.
    fn codecs(&self) -> Codecs;

    /// Captures and encodes, until dropped. Only after a click of the user: nothing else may call it.
    fn record(
        &self,
        source: Source,
        settings: Settings,
        controls: Controls,
        host: Box<dyn Host>,
    ) -> Result<Box<dyn Recording>>;

    /// Decodes the video of one person, until dropped. Each one has a decoder of its own, in another
    /// process: whatever a stranger sends only stops their own video.
    fn watch(&self, viewer: Box<dyn Viewer>) -> Result<Box<dyn Watching>>;
}

/// A capture going on. Dropping it closes the screen or the camera at once.
pub trait Recording: Send + Sync {
    fn control(&self, controls: Controls);
    /// The next picture of a layer is to be a whole one. Repeated requests make a single one.
    fn ask_keyframe(&self, layer: u8);
}

/// Is given what is captured, from a thread that must not wait, and must not call the
/// [`Recording`] back.
pub trait Host: Send {
    fn encoded(&mut self, picture: Encoded<'_>);
    /// Of ourselves, while [`Controls::preview`] asks for it.
    fn preview(&mut self, _image: Image) {}
    fn event(&mut self, event: Event);
}

/// The video of someone, being decoded.
pub trait Watching: Send + Sync {
    /// In the order they were sent. From any thread, without waiting: one too many is dropped, and
    /// a whole picture asked for.
    fn push(&self, picture: Received<'_>);
    /// How large it is drawn, in real pixels: no larger picture is made. `None` while it is hidden:
    /// nothing is decoded, and a whole picture is asked for afterwards.
    fn show(&self, size: Option<(u32, u32)>);
}

/// Is given what someone shows, from a thread that must not wait, and must not call the
/// [`Watching`] back. Only the last picture matters: the ones before may be thrown away.
pub trait Viewer: Send {
    /// Not for a picture that is the same as the last one: there would be nothing to draw.
    fn image(&mut self, image: Image);
    fn event(&mut self, event: ViewerEvent);
}
