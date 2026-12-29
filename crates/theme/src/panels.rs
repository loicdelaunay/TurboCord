use crate::Metrics;
use crate::density::HYSTERESIS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Always visible, next to the chat.
    Docked,
    /// Not enough room: opened on demand, above the chat.
    Overlay,
    /// The user closed it.
    Hidden,
}

/// Where the panels around the chat go for a window width. When room runs out
/// the members leave first, then the channel sidebar, then the guild rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panels {
    pub rail: Placement,
    pub sidebar: Placement,
    pub members: Placement,
}

impl Panels {
    /// `current` is the previous result, kept near a limit so that resizing does
    /// not flicker. `members_open` is what the user asked for.
    pub fn fit(width: f32, metrics: &Metrics, members_open: bool, current: Option<Panels>) -> Panels {
        Self::fit_around(metrics.chat_min_width, width, metrics, members_open, current)
    }

    /// Same as [`Self::fit`], around conversations that need `content` together: the
    /// members give them their room.
    pub fn fit_around(
        content: f32,
        width: f32,
        metrics: &Metrics,
        members_open: bool,
        current: Option<Panels>,
    ) -> Panels {
        let place = |panel: fn(&Panels) -> Placement, needed: f32| {
            // Only a panel that was pushed out must win some margin to come back.
            let margin = if current.is_some_and(|c| panel(&c) == Placement::Overlay) { HYSTERESIS } else { 0.0 };
            if width >= needed + margin { Placement::Docked } else { Placement::Overlay }
        };
        let rail = metrics.chat_min_width + metrics.rail_width;
        let sidebar = rail + metrics.sidebar_width;
        Panels {
            rail: place(|p| p.rail, rail),
            sidebar: place(|p| p.sidebar, sidebar),
            members: if members_open {
                let more = (content - metrics.chat_min_width).max(0.0);
                place(|p| p.members, sidebar + metrics.members_width + more)
            } else {
                Placement::Hidden
            },
        }
    }

    /// Width left to the chat.
    pub fn chat_width(&self, width: f32, metrics: &Metrics) -> f32 {
        let docked = |placement, size| if placement == Placement::Docked { size } else { 0.0 };
        (width
            - docked(self.rail, metrics.rail_width)
            - docked(self.sidebar, metrics.sidebar_width)
            - docked(self.members, metrics.members_width))
        .max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::Placement::*;
    use super::*;
    use crate::Density;

    fn fit(width: f32, members: bool, current: Option<Panels>) -> (Placement, Placement, Placement) {
        let p = Panels::fit(width, Density::Normal.metrics(), members, current);
        (p.rail, p.sidebar, p.members)
    }

    #[test]
    fn panels_leave_one_after_the_other() {
        assert_eq!(fit(1400.0, true, None), (Docked, Docked, Docked));
        assert_eq!(fit(1400.0, false, None), (Docked, Docked, Hidden));
        assert_eq!(fit(900.0, true, None), (Docked, Docked, Overlay));
        assert_eq!(fit(600.0, true, None), (Docked, Overlay, Overlay));
        assert_eq!(fit(420.0, false, None), (Overlay, Overlay, Hidden));
    }

    #[test]
    fn the_members_leave_their_room_to_several_conversations() {
        let metrics = Density::Normal.metrics();
        let fit = |content| Panels::fit_around(content, 1280.0, metrics, true, None);
        assert_eq!(fit(100.0), Panels::fit(1280.0, metrics, true, None));
        assert_eq!((fit(720.0).members, fit(721.0).members), (Docked, Overlay));
        assert_eq!((fit(2000.0).sidebar, fit(2000.0).rail), (Docked, Docked), "the way to other channels stays");
    }

    #[test]
    fn a_panel_comes_back_only_with_some_margin() {
        let limit = 400.0 + 72.0 + 248.0;
        let metrics = Density::Normal.metrics();
        let wide = Panels::fit(limit, metrics, false, None);
        assert_eq!(wide.sidebar, Docked);
        let narrow = Panels::fit(limit - 1.0, metrics, false, Some(wide));
        assert_eq!(narrow.sidebar, Overlay);
        assert_eq!(Panels::fit(limit + 10.0, metrics, false, Some(narrow)), narrow);
        assert_eq!(Panels::fit(limit + HYSTERESIS, metrics, false, Some(narrow)), wide);
        // Reopening the member list is not a resize: no margin.
        let members = limit + metrics.members_width;
        assert_eq!(Panels::fit(members, metrics, true, Some(wide)).members, Docked);
    }

    #[test]
    fn docked_panels_always_leave_room_for_the_chat() {
        for density in Density::ALL {
            let m = density.metrics();
            let mut width = 200.0;
            while width < 3000.0 {
                let panels = Panels::fit(width, m, true, None);
                assert!(panels.chat_width(width, m) >= m.chat_min_width.min(width), "{density:?} {width}");
                width += 7.0;
            }
        }
    }
}
