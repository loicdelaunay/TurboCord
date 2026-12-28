//! Stickers: adding one, changing its name and its emoji, deleting it.

use crate::{
    bridge::follow,
    errors,
    i18n::{Translate, common, dialogs as d, manage as t},
    images,
    manage::{
        pictures::{self, Picture},
        widgets::{concerns, field_gap, heading, hint},
    },
    overlay::{self, Confirm},
    popups,
    shared::{AppExt, act},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Key, Snowflake, client::StickerEdit};
use turbocord_model::Sticker;
use turbocord_ui::{
    Label, UiExt,
    base::{IconBtn, emoji_glyph},
    controls::{Emphasis, button, text_field},
    icons::Glyph,
    media::{Fit, Picture as Image, Source},
    overlay::{dialog, dialog_body},
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub struct Stickers {
    guild: Key,
    _follow: Subscription,
}

fn limit(official: bool, tier: u8) -> usize {
    match (official, tier) {
        (true, 0) => 5,
        (true, 1) => 15,
        (true, 2) => 30,
        _ => 60,
    }
}

impl Stickers {
    pub fn new(guild: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, move |_, batch, cx| {
            if concerns(batch, guild) {
                cx.notify();
            }
        });
        Self { guild, _follow: follow }
    }

    fn pick(&self, files: Option<Vec<std::path::PathBuf>>, window: &mut Window, cx: &mut App) {
        let guild = self.guild;
        let done = move |picture: Picture, window: &mut Window, cx: &mut App| {
            Editor::open(guild, New::File(picture), window, cx)
        };
        match files {
            Some(files) => {
                pictures::read(files.into_iter().take(1).collect(), pictures::STICKER, window, cx, done);
            }
            None => pictures::pick(pictures::STICKER, false, window, cx, done),
        }
    }
}

fn delete(guild: Key, sticker: Snowflake, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: d::delete_title(cx.lang(), name).into(),
        text: cx.t(t::DELETE_STICKER_TEXT),
        action: cx.t(d::DELETE),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.delete_sticker(guild, sticker).await });
    });
}

impl Render for Stickers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let guild = self.guild;
        let (stickers, max) = cx.core().read(|s| {
            let official = s.instance(guild.instance).is_some_and(|i| i.config.endpoints.quirks.official);
            s.guild(guild).map(|g| (g.info.stickers.clone(), limit(official, g.info.premium_tier))).unwrap_or_default()
        });
        const SIDE: f32 = 112.0;
        let tiles = stickers.iter().map(|sticker| {
            let source = cx.core().read(|s| images::sticker(s.instance(guild.instance)?, sticker));
            let (id, name) = (sticker.id, SharedString::from(sticker.name.clone()));
            let (edited, gone) = (sticker.clone(), name.clone());
            div()
                .id(("sticker", id.0))
                .flex()
                .flex_col()
                .items_center()
                .w(px(SIDE + 40.0))
                .gap(px(4.0))
                .p(px(m.gap))
                .rounded(cx.ui().radius(16.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
                .child(
                    div().size(px(SIDE)).children(source.map(|s| Image::square("picture", s, SIDE).fit(Fit::Contain))),
                )
                .child(div().max_w_full().truncate().type_scale(Type::Label).child(name))
                .child(
                    div()
                        .flex()
                        .child(
                            IconBtn::new(("edit", id.0), Glyph::Edit, cx.t(t::EDIT_STICKER)).on_click(
                                move |_, window, cx| Editor::open(guild, New::Known(edited.clone()), window, cx),
                            ),
                        )
                        .child(
                            IconBtn::new(("delete", id.0), Glyph::Delete, cx.t(d::DELETE))
                                .tone(turbocord_ui::base::Tone::Danger)
                                .on_click(move |_, window, cx| delete(guild, id, &gone, window, cx)),
                        ),
                )
        });
        let tiles: Vec<_> = tiles.collect();
        let count = heading(t::emojis_used(cx.lang(), cx.t(t::STICKERS), stickers.len(), max));
        let upload = button("upload", cx.t(t::UPLOAD_STICKER), Emphasis::Filled, cx)
            .disabled(stickers.len() >= max)
            .on_click(cx.listener(|this, _, window, cx| this.pick(None, window, cx)));
        let empty = stickers.is_empty().then(|| EmptyState::new(Glyph::Sticker, cx.t(t::NO_STICKER)));
        div()
            .id("stickers")
            .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(tint(ColorRole::PRIMARY, 0.1)))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                this.pick(Some(files.paths().to_vec()), window, cx);
            }))
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            .child(hint(cx.t(t::STICKER_INTRO)))
            .child(div().flex().child(upload))
            .child(count)
            .child(div().flex().flex_wrap().gap(px(m.gap)).children(tiles))
            .children(empty)
    }
}

enum New {
    File(Picture),
    Known(Sticker),
}

/// The name, the emoji and the description of a sticker, new or not.
struct Editor {
    guild: Key,
    sticker: New,
    name: Entity<InputState>,
    description: Entity<InputState>,
    emoji: Option<String>,
    error: Option<SharedString>,
    busy: bool,
    _typed: Vec<Subscription>,
}

impl Editor {
    fn open(guild: Key, sticker: New, window: &mut Window, cx: &mut App) {
        let view = cx.new(|cx| Self::new(guild, sticker, window, cx));
        overlay::dialog(view.clone(), window, cx);
        overlay::focus_field(&view.read(cx).name, window);
    }

    fn new(guild: Key, sticker: New, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (name, description, emoji) = match &sticker {
            New::File(picture) => (picture.name.chars().take(30).collect(), String::new(), None),
            New::Known(s) => {
                (s.name.clone(), s.description.clone().unwrap_or_default(), s.tags.clone().filter(|t| !t.is_ascii()))
            }
        };
        let mut field =
            |value: String, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).default_value(value));
        let (name, description) = (field(name, cx), field(description, cx));
        let typed = [&name, &description].map(|f| {
            cx.subscribe_in(f, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.save(window, cx),
                _ => cx.notify(),
            })
        });
        Self { guild, sticker, name, description, emoji, error: None, busy: false, _typed: typed.into() }
    }

    fn is_ready(&self, cx: &App) -> bool {
        !self.busy && self.emoji.is_some() && self.name.read(cx).value().trim().chars().count() >= 2
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tags) = self.emoji.clone().filter(|_| self.is_ready(cx)) else { return };
        let name = self.name.read(cx).value().trim().to_owned();
        let description = self.description.read(cx).value().trim().to_owned();
        let (core, guild) = (cx.core().clone(), self.guild);
        let work = match &self.sticker {
            New::File(picture) => {
                let Some(file) = picture.upload() else { return };
                cx.background_spawn(
                    async move { core.create_sticker(guild, name, description, tags, file).await.map(drop) },
                )
            }
            New::Known(sticker) => {
                let id = sticker.id;
                let edit = StickerEdit { name: Some(name), description: Some(description), tags: Some(tags) };
                cx.background_spawn(async move { core.edit_sticker(guild, id, edit).await.map(drop) })
            }
        };
        self.busy = true;
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(()) => window.defer(cx, |window, cx| _ = overlay::close(window, cx)),
                    Err(e) => this.error = Some(errors::describe(&e, cx.lang())),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let preview: Option<Source> = match &self.sticker {
            New::File(picture) => Some(picture.preview.clone()),
            New::Known(sticker) => cx.core().read(|s| images::sticker(s.instance(self.guild.instance)?, sticker)),
        };
        let (title, action) = match &self.sticker {
            New::File(_) => (t::UPLOAD_STICKER, t::ADD),
            New::Known(_) => (t::EDIT_STICKER, common::SAVE),
        };
        let emoji = div()
            .flex()
            .items_center()
            .gap(px(m.gap * 1.5))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_scale(Type::Label).child(cx.t(t::STICKER_EMOJI)))
                    .child(hint(cx.t(t::STICKER_EMOJI_D)).type_scale(Type::Small)),
            )
            .children(self.emoji.clone().map(|e| emoji_glyph(e, 28.0, cx)))
            .child(button("choose", cx.t(t::CHOOSE_EMOJI), Emphasis::Tonal, cx).on_click(cx.listener(
                |_, e: &ClickEvent, window, cx| {
                    let this = cx.weak_entity();
                    popups::emoji::pick_standard(e.position(), window, cx, move |emoji, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.emoji = Some(emoji);
                            cx.notify();
                        });
                    });
                },
            )));
        let error =
            self.error.clone().map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
        let ready = self.is_ready(cx);
        dialog("sticker", cx.t(title), |window, cx| _ = overlay::close(window, cx))
            .content(
                dialog_body()
                    .gap(field_gap(cx))
                    .children(preview.map(|p| {
                        div().flex().justify_center().child(Image::square("preview", p, 140.0).fit(Fit::Contain))
                    }))
                    .child(text_field("name", &self.name, cx.t(t::STICKER_NAME), cx).max_length(30))
                    .child(emoji)
                    .child(
                        text_field("description", &self.description, cx.t(t::STICKER_DESCRIPTION), cx).max_length(100),
                    )
                    .children(error),
            )
            .action(
                button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .action(
                button("save", cx.t(action), Emphasis::Filled, cx)
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::*;
    use crate::testing;
    use core::prelude::v1::test;
    use turbocord_core::{InstanceId, Snowflake};

    #[gpui_kit::test]
    fn enter_saves_from_any_field(cx: &mut TestAppContext) {
        let cx = testing::window(cx);
        let guild = Key::new(InstanceId(1), Snowflake(2));
        for description in [false, true] {
            let sticker = Sticker { name: "cat".into(), tags: Some("🐱".into()), ..Default::default() };
            let editor = cx.update(|window, cx| cx.new(|cx| Editor::new(guild, New::Known(sticker), window, cx)));
            cx.update(|window, cx| {
                overlay::dialog(editor.clone(), window, cx);
                let editor = editor.read(cx);
                overlay::focus_field(if description { &editor.description } else { &editor.name }, window);
            });
            testing::frames(cx);
            cx.simulate_keystrokes("enter");
            // Nobody answers for this account: having asked is enough.
            let asked = editor.read_with(cx, |e, _| e.busy || e.error.is_some());
            assert!(asked, "from the description: {description}");
        }
    }
}
