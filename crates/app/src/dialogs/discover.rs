use crate::{
    i18n::{Translate, dialogs as t},
    overlay::{self, Confirm},
};
use gpui_kit::{App, Window};

/// There is no directory to show here: it belongs to Discord's site.
pub fn open(window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: cx.t(t::DISCOVER_TITLE),
        text: cx.t(t::DISCOVER_TEXT),
        action: cx.t(t::DISCOVER_OPEN),
        danger: false,
    };
    overlay::confirm(question, window, cx, |_, cx| _ = turbocord_ui::open_link("https://discord.com/servers", cx));
}
