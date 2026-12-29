//! Screens and windows of Windows and macOS, and cameras everywhere, through `moq-video`.

use super::error;
use crate::{Error, Result, Settings, Source, SourceId};
use moq_video::{
    Frame, FrameRate,
    capture::{self, Config, Cursor, DisplaySelection, Stream},
};
use std::time::{Duration, Instant};

/// A window that changes size, or a screen, closes the stream: it is opened again, unless that
/// brings nothing.
const REOPENED: u32 = 5;
const LATELY: Duration = Duration::from_secs(5);

pub struct Native {
    config: Config,
    stream: Option<Stream>,
    /// Times it was opened again without a picture since, or in a short time.
    opened: (u32, Instant),
}

impl Native {
    pub async fn open(source: &Source, settings: &Settings) -> Result<Self> {
        if !super::offers::possible(source.is_camera()) {
            return Err(Error::Unsupported);
        }
        let config = config(source, settings)?;
        let stream = capture::open(&config).await.map_err(|e| error(e, false))?;
        Ok(Self { config, stream: Some(stream), opened: (0, Instant::now()) })
    }

    pub async fn next(&mut self) -> Result<Frame> {
        loop {
            let Some(stream) = &mut self.stream else {
                if self.opened.1.elapsed() > LATELY {
                    self.opened = (0, Instant::now());
                }
                if self.opened.0 >= REOPENED {
                    return Err(Error::Lost);
                }
                let stream = capture::open(&self.config).await.map_err(|e| error(e, true))?;
                self.stream = Some(stream);
                self.opened.0 += 1;
                continue;
            };
            match stream.read().await.map_err(|e| error(e, true))? {
                Some(frame) => return Ok(frame),
                None => self.stream = None,
            }
        }
    }
}

pub fn config(source: &Source, settings: &Settings) -> Result<Config> {
    let mut config = Config::default();
    config.source = match source {
        // The main one, see `offers`.
        Source::Screen(SourceId(id)) if id.is_empty() => capture::Source::Display(DisplaySelection::default()),
        Source::Screen(SourceId(id)) => capture::Source::Display(DisplaySelection::new(id.clone())),
        Source::Window(SourceId(id)) => capture::Source::Window(id.clone()),
        Source::Camera(id) => capture::Source::Camera(id.as_ref().map(|id| id.0.clone())),
        Source::Chooser => return Err(Error::Unsupported),
    };
    if source.is_camera() {
        // The nearest that it has.
        config.width = Some(settings.width);
        config.height = Some(settings.height);
    }
    config.framerate = FrameRate::new(settings.framerate.max(1), 1).ok();
    config.cursor = if settings.cursor { Cursor::Drawn } else { Cursor::Hidden };
    Ok(config)
}
