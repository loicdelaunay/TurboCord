//! Emojis: adding several at once, renaming, deleting.

use crate::{
    bridge::follow,
    dialogs::form::Form,
    errors,
    i18n::{Translate, common, dialogs as d, manage as t},
    images,
    manage::{
        pictures::{self, Picture},
        widgets::{concerns, heading, hint},
    },
    overlay::{self, Confirm},
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, Snowflake, client::EmojiEdit};
use turbocord_model::Emoji;
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button},
    icons::Glyph,
    media::{Fit, Picture as Image},
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

pub struct Emojis {
    guild: Key,
    /// Pictures on their way, which must not leave all at once.
    waiting: Vec<Picture>,
    sending: bool,
    _follow: Subscription,
}

/// How many of each kind: official guilds grow with their boosts.
fn limit(official: bool, tier: u8) -> usize {
    match (official, tier) {
        (false, _) => 250,
        (_, 0) => 50,
        (_, 1) => 100,
        (_, 2) => 150,
        _ => 250,
    }
}

/// The name of a file, as an emoji can have it.
fn name_for(file: &str) -> String {
    let allowed = |c: char| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' };
    let name: String = file.trim().chars().map(allowed).take(32).collect();
    let name = name.trim_matches('_');
    if name.len() < 2 { format!("emoji_{name}").trim_end_matches('_').to_owned() } else { name.to_owned() }
}

impl Emojis {
    pub fn new(guild: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, move |_, batch, cx| {
            if concerns(batch, guild) {
                cx.notify();
            }
        });
        Self { guild, waiting: Vec::new(), sending: false, _follow: follow }
    }

    fn pick(&mut self, files: Option<Vec<std::path::PathBuf>>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let done = move |picture: Picture, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.waiting.push(picture);
                this.send(cx);
            });
        };
        match files {
            Some(files) => pictures::read(files, pictures::EMOJI, window, cx, done),
            None => pictures::pick(pictures::EMOJI, true, window, cx, done),
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.sending || self.waiting.is_empty() {
            return;
        }
        let picture = self.waiting.remove(0);
        let Some(data) = picture.data() else { return self.send(cx) };
        self.sending = true;
        cx.notify();
        let (core, guild, name) = (cx.core().clone(), self.guild, name_for(&picture.name));
        cx.spawn(async move |this, cx| {
            let result = core.create_emoji(guild, name, data).await;
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                if let Err(e) = result {
                    // The others would most likely be refused too.
                    this.waiting.clear();
                    let text = errors::describe(&e, cx.lang());
                    overlay::toast(text, cx);
                }
                this.send(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn tile(&self, emoji: &Emoji, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = *cx.ui().metrics();
        let (guild, id) = (self.guild, emoji.id?);
        let name: SharedString = emoji.name.clone().unwrap_or_default().into();
        let side = if m.list_row < 40.0 { 28.0 } else { 36.0 };
        let source = cx.core().read(|s| images::emoji(s, guild.instance, id, emoji.animated, side));
        let (old, gone) = (name.clone(), name.clone());
        Some(
            div()
                .id(("emoji", id.0))
                .group("emoji")
                .flex()
                .items_center()
                .w(px(230.0))
                .gap(px(m.gap))
                .p(px(m.gap * 0.75))
                .rounded(cx.ui().radius(12.0))
                .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
                .child(Image::square("picture", source, side).fit(Fit::Contain))
                .child(div().flex_1().min_w_0().truncate().type_scale(Type::Label).child(format!(":{name}:")))
                .child(
                    IconBtn::new(("rename", id.0), Glyph::Edit, cx.t(t::RENAME))
                        .size(m.icon_small + 10.0)
                        .icon_size(m.icon_small)
                        .on_click(move |_, window, cx| rename(guild, id, &old, window, cx)),
                )
                .child(
                    IconBtn::new(("delete", id.0), Glyph::Delete, cx.t(d::DELETE))
                        .size(m.icon_small + 10.0)
                        .icon_size(m.icon_small)
                        .tone(turbocord_ui::base::Tone::Danger)
                        .on_click(move |_, window, cx| delete(guild, id, &gone, window, cx)),
                )
                .into_any_element(),
        )
    }
}

fn rename(guild: Key, emoji: Snowflake, name: &str, window: &mut Window, cx: &mut App) {
    Form::new(cx.t(t::RENAME), cx.t(common::SAVE)).field(cx.t(t::EMOJI_NAME), name).open(
        window,
        cx,
        move |values, core| async move {
            let edit = EmojiEdit { name: values.into_iter().next(), ..Default::default() };
            core.edit_emoji(guild, emoji, edit).await.map(drop)
        },
    );
}

fn delete(guild: Key, emoji: Snowflake, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: d::delete_title(cx.lang(), format!(":{name}:")).into(),
        text: cx.t(t::DELETE_EMOJI_TEXT),
        action: cx.t(d::DELETE),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.delete_emoji(guild, emoji).await });
    });
}

impl Render for Emojis {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let (emojis, max) = cx.core().read(|s| {
            let official = s.instance(self.guild.instance).is_some_and(|i| i.config.endpoints.quirks.official);
            s.guild(self.guild)
                .map(|g| (g.info.emojis.clone(), limit(official, g.info.premium_tier)))
                .unwrap_or_default()
        });
        let left = self.waiting.len() + usize::from(self.sending);
        let label = if left > 0 { format!("{} ({left})", cx.t(t::UPLOAD_EMOJI)).into() } else { cx.t(t::UPLOAD_EMOJI) };
        let upload = button("upload", label, Emphasis::Filled, cx)
            .disabled(left > 0)
            .on_click(cx.listener(|this, _, window, cx| this.pick(None, window, cx)));
        let mut parts = Vec::new();
        for (animated, title) in [(false, t::STATIC_EMOJI), (true, t::ANIMATED_EMOJI)] {
            let kind: Vec<_> = emojis.iter().filter(|e| e.animated == animated).collect();
            if kind.is_empty() && (animated || !emojis.is_empty()) {
                continue;
            }
            parts.push(heading(t::emojis_used(lang, cx.t(title), kind.len(), max)).into_any_element());
            let tiles: Vec<_> = kind.into_iter().filter_map(|e| self.tile(e, cx)).collect();
            parts.push(div().flex().flex_wrap().gap(px(m.gap)).children(tiles).into_any_element());
        }
        let empty = emojis.is_empty().then(|| EmptyState::new(Glyph::Emoji, cx.t(t::NO_EMOJI)));
        div()
            .id("emojis")
            .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(tint(ColorRole::PRIMARY, 0.1)))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                this.pick(Some(files.paths().to_vec()), window, cx);
            }))
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.padding))
            .child(hint(cx.t(t::EMOJI_INTRO)))
            .child(div().flex().child(upload))
            .children(parts)
            .children(empty)
    }
}

#[cfg(test)]
mod tests {
    use super::name_for;

    #[test]
    fn files_give_valid_names() {
        for (file, name) in [
            ("party parrot", "party_parrot"),
            ("été-2024", "t__2024"),
            ("a", "emoji_a"),
            ("…", "emoji"),
            ("this_is_a_very_long_name_that_goes_on", "this_is_a_very_long_name_that_go"),
        ] {
            assert_eq!(name_for(file), name, "{file}");
            assert!((2..=32).contains(&name_for(file).len()));
        }
    }
}
