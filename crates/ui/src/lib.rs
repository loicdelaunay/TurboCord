//! Material 3 components for TurboCord, on top of GPUI Kit.
//!
//! Components take their data by value and answer through callbacks: this crate
//! knows nothing about instances, guilds or the network. Call [`init`] and
//! [`Media::init`] once, then wrap the content of each window in [`root`].

pub mod avatar;
pub mod base;
pub mod channels;
pub mod code;
pub mod color_picker;
pub mod composer;
pub mod content;
pub mod controls;
pub mod devtools;
pub mod emoji;
pub mod flair;
pub mod fonts;
pub mod highlight;
pub mod icons;
pub mod interact;
pub mod markdown;
pub mod media;
pub mod message;
pub mod meter;
pub mod ornament;
pub mod overlay;
pub mod page;
pub mod picker;
pub mod rail;
mod strings;
pub mod tabs;
pub mod theme;
pub mod video;
pub mod wave;

pub use media::Media;
pub use strings::{Label, Strings};
pub use theme::{Metrics, UiExt, UiTheme, init};

use gpui_kit::{prelude::*, *};
use theme::{ColorRole, Type, TypeExt, color};

/// Opens a web address in the browser. Anything but http and https is refused:
/// messages come from strangers.
pub fn open_link(url: &str, cx: &App) -> bool {
    let is_web = markdown::is_web_url(url);
    if is_web {
        cx.open_url(url);
    }
    is_web
}

/// The background, fonts and text colour of a window's content.
pub fn root(content: impl IntoElement, cx: &mut App) -> Div {
    let start = std::time::Instant::now();
    let measure = canvas(|_, _, _| (), move |_, (), _, cx| cx.default_global::<devtools::Frames>().record(start));
    div()
        .relative()
        .size_full()
        .bg(color(ColorRole::SURFACE))
        .text_color(color(ColorRole::ON_SURFACE))
        .font_family(cx.ui().font_family())
        .type_scale(Type::Body)
        .child(content)
        // Last, so that it is painted after everything it measures.
        .child(measure.absolute().size_0())
}
