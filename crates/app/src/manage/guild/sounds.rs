//! The sounds of the soundboard: adding one, changing it, deleting it.

use super::{is_official, permissions};
use crate::{
    bridge::follow,
    errors,
    files::choose,
    i18n::{Translate, common, dialogs as d, features, live as l, manage as t},
    images,
    manage::widgets::{concerns, field_gap, heading, hint},
    overlay::{self, Confirm},
    popups,
    shared::{AppExt, act, act_then},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};
use turbocord_core::{
    Key, Snowflake,
    audio::{Clip, Track},
    client::{SoundData, SoundEdit},
};
use turbocord_model::{Permissions, SoundboardSound, User};
use turbocord_ui::{
    Label, UiExt,
    base::{IconBtn, Tone, emoji_glyph},
    controls::{Emphasis, ThinSlider, button, text_field},
    icons::{Glyph, icon},
    media::{Fit, Picture as Image},
    overlay::{dialog, dialog_body},
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
    wave::Wave,
};

/// What Discord takes.
const LONGEST: Duration = Duration::from_millis(5200);

pub struct Sounds {
    guild: Key,
    /// Who added each one, which events do not tell.
    authors: HashMap<Snowflake, User>,
    _follow: Subscription,
}

/// How many there can be: more with boosts.
fn limit(tier: u8, more: bool) -> usize {
    match tier {
        _ if more => 96,
        0 => 8,
        1 => 24,
        2 => 36,
        _ => 48,
    }
}

impl Sounds {
    pub fn new(guild: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, move |_, batch, cx| {
            if concerns(batch, guild) {
                cx.notify();
            }
        });
        cx.core().load_sounds(guild.instance);
        let core = cx.core().clone();
        cx.spawn(async move |this, cx| {
            // Without an answer, only the names of who added them are missing.
            let Ok(sounds) = core.guild_sounds(guild).await else { return };
            let authors = sounds.into_iter().filter_map(|sound| Some((sound.sound_id, sound.user?)));
            let authors = authors.collect();
            let _ = this.update(cx, |this, cx| {
                this.authors = authors;
                cx.notify();
            });
        })
        .detach();
        Self { guild, authors: HashMap::new(), _follow: follow }
    }

    fn add(&self, file: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let (guild, chosen) = (self.guild, file.is_none().then(|| choose(false, cx)));
        cx.spawn_in(window, async move |_, cx| {
            let file = match (file, chosen) {
                (Some(file), _) => file,
                (None, Some(chosen)) => match chosen.await {
                    Some(file) => file,
                    None => return,
                },
                (None, None) => return,
            };
            let read = cx.background_spawn(async move { New::read(&file) }).await;
            let _ = cx.update(|window, cx| match read {
                Ok(new) => Editor::open(guild, Sound::New(new), window, cx),
                Err(why) => overlay::toast(cx.t(why), cx),
            });
        })
        .detach();
    }

    fn tile(&self, sound: &SoundboardSound, manages: bool, cx: &Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let (guild, id) = (self.guild, sound.sound_id);
        let author = self.authors.get(&id);
        let me = cx.core().read(|s| s.instance(guild.instance).map(|i| i.me.id));
        let ours = manages || author.is_some_and(|author| Some(author.id) == me);
        let author = author.map(|author| {
            let name = cx.core().read(|s| s.display_name(guild, author).to_owned());
            div()
                .truncate()
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(l::added_by(cx.lang(), name))
        });
        let side = m.icon_small + 10.0;
        let small =
            |id: &'static str, glyph, label| IconBtn::new(id, glyph, cx.t(label)).size(side).icon_size(m.icon_small);
        let listen = small("listen", Glyph::Play, l::PREVIEW).on_click(move |_, _, cx| {
            act_then(cx, |core| async move { core.preview_sound(guild.with(id)).await }, |_, _| ());
        });
        let (edited, name) = (sound.clone(), sound.name.clone());
        let change = ours.then(|| {
            [
                small("edit", Glyph::Edit, l::EDIT_SOUND).on_click(move |_, window, cx| {
                    Editor::open(guild, Sound::Known(Box::new(edited.clone())), window, cx);
                }),
                small("delete", Glyph::Delete, d::DELETE)
                    .tone(Tone::Danger)
                    .on_click(move |_, window, cx| delete(guild, id, &name, window, cx)),
            ]
        });
        div()
            .id(("sound", id.0))
            .flex()
            .items_center()
            .w(px(290.0))
            .gap(px(m.gap))
            .p(px(m.gap * 0.75))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
            .child(mark(guild, sound.emoji_id, sound.emoji_name.as_deref(), 26.0, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().type_scale(Type::Label).child(sound.name.clone()))
                    .children(author),
            )
            .child(listen)
            .children(change.into_iter().flatten())
            .into_any_element()
    }
}

/// What stands for a sound.
fn mark(guild: Key, id: Option<Snowflake>, name: Option<&str>, side: f32, cx: &App) -> AnyElement {
    match (id, name) {
        (Some(id), _) => {
            let source = cx.core().read(|s| images::emoji(s, guild.instance, id, false, side));
            Image::square("emoji", source, side).fit(Fit::Contain).into_any_element()
        }
        (None, Some(emoji)) if !emoji.is_empty() => emoji_glyph(emoji.to_owned(), side, cx).into_any_element(),
        _ => icon(Glyph::Audio, px(side * 0.8)).into_any_element(),
    }
}

fn delete(guild: Key, sound: Snowflake, name: &str, window: &mut Window, cx: &mut App) {
    let question = Confirm {
        title: d::delete_title(cx.lang(), name).into(),
        text: cx.t(l::DELETE_SOUND_TEXT),
        action: cx.t(d::DELETE),
        danger: true,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        act(cx, |core| async move { core.delete_sound(guild, sound).await });
    });
}

impl Render for Sounds {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let guild = self.guild;
        let (sounds, most) = cx.core().read(|s| {
            let known = s.guild(guild).map(|g| {
                let more = g.info.features.iter().any(|f| f == "MORE_SOUNDBOARD");
                (g.info.soundboard_sounds.clone(), limit(g.info.premium_tier, more))
            });
            known.unwrap_or_default()
        });
        let allowed = permissions(guild, cx);
        let add = allowed.contains(Permissions::CREATE_EXPRESSIONS).then(|| {
            button("add", cx.t(l::ADD_SOUND), Emphasis::Filled, cx)
                .disabled(sounds.len() >= most)
                .on_click(cx.listener(|this, _, window, cx| this.add(None, window, cx)))
        });
        let manages = allowed.contains(Permissions::MANAGE_EXPRESSIONS);
        let tiles: Vec<_> = sounds.iter().map(|sound| self.tile(sound, manages, cx)).collect();
        let empty = sounds.is_empty().then(|| EmptyState::new(Glyph::Soundboard, cx.t(l::NO_SOUNDS)));
        div()
            .id("sounds")
            .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(tint(ColorRole::PRIMARY, 0.1)))
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                this.add(files.paths().first().cloned(), window, cx);
            }))
            .flex()
            .flex_col()
            .w_full()
            .gap(field_gap(cx))
            .child(hint(cx.t(l::SOUNDS_INTRO)))
            .child(div().flex().children(add.map(|add| div().debug_selector(|| "add-sound".into()).child(add))))
            .child(heading(l::sounds_used(cx.lang(), sounds.len(), most)))
            .child(div().flex().flex_wrap().gap(px(m.gap)).children(tiles))
            .children(empty)
    }
}

/// Whether the server of a guild has a soundboard to manage.
pub fn applies(guild: Key, cx: &App) -> bool {
    is_official(guild, cx) || cx.core().read(|s| s.instance(guild.instance).is_some_and(|i| i.has_soundboard()))
}

/// A file that was chosen, read and found good.
struct New {
    name: String,
    data: SoundData,
    clip: Arc<Clip>,
    shape: Vec<u8>,
}

impl New {
    fn read(file: &std::path::Path) -> Result<Self, crate::i18n::Text> {
        let size = std::fs::metadata(file).map_err(|_| l::NOT_A_SOUND)?.len();
        if size > SoundData::MAX_SIZE as u64 {
            return Err(l::SOUND_TOO_LARGE);
        }
        let bytes = std::fs::read(file).map_err(|_| l::NOT_A_SOUND)?;
        let data = SoundData::new(&bytes).map_err(|_| l::NOT_A_SOUND)?;
        // A little more than what is accepted, to know that it is too long.
        let clip = Clip::read(&bytes, LONGEST * 2).map_err(|_| l::NOT_A_SOUND)?;
        if clip.duration() > LONGEST + Duration::from_millis(50) {
            return Err(l::SOUND_TOO_LONG);
        }
        let name = file.file_stem().map(|n| n.to_string_lossy().trim().chars().take(32).collect()).unwrap_or_default();
        Ok(Self { name, data, shape: clip.shape(64), clip })
    }
}

enum Sound {
    New(New),
    Known(Box<SoundboardSound>),
}

/// The name, the emoji and the volume of a sound, new or not.
struct Editor {
    guild: Key,
    sound: Sound,
    name: Entity<InputState>,
    emoji: (Option<Snowflake>, Option<String>),
    volume: f32,
    error: Option<SharedString>,
    busy: bool,
    _typed: Subscription,
}

impl Editor {
    fn open(guild: Key, sound: Sound, window: &mut Window, cx: &mut App) {
        let view = cx.new(|cx| Self::new(guild, sound, window, cx));
        overlay::dialog(view.clone(), window, cx);
        overlay::focus_field(&view.read(cx).name, window);
    }

    fn new(guild: Key, sound: Sound, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (name, emoji, volume) = match &sound {
            Sound::New(new) => (new.name.clone(), (None, None), 1.0),
            Sound::Known(s) => (s.name.clone(), (s.emoji_id, s.emoji_name.clone()), s.volume.clamp(0.0, 1.0)),
        };
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let typed = cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => this.save(window, cx),
            _ => cx.notify(),
        });
        Self { guild, sound, name, emoji, volume, error: None, busy: false, _typed: typed }
    }

    fn is_ready(&self, cx: &App) -> bool {
        !self.busy && (2..=32).contains(&self.name.read(cx).value().trim().chars().count())
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        let (core, guild) = (cx.core().clone(), self.guild);
        let edit = SoundEdit {
            name: Some(self.name.read(cx).value().trim().to_owned()),
            volume: Some((self.volume * 100.0).round() / 100.0),
            emoji_id: Some(self.emoji.0),
            emoji_name: Some(self.emoji.1.clone()),
        };
        let work = match &self.sound {
            Sound::New(new) => {
                let data = new.data.clone();
                cx.background_spawn(async move { core.create_sound(guild, data, edit).await.map(drop) })
            }
            Sound::Known(sound) => {
                let id = sound.sound_id;
                cx.background_spawn(async move { core.edit_sound(guild, id, edit).await.map(drop) })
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

    fn listen(&self, cx: &mut App) {
        match &self.sound {
            Sound::New(new) => cx.core().listen(Some(Track::new(new.clip.clone()))),
            Sound::Known(sound) => {
                let key = self.guild.with(sound.sound_id);
                act_then(cx, |core| async move { core.preview_sound(key).await }, |_, _| ());
            }
        }
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let (title, action, shape) = match &self.sound {
            Sound::New(new) => (l::ADD_SOUND, t::ADD, Some(new.shape.clone())),
            Sound::Known(_) => (l::EDIT_SOUND, common::SAVE, None),
        };
        let listen = IconBtn::new("listen", Glyph::Play, cx.t(l::PREVIEW))
            .tone(Tone::Filled)
            .on_click(cx.listener(|this, _, _, cx| this.listen(cx)));
        let sound = div().flex().w_full().items_center().gap(px(m.gap * 1.5)).child(listen);
        let sound = sound.children(shape.map(|shape| Wave::new("shape", cx.t(title), shape, 40.0)));
        let emoji = div()
            .flex()
            .items_center()
            .gap(px(m.gap * 1.5))
            .child(div().flex_1().type_scale(Type::Label).child(cx.t(l::SOUND_EMOJI)))
            .child(mark(self.guild, self.emoji.0, self.emoji.1.as_deref(), 28.0, cx))
            .child(button("choose", cx.t(l::CHOOSE_EMOJI), Emphasis::Tonal, cx).on_click(cx.listener(
                |_, e: &ClickEvent, window, cx| {
                    let this = cx.weak_entity();
                    popups::emoji::pick_standard(e.position(), window, cx, move |emoji, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.emoji = (None, Some(emoji));
                            cx.notify();
                        });
                    });
                },
            )));
        let this = cx.weak_entity();
        let percent = features::percent(lang, (self.volume * 100.0).round());
        let volume = div()
            .flex()
            .items_center()
            .gap(px(m.gap * 1.5))
            .child(div().type_scale(Type::Label).child(cx.t(l::SOUND_VOLUME)))
            .child(ThinSlider::new("volume", cx.t(l::SOUND_VOLUME), self.volume, percent.clone()).on_change(
                move |to, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.volume = to;
                        cx.notify();
                    });
                },
            ))
            .child(div().flex_none().w(px(48.0)).type_scale(Type::Small).child(percent));
        let name = self.name.read(cx).value();
        let long = name.trim().chars().count() > 32;
        let error = self.error.clone().or_else(|| long.then(|| cx.t(l::BAD_NAME)));
        let error = error.map(|e| div().type_scale(Type::Small).text_color(color(ColorRole::ERROR)).child(e));
        let ready = self.is_ready(cx);
        dialog("sound", cx.t(title), |window, cx| _ = overlay::close(window, cx))
            .content(
                dialog_body()
                    .gap(field_gap(cx))
                    .child(sound)
                    .child(text_field("name", &self.name, cx.t(l::SOUND_NAME), cx).max_length(32))
                    .child(emoji)
                    .child(volume)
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
    use super::{New, l, limit};
    use crate::i18n::Text;

    #[test]
    fn only_short_sounds_are_taken() {
        let dir = tempfile::tempdir().unwrap();
        let read = |name: &str, content: &[u8]| -> Result<New, Text> {
            let path = dir.path().join(name);
            std::fs::write(&path, content).unwrap();
            New::read(&path)
        };
        let tone = include_bytes!("../../../../audio/tests/data/tone.mp3");
        let new = read("  A tone .mp3", tone).unwrap();
        // Of one second, in parts of a fiftieth: fewer than what there is room for.
        assert_eq!((new.name.as_str(), new.shape.len()), ("A tone", 50));
        assert_eq!(read("a.mp3", b"ID3").err(), Some(l::NOT_A_SOUND));
        assert_eq!(read("a.wav", b"RIFF").err(), Some(l::NOT_A_SOUND));
        assert_eq!(read("large.mp3", &vec![0; 600 << 10]).err(), Some(l::SOUND_TOO_LARGE));
        assert_eq!(New::read(&dir.path().join("none")).err(), Some(l::NOT_A_SOUND));
    }

    #[test]
    fn boosts_give_more_room() {
        assert_eq!([0, 1, 2, 3].map(|tier| limit(tier, false)), [8, 24, 36, 48]);
        assert_eq!(limit(0, true), 96);
    }
}
