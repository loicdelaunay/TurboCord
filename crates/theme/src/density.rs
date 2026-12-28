use crate::names::named;

named! {
    pub enum Density {
        SuperCompact = "super_compact",
        Compact = "compact",
        Normal = "normal",
        Large = "large",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageLayout {
    /// Time, author and text on the same line, without an avatar.
    Inline,
    /// Avatar on the left, author above the text.
    Cozy,
}

/// Dimensions in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub message_layout: MessageLayout,
    /// Multiplies every text size of the theme.
    pub text_scale: f32,

    pub rail_width: f32,
    /// A guild icon in the rail.
    pub rail_item: f32,
    pub sidebar_width: f32,
    pub members_width: f32,
    /// The chat never gets narrower than this because of a docked panel.
    pub chat_min_width: f32,
    /// The smallest pane when conversations share the window.
    pub pane_min_width: f32,
    pub pane_min_height: f32,

    pub header_height: f32,
    pub channel_row: f32,
    pub member_row: f32,
    /// A row of menus, settings and pickers.
    pub list_row: f32,
    pub composer_height: f32,

    /// Next to a message; 0 when the layout is inline.
    pub avatar_message: f32,
    /// In lists of people.
    pub avatar_list: f32,
    pub icon: f32,
    pub icon_small: f32,

    /// Inside panels and cards.
    pub padding: f32,
    /// Between neighbouring controls.
    pub gap: f32,
    /// Between two messages of the same author.
    pub message_gap: f32,
    /// Between two groups of messages.
    pub group_gap: f32,
    /// The smallest side of anything clickable.
    pub touch_target: f32,
}

/// Width at which each density after the first starts, in automatic mode.
const AUTO: [(f32, Density); 3] = [(760.0, Density::Compact), (1120.0, Density::Normal), (2200.0, Density::Large)];
/// How far past a limit the window must go, so that resizing around it does not flicker.
pub(crate) const HYSTERESIS: f32 = 24.0;

impl Density {
    /// The density for a window `width`, staying on `current` near a limit.
    pub fn auto(width: f32, current: Option<Density>) -> Density {
        let mut density = Density::SuperCompact;
        for (start, next) in AUTO {
            let margin = match current {
                Some(current) if current >= next => -HYSTERESIS,
                Some(_) => HYSTERESIS,
                None => 0.0,
            };
            if width >= start + margin {
                density = next;
            }
        }
        density
    }

    pub const fn metrics(self) -> &'static Metrics {
        match self {
            Density::SuperCompact => &Metrics {
                message_layout: MessageLayout::Inline,
                text_scale: 0.86,
                rail_width: 40.0,
                rail_item: 28.0,
                sidebar_width: 176.0,
                members_width: 160.0,
                chat_min_width: 280.0,
                pane_min_width: 200.0,
                pane_min_height: 130.0,
                header_height: 32.0,
                channel_row: 20.0,
                member_row: 22.0,
                list_row: 24.0,
                composer_height: 30.0,
                avatar_message: 0.0,
                avatar_list: 16.0,
                icon: 16.0,
                icon_small: 14.0,
                padding: 6.0,
                gap: 4.0,
                message_gap: 0.0,
                group_gap: 2.0,
                touch_target: 20.0,
            },
            Density::Compact => &Metrics {
                message_layout: MessageLayout::Cozy,
                text_scale: 0.93,
                rail_width: 56.0,
                rail_item: 40.0,
                sidebar_width: 208.0,
                members_width: 192.0,
                chat_min_width: 340.0,
                pane_min_width: 240.0,
                pane_min_height: 170.0,
                header_height: 40.0,
                channel_row: 26.0,
                member_row: 32.0,
                list_row: 32.0,
                composer_height: 38.0,
                avatar_message: 32.0,
                avatar_list: 24.0,
                icon: 18.0,
                icon_small: 16.0,
                padding: 10.0,
                gap: 6.0,
                message_gap: 1.0,
                group_gap: 8.0,
                touch_target: 26.0,
            },
            Density::Normal => &Metrics {
                message_layout: MessageLayout::Cozy,
                text_scale: 1.0,
                rail_width: 72.0,
                rail_item: 48.0,
                sidebar_width: 248.0,
                members_width: 240.0,
                chat_min_width: 400.0,
                pane_min_width: 280.0,
                pane_min_height: 210.0,
                header_height: 48.0,
                channel_row: 34.0,
                member_row: 42.0,
                list_row: 40.0,
                composer_height: 48.0,
                avatar_message: 40.0,
                avatar_list: 32.0,
                icon: 20.0,
                icon_small: 18.0,
                padding: 14.0,
                gap: 8.0,
                message_gap: 2.0,
                group_gap: 16.0,
                touch_target: 32.0,
            },
            Density::Large => &Metrics {
                message_layout: MessageLayout::Cozy,
                text_scale: 1.2,
                rail_width: 88.0,
                rail_item: 60.0,
                sidebar_width: 304.0,
                members_width: 288.0,
                chat_min_width: 480.0,
                pane_min_width: 340.0,
                pane_min_height: 260.0,
                header_height: 64.0,
                channel_row: 48.0,
                member_row: 56.0,
                list_row: 56.0,
                composer_height: 60.0,
                avatar_message: 52.0,
                avatar_list: 40.0,
                icon: 24.0,
                icon_small: 22.0,
                padding: 18.0,
                gap: 12.0,
                message_gap: 4.0,
                group_gap: 20.0,
                // Material's minimum for a finger.
                touch_target: 48.0,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_density_follows_the_width() {
        let widths = [
            (300.0, Density::SuperCompact),
            (800.0, Density::Compact),
            (1400.0, Density::Normal),
            (2560.0, Density::Large),
        ];
        for (width, expected) in widths {
            assert_eq!(Density::auto(width, None), expected);
            // From any density, a width far from a limit gives the same answer.
            for current in Density::ALL {
                assert_eq!(Density::auto(width, Some(*current)), expected, "{width} from {current:?}");
            }
        }
    }

    #[test]
    fn resizing_around_a_limit_does_not_flicker() {
        for (limit, above) in AUTO {
            let below = Density::auto(limit - 100.0, None);
            for current in [below, above] {
                for width in [limit - 10.0, limit, limit + 10.0] {
                    assert_eq!(Density::auto(width, Some(current)), current);
                }
            }
            assert_eq!(Density::auto(limit + HYSTERESIS, Some(below)), above);
            assert_eq!(Density::auto(limit - HYSTERESIS - 1.0, Some(above)), below);
        }
    }

    #[test]
    fn metrics_grow_with_density_and_fit_together() {
        for pair in Density::ALL.windows(2) {
            let (a, b) = (pair[0].metrics(), pair[1].metrics());
            for (small, big) in [
                (a.text_scale, b.text_scale),
                (a.rail_width, b.rail_width),
                (a.sidebar_width, b.sidebar_width),
                (a.channel_row, b.channel_row),
                (a.member_row, b.member_row),
                (a.avatar_message, b.avatar_message),
                (a.touch_target, b.touch_target),
                (a.group_gap, b.group_gap),
                (a.pane_min_width, b.pane_min_width),
                (a.pane_min_height, b.pane_min_height),
            ] {
                assert!(small < big, "{:?}", pair);
            }
        }
        for density in Density::ALL {
            let m = density.metrics();
            for clickable in [m.channel_row, m.member_row, m.list_row, m.composer_height, m.header_height, m.rail_item]
            {
                assert!(clickable >= m.touch_target, "{density:?}");
            }
            assert!(m.avatar_list < m.member_row && m.rail_item < m.rail_width && m.icon < m.channel_row);
            assert_eq!(m.message_layout == MessageLayout::Inline, m.avatar_message == 0.0);
            // Two panes fit where one conversation is comfortable, and a pane always
            // has some messages between its tabs, its header and its field.
            assert!(m.pane_min_width < m.chat_min_width);
            assert!(m.pane_min_height > m.header_height * 2.0 + m.composer_height + m.list_row);
        }
    }
}
