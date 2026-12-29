use crate::{
    i18n::{Translate, common},
    overlay,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::Key;
use turbocord_ui::{
    controls::{Emphasis, button},
    overlay::dialog,
};

/// The whole topic of a channel, which the header cuts.
pub fn open(channel: Key, topic: SharedString, window: &mut Window, cx: &mut App) {
    let name = cx.core().read(|s| s.channel_name(channel));
    overlay::dialog(cx.new(|_| Topic { name: name.into(), topic }), window, cx);
}

struct Topic {
    name: SharedString,
    topic: SharedString,
}

impl Render for Topic {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        dialog("topic", self.name.clone(), |window, cx| _ = overlay::close(window, cx))
            .supporting_text(self.topic.clone())
            .action(
                button("ok", cx.t(common::OK), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
    }
}
