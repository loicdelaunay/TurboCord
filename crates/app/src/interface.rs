//! What only the interface remembers between two runs.

use crate::shared::AppExt;
use gpui_kit::{App, Bounds, Pixels, Size, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};
use turbocord_core::Core;

/// Add a field here for anything else to keep; all of them are optional.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Interface {
    pub window: Option<SavedWindow>,
    /// The small one of a call.
    pub mini: Option<SavedWindow>,
    /// Tone of the emoji of people, from 0 (yellow) to 5.
    pub skin_tone: u8,
    /// Where GIFs were last searched.
    pub gif_source: Option<turbocord_core::gif::GifSource>,
    /// Where a picture was last looked for on the web.
    pub picture_search: Option<crate::popups::reverse::Service>,
    /// The user knows that such a search shows a private picture to the service.
    pub private_search_told: bool,
    /// The user knows that the sound of Discord does not go through the proxy of the system.
    pub direct_calls_told: bool,
    /// The user knows that closing the window does not quit.
    pub background_told: bool,
    /// The Material You theme takes the colour of the system at each start.
    pub follow_accent: bool,
    /// The controls of what plays are reduced to one line.
    pub player_folded: bool,
    /// The widths of the panels.
    pub panels: crate::look::Sizes,
    /// Conversations translated their own way, the last one chosen at the end.
    pub translated: Vec<crate::translate::Conversation>,
    /// Those of the developer mode.
    pub tools: crate::dev::Open,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct SavedWindow {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default)]
    maximized: bool,
}

impl From<WindowBounds> for SavedWindow {
    fn from(state: WindowBounds) -> Self {
        let Bounds { origin, size } = state.get_bounds();
        Self {
            x: origin.x.into(),
            y: origin.y.into(),
            width: size.width.into(),
            height: size.height.into(),
            maximized: !matches!(state, WindowBounds::Windowed(_)),
        }
    }
}

/// What the system draws around the bounds it is given: the title bar, then the other sides.
/// Only Windows places it outside of them without checking that it stays on the screen.
/// `bare` is a window whose title bar we draw ourselves.
pub fn frame(bare: bool) -> (f32, f32) {
    match (cfg!(windows), bare) {
        (true, false) => (32.0, 8.0),
        // Windows still puts the border that resizes it outside, at the top as well.
        (true, true) => (8.0, 8.0),
        (false, _) => (0.0, 0.0),
    }
}

/// The largest window of at most `wanted`, in the middle of `area`, with its frame visible.
pub fn placed(wanted: Size<Pixels>, area: Bounds<Pixels>, (title, side): (f32, f32)) -> Bounds<Pixels> {
    let room = Bounds::new(
        area.origin + point(px(side), px(title)),
        size(area.size.width - px(2.0 * side), area.size.height - px(title + side)),
    );
    Bounds::centered_at(room.center(), wanted.min(&room.size))
}

/// Where the window opens the first time.
pub fn first_place(area: Option<Bounds<Pixels>>, frame: (f32, f32)) -> WindowBounds {
    let wanted = size(px(1280.0), px(800.0));
    WindowBounds::Windowed(area.map_or(Bounds::new(point(px(0.0), px(0.0)), wanted), |a| placed(wanted, a, frame)))
}

impl SavedWindow {
    /// `None` when most of it would be outside of every screen.
    /// `screens` are the parts that the bars of the system leave free.
    pub fn restore(self, screens: &[Bounds<Pixels>], frame: (f32, f32)) -> Option<WindowBounds> {
        let mut bounds = Bounds::new(point(px(self.x), px(self.y)), size(px(self.width), px(self.height)));
        let seen = |s: &&Bounds<Pixels>| {
            let common = s.intersect(&bounds);
            common.size.width >= px(100.0) && common.size.height >= px(100.0)
        };
        let shown: Vec<_> = screens.iter().filter(seen).collect();
        // The screen became smaller: without its title bar, the window could not be moved.
        // A window put against the top may be a few pixels above it.
        let title = bounds.top() - px(frame.0);
        if let Some(screen) = shown.first()
            && !shown.iter().any(|s| title >= s.top() - px(8.0))
        {
            bounds = placed(bounds.size, **screen, frame);
        }
        let sane = self.width >= 200.0 && self.height >= 200.0;
        (!shown.is_empty() && sane).then_some(if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        })
    }
}

impl SavedWindow {
    /// The same for a small window, which has no title bar: inside of a screen, or nowhere.
    pub fn restore_small(self, screens: &[Bounds<Pixels>], least: Size<Pixels>) -> Option<Bounds<Pixels>> {
        let (origin, size) = (point(px(self.x), px(self.y)), size(px(self.width), px(self.height)));
        let bounds = Bounds::new(origin, size.max(&least));
        screens.iter().any(|s| s.contains(&bounds.center())).then_some(bounds)
    }
}

pub fn read(core: &Core) -> Interface {
    core.read(|s| Interface::deserialize(&s.saved.interface).unwrap_or_default())
}

pub fn update(cx: &App, f: impl FnOnce(&mut Interface)) {
    let mut interface = read(cx.core());
    f(&mut interface);
    // Fails only for maps with strange keys, and there is none.
    if let Ok(value) = serde_json::to_value(interface) {
        cx.core().set_interface_state(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_comes_back_where_it_can_be_seen() {
        let screen = Bounds::new(point(px(0.0), px(0.0)), size(px(1920.0), px(1080.0)));
        let bounds = Bounds::new(point(px(100.0), px(50.0)), size(px(900.0), px(700.0)));
        let saved = SavedWindow::from(WindowBounds::Maximized(bounds));
        assert_eq!(saved.restore(&[screen], (0.0, 0.0)), Some(WindowBounds::Maximized(bounds)));
        // That screen was unplugged.
        let away = SavedWindow { x: 1900.0, ..saved };
        assert_eq!(away.restore(&[screen], (0.0, 0.0)), None);
        assert_eq!(saved.restore(&[], (0.0, 0.0)), None);
        assert_eq!(SavedWindow { width: 3.0, ..saved }.restore(&[screen], (0.0, 0.0)), None);
    }

    #[test]
    fn the_title_bar_stays_on_a_small_screen() {
        // 1920 × 1080 at 150 %, with the taskbar of Windows.
        let area = Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(672.0)));
        let frame = (32.0, 8.0);
        let first = placed(size(px(1280.0), px(800.0)), area, frame);
        assert_eq!(first, Bounds::new(point(px(8.0), px(32.0)), size(px(1264.0), px(632.0))));

        let saved = |x, y, width, height| SavedWindow { x, y, width, height, maximized: false };
        // Kept on a larger screen, then the screen changed.
        let back = saved(0.0, -40.0, 1280.0, 800.0).restore(&[area], frame);
        assert_eq!(back, Some(WindowBounds::Windowed(first)));
        // Against the top, or lower than the screen: this is where the user put it.
        for kept in [saved(100.0, 31.0, 900.0, 600.0), saved(100.0, 300.0, 900.0, 600.0)] {
            let bounds = Bounds::new(point(px(kept.x), px(kept.y)), size(px(900.0), px(600.0)));
            assert_eq!(kept.restore(&[area], frame), Some(WindowBounds::Windowed(bounds)));
        }
        // Between two screens, one above the other.
        let above = Bounds::new(point(px(0.0), px(-1080.0)), size(px(1920.0), px(1080.0)));
        let across = saved(0.0, -300.0, 900.0, 600.0);
        let bounds = Bounds::new(point(px(0.0), px(-300.0)), size(px(900.0), px(600.0)));
        assert_eq!(across.restore(&[area, above], frame), Some(WindowBounds::Windowed(bounds)));
    }
}
