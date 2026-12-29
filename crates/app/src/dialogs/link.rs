use crate::{
    i18n::{Translate, dialogs as t},
    overlay::{self, Confirm},
};
use gpui_kit::{App, SharedString, Window};

/// Opens a link, asking first when its text did not show where it goes.
pub fn open(url: SharedString, masked: bool, window: &mut Window, cx: &mut App) {
    if !masked {
        turbocord_ui::open_link(&url, cx);
        return;
    }
    let question = Confirm {
        title: cx.t(t::LINK_TITLE),
        text: t::link_text(cx.lang(), &url).into(),
        action: cx.t(t::OPEN),
        danger: false,
    };
    overlay::confirm(question, window, cx, move |_, cx| _ = turbocord_ui::open_link(&url, cx));
}
