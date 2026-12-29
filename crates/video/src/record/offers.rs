//! What there is to share, and what each looks like now.

use super::{error, native::Native};
use crate::{Error, Image, Offer, Offers, Result, Settings, Source, SourceId, picture};
use moq_video::capture;
use std::{future::Future, time::Duration};

/// For a picture of a window. The system may be asking the user for something.
const STILL: Duration = Duration::from_secs(4);

fn wait<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build();
    runtime.map_err(|e| Error::Other(e.to_string()))?.block_on(work)
}

/// Asks the user for nothing. Without the right to see the screen, macOS only gives the names of
/// the screens: choosing one is when it asks.
pub fn offers() -> Result<Offers> {
    if !possible() {
        return Err(Error::Unsupported);
    }
    #[cfg(target_os = "linux")]
    let (screens, windows, chooser) = super::x11::offers()?;
    #[cfg(not(target_os = "linux"))]
    let (screens, windows, chooser) = wait(native::listed())?;
    // A computer without a camera is not an error.
    let cameras = wait(async { capture::cameras().await.map_err(|e| error(e, false)) }).unwrap_or_default();
    let cameras = cameras.into_iter().enumerate().map(|(index, camera)| Offer {
        source: Source::Camera(Some(SourceId(camera.id))),
        name: camera.name,
        application: None,
        size: None,
        is_default: index == 0,
    });
    Ok(Offers { screens, windows, cameras: cameras.collect(), chooser })
}

/// Never larger than asked, and never asks the user for anything either.
pub fn still(source: &Source, size: (u32, u32)) -> Result<Image> {
    if source.is_camera() || matches!(source, Source::Chooser) || !possible() {
        return Err(Error::Unsupported);
    }
    if !allowed() {
        return Err(Error::Refused);
    }
    #[cfg(target_os = "linux")]
    let frame = super::x11::still(source)?;
    #[cfg(not(target_os = "linux"))]
    let frame = wait(async {
        let settings = Settings { framerate: 5, cursor: false, ..Settings::default() };
        let first = async { Native::open(source, &settings).await?.next().await };
        tokio::time::timeout(STILL, first).await.map_err(|_| Error::NoAnswer)?
    })?;
    #[cfg(target_os = "linux")]
    let _ = (STILL, Native::open, Settings::default);
    picture::shown(&frame, size, 0).ok_or_else(|| Error::Other("no picture".into()))
}

/// Whether this version of the system can capture and encode at all. Before macOS 12.3 it has not
/// even the functions, and an edition of Windows comes without Media Foundation.
#[cfg(target_os = "macos")]
pub fn possible() -> bool {
    objc2::runtime::AnyClass::get(c"SCStream").is_some()
}

#[cfg(windows)]
pub fn possible() -> bool {
    crate::system::has_media_foundation()
}

#[cfg(target_os = "linux")]
pub fn possible() -> bool {
    true
}

/// Whether the user already agreed to have the screen seen. `moq-video` asks when a capture starts,
/// and macOS then usually refuses until the next start of the application.
#[cfg(target_os = "macos")]
fn allowed() -> bool {
    screen::allowed()
}

#[cfg(not(target_os = "macos"))]
fn allowed() -> bool {
    true
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod screen {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }

    pub fn allowed() -> bool {
        // SAFETY: takes nothing. There since macOS 11.
        unsafe { CGPreflightScreenCaptureAccess() }
    }
}

#[cfg(not(target_os = "linux"))]
mod native {
    use super::*;

    type Listed = (Vec<Offer>, Vec<Offer>, bool);

    pub async fn listed() -> Result<Listed> {
        let displays = async { capture::displays().await.map_err(|e| error(e, false)) };
        // Naming the screens takes the right to see them too: without it, the main one alone.
        if !allowed() {
            let main = Offer {
                source: Source::Screen(SourceId(String::new())),
                name: String::new(),
                application: None,
                size: None,
                is_default: true,
            };
            return Ok((vec![main], Vec::new(), false));
        }
        let screens = displays.await?.into_iter().enumerate().map(|(index, screen)| Offer {
            source: Source::Screen(SourceId(screen.id)),
            name: screen.name,
            application: None,
            size: Some((screen.width, screen.height)),
            is_default: index == 0,
        });
        let screens = screens.collect();
        let windows = capture::windows().await.map_err(|e| error(e, false))?;
        let windows = windows.into_iter().filter(|window| !is_ours(window)).map(|window| Offer {
            source: Source::Window(SourceId(window.id)),
            name: window.title,
            application: Some(window.app).filter(|app| !app.is_empty()),
            size: Some((window.width, window.height)),
            is_default: false,
        });
        Ok((screens, windows.collect(), false))
    }

    /// By its process on Windows, by the name of the application on macOS.
    fn is_ours(window: &capture::Window) -> bool {
        #[cfg(windows)]
        return crate::system::process_of(&window.id) == Some(std::process::id());
        #[cfg(target_os = "macos")]
        return window.app == "TurboCord";
    }
}
