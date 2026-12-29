//! The screens, cameras and codecs of this computer.

use crate::{
    Backend, Codec, Codecs, Controls, Host, Image, Offers, OpenH264, Recording, Result, Settings, Source, Viewer,
    Watching,
    record::{self, encoder::Encoders},
    watch::{self, Decoders},
};
use std::{path::PathBuf, sync::Arc};

/// The devices of this computer. Opens nothing by itself.
pub struct System {
    codec: OpenH264,
    encoders: Arc<Encoders>,
    decoders: Arc<Decoders>,
}

impl System {
    /// `program` is started again to decode. It must call [`run_decoder`] first thing in `main`.
    pub fn new(program: PathBuf, codec: OpenH264) -> Self {
        Self {
            encoders: Arc::new(Encoders::new(codec.clone())),
            decoders: Arc::new(Decoders::new(program, codec.clone())),
            codec,
        }
    }

    /// With an H.264 codec built from its source, whatever the system has, and a source that a test
    /// draws. Never in what is published.
    #[cfg(feature = "testing")]
    pub fn built(program: PathBuf, painter: crate::testing::Painter) -> Self {
        let codec = OpenH264::new("/nonexistent");
        Self {
            encoders: Arc::new(Encoders::built(codec.clone(), painter)),
            decoders: Arc::new(Decoders::built(program, codec.clone())),
            codec,
        }
    }
}

/// The program that is running, to be started again as a decoder. On Linux it is the very file
/// that runs, even when an update or a package replaced it since.
pub fn this_program() -> PathBuf {
    if cfg!(target_os = "linux") {
        return "/proc/self/exe".into();
    }
    // Without a path, decoding fails and says so: nothing else depends on it.
    std::env::current_exe().unwrap_or_default()
}

/// Turns this process into a decoder and never returns when it was started as one. Does nothing
/// otherwise. Before anything else in `main`: this process is about to read what strangers send.
pub fn run_decoder() {
    watch::run();
}

impl Backend for System {
    fn offers(&self) -> Result<Offers> {
        record::offers::offers()
    }

    fn preview(&self, source: &Source, size: (u32, u32)) -> Result<Image> {
        record::offers::still(source, size)
    }

    fn codecs(&self) -> Codecs {
        let cisco = self.codec.is_installed();
        let codec = |system: Option<&str>| match system {
            Some(name) => Codec::System(name.to_owned()),
            None if cisco => Codec::OpenH264,
            None => Codec::None(watch::missing()),
        };
        Codecs { encode: codec(self.encoders.system()), decode: codec(self.decoders.system()) }
    }

    fn record(
        &self,
        source: Source,
        settings: Settings,
        controls: Controls,
        host: Box<dyn Host>,
    ) -> Result<Box<dyn Recording>> {
        record::start(self.encoders.clone(), source, settings, controls, host)
    }

    fn watch(&self, viewer: Box<dyn Viewer>) -> Result<Box<dyn Watching>> {
        self.decoders.watch(viewer)
    }
}

/// Some editions of Windows come without it. Asked before the first call: the program is linked so
/// that these libraries are only looked for then (see `crates/app/build.rs`), and a call without
/// them would end it.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn has_media_foundation() -> bool {
    use windows::{
        Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        core::w,
    };
    static THERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *THERE.get_or_init(|| {
        // SAFETY: libraries of the system, kept until the end.
        [w!("mfplat.dll"), w!("mf.dll"), w!("mfreadwrite.dll")]
            .into_iter()
            .all(|name| unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok())
    })
}

/// Whose window it is, by the name that `moq-video` gives it.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn process_of(window: &str) -> Option<u32> {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::GetWindowThreadProcessId};
    let window: usize = window.strip_prefix("window:").unwrap_or(window).parse().ok()?;
    let mut process = 0;
    // SAFETY: only reads who made a window, which may be gone.
    unsafe { GetWindowThreadProcessId(HWND(window as *mut _), Some(&mut process)) };
    (process != 0).then_some(process)
}

/// Whether the system has something by that name. What it lacks is a null address in this program.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn has(name: &std::ffi::CStr) -> bool {
    // SAFETY: looks a name up among the libraries that are already there.
    !unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) }.is_null()
}

/// The same on macOS, which tells it without the right to see the screen.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn process_of(window: &str) -> Option<u32> {
    use objc2::runtime::AnyObject;
    use objc2_core_foundation::CFRetained;
    use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption, kCGWindowOwnerPID};
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
    let window = window.strip_prefix("window:").unwrap_or(window).parse().ok()?;
    let list = CGWindowListCopyWindowInfo(CGWindowListOption::OptionIncludingWindow, window)?;
    // SAFETY: a list of dictionaries, says its documentation, in the types that both frameworks
    // share. It lives until the end of this function.
    let (list, key) = unsafe {
        let list: &NSArray<NSDictionary<NSString, AnyObject>> = &*CFRetained::as_ptr(&list).as_ptr().cast();
        (list, &*std::ptr::from_ref(kCGWindowOwnerPID).cast::<NSString>())
    };
    let process = list.firstObject()?.objectForKey(key)?.downcast::<NSNumber>().ok()?;
    u32::try_from(process.intValue()).ok()
}
