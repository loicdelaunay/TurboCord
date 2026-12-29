use crate::{
    chat::Composer,
    i18n::{Translate, common, compose as t},
    overlay,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::Key;
use turbocord_ui::{
    Label, UiExt,
    controls::{Emphasis, button, switch, text_field},
    overlay::{dialog, dialog_body},
};

/// The field a file is in, the channel it goes to, and its place among the others.
type Place = (WeakEntity<Composer>, Key, usize);

/// The name, the description and the spoiler mark of a file about to be sent.
pub fn open(place: Place, file: (String, Option<String>, bool), window: &mut Window, cx: &mut App) {
    let (name, description, spoiler) = file;
    let view = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let description = cx.new(|cx| InputState::new(window, cx).default_value(description.unwrap_or_default()));
        let enter = [&name, &description].map(|field| {
            cx.subscribe_in(field, window, |this: &mut Attachment, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.save(window, cx);
                }
            })
        });
        Attachment { place, name, description, spoiler, _enter: enter }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).description, window);
}

struct Attachment {
    place: Place,
    name: Entity<InputState>,
    description: Entity<InputState>,
    spoiler: bool,
    _enter: [Subscription; 2],
}

impl Attachment {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ((field, channel, index), spoiler) = (self.place.clone(), self.spoiler);
        let name = self.name.read(cx).value();
        let description = self.description.read(cx).value().trim().to_owned();
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            _ = field.update(cx, |c, cx| {
                c.change_file(
                    channel,
                    index,
                    |file| {
                        file.rename(&name, spoiler);
                        file.upload.description = Some(description).filter(|d| !d.is_empty());
                    },
                    cx,
                );
            });
        });
    }
}

impl Render for Attachment {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let spoiler = switch("spoiler", cx.t(t::FILE_SPOILER), self.spoiler, move |on, _, cx| {
            let on = *on;
            let _ = this.update(cx, |this, cx| {
                this.spoiler = on;
                cx.notify();
            });
        });
        dialog("attachment", cx.t(t::FILE_TITLE), |window, cx| _ = overlay::close(window, cx))
            .width(480.0)
            .content(
                dialog_body()
                    .child(text_field("name", &self.name, cx.t(t::FILE_NAME), cx))
                    // The longest description servers take.
                    .child(text_field("description", &self.description, cx.t(t::FILE_DESCRIPTION), cx).max_length(1024))
                    .child(div().flex().items_center().justify_between().child(cx.t(t::FILE_SPOILER)).child(spoiler)),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("save", cx.t(common::SAVE), Emphasis::Filled, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}
