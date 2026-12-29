use crate::{
    i18n::{Translate, preferences as t},
    overlay, settings,
};
use gpui_kit::{prelude::*, *};
use turbocord_ui::overlay::{dialog, dialog_body};

/// The list of shortcuts, over whatever is on screen.
pub fn open(window: &mut Window, cx: &mut App) {
    overlay::dialog(cx.new(|_| Shortcuts), window, cx);
}

struct Shortcuts;

impl Render for Shortcuts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        dialog("shortcuts", cx.t(t::SHORTCUTS), |window, cx| _ = overlay::close(window, cx))
            .width(560.0)
            .close_button(cx.t(crate::i18n::media::CLOSE))
            .content(dialog_body().pb(px(16.0)).child(settings::shortcuts(cx)))
    }
}
