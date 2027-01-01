//! A window without the title bar of the system: its tabs are at the very top, with the buttons of
//! the window at their end.

use crate::i18n::{Translate, shell as t};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::components::{Caption, CaptionButtons, CaptionLabels};
use std::sync::atomic::{AtomicBool, Ordering};
use turbocord_core::{Layout, PaneId, Settings};
use turbocord_ui::theme::{ColorRole, Type, TypeExt, color};

/// Where we can do without. The others keep the bar of the system: macOS has its buttons on the
/// left, over the servers, and Linux leaves the edges of such a window for us to handle.
pub const AVAILABLE: bool = cfg!(windows);
/// Of the buttons, whatever the density and the zoom.
pub const HEIGHT: f32 = 32.0;

/// Decided when the window opens: the system does not change its mind afterwards.
static BARE: AtomicBool = AtomicBool::new(false);

pub fn is_bare() -> bool {
    BARE.load(Ordering::Relaxed)
}

pub fn decide(settings: &Settings) -> bool {
    // To look at it from Linux, where the buttons do nothing.
    let drawn = cfg!(debug_assertions) && std::env::var_os("TURBOCORD_DEV_CAPTION").is_some();
    let bare = (AVAILABLE && !cfg!(test) && !settings.system_title_bar) || drawn;
    BARE.store(bare, Ordering::Relaxed);
    bare
}

/// The width that the buttons take at the end of the first line.
pub fn taken(window: &Window) -> f32 {
    if is_bare() { CaptionButtons::trailing_for_style(Caption::Windows, window) } else { 0.0 }
}

/// Above everything else. Once in the window.
pub fn buttons(height: f32, cx: &App) -> Option<impl IntoElement + use<>> {
    let labels = || CaptionLabels {
        minimize: cx.t(t::MINIMIZE),
        maximize: cx.t(t::MAXIMIZE),
        restore: cx.t(t::RESTORE),
        close: cx.t(t::CLOSE),
    };
    is_bare().then(|| CaptionButtons::new(px(height), labels()).caption(Caption::Windows))
}

/// A bar of its own, when the first line of the window is not that of the tabs.
pub fn bar() -> Option<impl IntoElement> {
    is_bare().then(|| {
        div()
            .id("title-bar")
            .window_control_area(WindowControlArea::Drag)
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(HEIGHT))
            .px(px(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOWEST))
            .type_scale(Type::Small)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .child("TurboCord")
    })
}

/// The panes against the top of the window, the one in its right corner coming last.
pub fn top(layout: &Layout) -> Vec<PaneId> {
    match layout {
        Layout::Pane(id) => vec![*id],
        Layout::Split(split) if split.axis == turbocord_core::Axis::Row => {
            split.parts.iter().flat_map(|part| top(&part.place)).collect()
        }
        Layout::Split(split) => split.parts.first().map(|part| top(&part.place)).unwrap_or_default(),
    }
}
