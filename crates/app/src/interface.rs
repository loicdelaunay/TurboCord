//! What only the interface remembers between two runs.

use crate::shared::AppExt;
use gpui_kit::{App, Bounds, Pixels, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};
use turbocord_core::Core;

/// Add a field here for anything else to keep; all of them are optional.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Interface {
    pub window: Option<SavedWindow>,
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

impl SavedWindow {
    /// `None` when most of it would be outside of every screen.
    pub fn restore(self, screens: &[Bounds<Pixels>]) -> Option<WindowBounds> {
        let bounds = Bounds::new(point(px(self.x), px(self.y)), size(px(self.width), px(self.height)));
        let seen = screens.iter().any(|s| {
            let common = s.intersect(&bounds);
            common.size.width >= px(100.0) && common.size.height >= px(100.0)
        });
        let sane = self.width >= 200.0 && self.height >= 200.0;
        (seen && sane).then_some(if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        })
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
        assert_eq!(saved.restore(&[screen]), Some(WindowBounds::Maximized(bounds)));
        // That screen was unplugged.
        let away = SavedWindow { x: 1900.0, ..saved };
        assert_eq!(away.restore(&[screen]), None);
        assert_eq!(saved.restore(&[]), None);
        assert_eq!(SavedWindow { width: 3.0, ..saved }.restore(&[screen]), None);
    }
}
