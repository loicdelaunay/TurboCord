//! One tag of a forum: its name, its emoji, who may use it.

use crate::{
    i18n::{Translate, common, manage as t},
    images, overlay, popups,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::rc::Rc;
use turbocord_core::{Key, Snowflake};
use turbocord_model::ForumTag;
use turbocord_ui::{
    Label, UiExt,
    base::{IconBtn, emoji_glyph},
    controls::{Emphasis, button, switch, text_field},
    icons::Glyph,
    media::{Fit, Picture},
    overlay::{dialog, dialog_body},
    page::SettingRow,
};

/// An emoji as channels keep them: a number for a custom one, itself otherwise.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Emoji {
    pub id: Option<Snowflake>,
    pub name: Option<String>,
}

impl Emoji {
    pub fn is_none(&self) -> bool {
        self.id.is_none() && self.name.is_none()
    }

    /// From what the picker writes: the emoji, or `<:name:number>`.
    pub fn read(text: &str) -> Self {
        let inside = text.strip_prefix('<').and_then(|t| t.strip_suffix('>'));
        let id = inside.and_then(|t| t.rsplit(':').next()?.parse().ok());
        match id {
            Some(id) => Self { id: Some(id), name: None },
            None => Self { id: None, name: Some(text.to_owned()) },
        }
    }

    pub fn draw(&self, channel: Key, side: f32, cx: &App) -> Option<AnyElement> {
        if let Some(id) = self.id {
            let source = cx.core().read(|s| images::emoji(s, channel.instance, id, false, side));
            return Some(Picture::square("emoji", source, side).fit(Fit::Contain).into_any_element());
        }
        self.name.clone().map(|name| emoji_glyph(name, side, cx).into_any_element())
    }
}

type Done = Rc<dyn Fn(ForumTag, &mut Window, &mut App)>;

struct TagEditor {
    channel: Key,
    tag: ForumTag,
    name: Entity<InputState>,
    emoji: Emoji,
    done: Done,
    _typed: Subscription,
}

pub fn edit(
    channel: Key,
    tag: ForumTag,
    window: &mut Window,
    cx: &mut App,
    done: impl Fn(ForumTag, &mut Window, &mut App) + 'static,
) {
    let view = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(tag.name.clone()));
        let typed =
            cx.subscribe_in(&name, window, |this: &mut TagEditor, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.finish(window, cx),
                _ => cx.notify(),
            });
        let emoji = Emoji { id: tag.emoji_id.filter(|id| id.0 != 0), name: tag.emoji_name.clone() };
        TagEditor { channel, tag, name, emoji, done: Rc::new(done), _typed: typed }
    });
    overlay::dialog(view.clone(), window, cx);
    overlay::focus_field(&view.read(cx).name, window);
}

impl TagEditor {
    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let tag = ForumTag { name, emoji_id: self.emoji.id, emoji_name: self.emoji.name.clone(), ..self.tag.clone() };
        let done = self.done.clone();
        window.defer(cx, move |window, cx| {
            overlay::close(window, cx);
            done(tag, window, cx);
        });
    }
}

impl Render for TagEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let ready = !self.name.read(cx).value().trim().is_empty();
        let channel = self.channel;
        let choose = button("choose", cx.t(t::CHOOSE_EMOJI), Emphasis::Tonal, cx).on_click(cx.listener(
            move |_, e: &ClickEvent, window, cx| {
                let this = cx.weak_entity();
                popups::emoji::pick(channel, e.position(), window, cx, move |emoji, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.emoji = Emoji::read(&emoji);
                        cx.notify();
                    });
                });
            },
        ));
        let emoji = div()
            .flex()
            .items_center()
            .gap(px(m.gap))
            .children(self.emoji.draw(channel, 26.0, cx))
            .when(!self.emoji.is_none(), |d| {
                d.child(IconBtn::new("clear", Glyph::Close, cx.t(t::REMOVE)).on_click(cx.listener(|this, _, _, cx| {
                    this.emoji = Emoji::default();
                    cx.notify();
                })))
            })
            .child(choose);
        let moderated = switch(
            "moderated",
            cx.t(t::TAG_MODERATED),
            self.tag.moderated,
            cx.listener(|this, on: &bool, _, cx| {
                this.tag.moderated = *on;
                cx.notify();
            }),
        );
        let title = if self.tag.name.is_empty() { t::ADD_TAG } else { t::EDIT_TAG };
        dialog("tag", cx.t(title), |window, cx| _ = overlay::close(window, cx))
            .content(
                dialog_body()
                    .child(text_field("name", &self.name, cx.t(t::TAG_NAME), cx).max_length(20))
                    .child(SettingRow::new(cx.t(t::TAG_EMOJI)).control(emoji))
                    .child(SettingRow::new(cx.t(t::TAG_MODERATED)).control(moderated)),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("ok", cx.t(common::OK), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.finish(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::Emoji;
    use turbocord_core::Snowflake;

    #[test]
    fn emoji_of_the_picker() {
        assert_eq!(Emoji::read("🎉"), Emoji { id: None, name: Some("🎉".into()) });
        assert_eq!(Emoji::read("<a:party:42>"), Emoji { id: Some(Snowflake(42)), name: None });
    }
}
