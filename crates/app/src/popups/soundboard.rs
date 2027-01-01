//! The soundboard: the sounds of this server, of the others and of everybody, to play in our call.

use crate::{
    bridge::follow,
    i18n::{Lang, Text, Translate, features, live as t},
    images, overlay,
    shared::{AppExt, act, act_then},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::{rc::Rc, sync::Arc, time::Duration};
use turbocord_core::{
    Change, Key, State,
    audio::Track,
    state::{Locked, NoSoundboard},
};
use turbocord_model::SoundboardSound;
use turbocord_ui::{
    UiExt,
    base::{focus_ring, tip},
    controls::{SearchBox, ThinSlider},
    icons::{Glyph, icon},
    media::{Fit, Picture, Source},
    page::EmptyState,
    picker::PickerFrame,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

const COLUMNS: usize = 3;
/// What is played next waits a moment: Discord refuses whoever goes too fast, and ears agree.
const PAUSE: Duration = Duration::from_millis(250);

/// Opens it above the button that was pressed, for the call going on.
pub fn open(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let Some(channel) = cx.core().read(|s| s.call.as_ref().map(|call| call.channel)) else { return };
    let view = cx.new(|cx| Soundboard::new(channel, window, cx));
    overlay::popup(view.clone(), at - point(px(0.0), px(28.0)), Anchor::BottomLeft, window, cx);
    view.update(cx, |view, cx| view.query.update(cx, |query, cx| query.focus(window, cx)));
}

#[derive(Clone, PartialEq)]
struct Tile {
    key: Key,
    name: SharedString,
    emoji: Mark,
    favourite: bool,
    locked: Option<Text>,
}

/// What stands for a sound.
#[derive(Clone, PartialEq)]
enum Mark {
    Unicode(SharedString),
    Picture(Source),
    None,
}

#[derive(Clone, PartialEq)]
enum Row {
    Title(SharedString),
    Tiles(Vec<Tile>),
}

struct Soundboard {
    channel: Key,
    query: Entity<InputState>,
    rows: Rc<Vec<Row>>,
    /// Why nothing can be played.
    refused: Option<Text>,
    scroll: UniformListScrollHandle,
    /// What we listen to alone.
    preview: Option<(Key, Option<Arc<Track>>)>,
    /// One was just played.
    resting: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

fn refusal(why: NoSoundboard) -> Text {
    match why {
        NoSoundboard::Absent => t::NO_SOUNDS,
        NoSoundboard::Forbidden => t::SOUNDS_FORBIDDEN,
        NoSoundboard::Silenced => t::SOUNDS_SILENCED,
        NoSoundboard::Deafened => t::SOUNDS_DEAFENED,
    }
}

fn locked(why: Locked) -> Text {
    match why {
        Locked::Unavailable | Locked::Role => t::SOUND_LOST,
        Locked::Nitro => t::SOUND_NITRO,
        Locked::Permission => t::SOUND_AWAY,
    }
}

fn mark(state: &State, sound: Key, known: &SoundboardSound, side: f32) -> Mark {
    match (known.emoji_id, &known.emoji_name) {
        (Some(id), _) => Mark::Picture(images::emoji(state, sound.instance, id, false, side)),
        (None, Some(emoji)) if !emoji.is_empty() => Mark::Unicode(emoji.clone().into()),
        _ => Mark::None,
    }
}

/// The favourites, those of this server, of the others by name, then those of everybody.
fn rows(state: &State, channel: Key, query: &str, side: f32, lang: Lang) -> Vec<Row> {
    let Some(instance) = state.instance(channel.instance) else { return Vec::new() };
    let wanted = query.trim().to_lowercase();
    let favourites = &state.saved.favourite_sounds;
    let tile = |sound: &SoundboardSound| {
        let key = channel.with(sound.sound_id);
        Tile {
            key,
            name: sound.name.clone().into(),
            emoji: mark(state, key, sound, side),
            favourite: favourites.contains(&key),
            locked: state.sound_locked(channel, sound).map(locked),
        }
    };
    let named = |sound: &&SoundboardSound| wanted.is_empty() || sound.name.to_lowercase().contains(&wanted);
    let here = state.guild_of(channel).map(|guild| guild.id);
    let mut guilds: Vec<_> = instance.guilds.values().filter(|g| !g.info.soundboard_sounds.is_empty()).collect();
    guilds.sort_by_cached_key(|g| (Some(g.info.id) != here, g.info.name.to_lowercase()));
    let mut sections = Vec::new();
    let liked = favourites.iter().rev().filter(|key| key.instance == channel.instance);
    let liked: Vec<_> = liked.filter_map(|key| state.sound(*key)).filter(named).map(tile).collect();
    sections.push((t::FAVOURITE_SOUNDS.get(lang).to_owned(), liked));
    for guild in guilds {
        sections.push((guild.info.name.clone(), guild.info.soundboard_sounds.iter().filter(named).map(tile).collect()));
    }
    let all = instance.sounds.iter().flatten().filter(named).map(tile).collect();
    sections.push((t::DEFAULT_SOUNDS.get(lang).to_owned(), all));
    let filled = sections.into_iter().filter(|(_, tiles)| !tiles.is_empty());
    filled
        .flat_map(|(title, tiles)| {
            let tiles = tiles.chunks(COLUMNS).map(|tiles| Row::Tiles(tiles.to_vec())).collect::<Vec<_>>();
            std::iter::once(Row::Title(title.into())).chain(tiles)
        })
        .collect()
}

impl Soundboard {
    fn new(channel: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t(t::SEARCH_SOUNDS);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let typed = cx.subscribe(&query, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                this.refresh(cx);
            }
        });
        let changes = follow(cx, move |this: &mut Self, batch, cx| {
            let mine = |c: &Change| match c {
                Change::Guild(guild) | Change::Channels(guild) => guild.instance == channel.instance,
                Change::Call | Change::Settings => true,
                _ => false,
            };
            if batch.any(mine) {
                this.refresh(cx);
            }
        });
        let mut this = Self {
            channel,
            query,
            rows: Rc::default(),
            refused: None,
            scroll: UniformListScrollHandle::new(),
            preview: None,
            resting: None,
            _subscriptions: [typed, changes],
        };
        cx.core().load_sounds(channel.instance);
        this.refresh(cx);
        this
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value();
        let (channel, lang, side) = (self.channel, cx.lang(), 22.0);
        let (rows, refused) =
            cx.core().read(|s| (rows(s, channel, &query, side, lang), s.soundboard_refused().map(refusal)));
        if *self.rows != rows || self.refused != refused {
            (self.rows, self.refused) = (Rc::new(rows), refused);
        }
        // The volume shows too.
        cx.notify();
    }

    fn play(&mut self, sound: Key, cx: &mut Context<Self>) {
        if self.resting.is_some() {
            return;
        }
        self.resting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |this, _| this.resting = None);
        }));
        act(cx, |core| async move { core.play_sound(sound).await });
    }

    /// For us alone; again stops it.
    fn listen(&mut self, sound: Key, cx: &mut Context<Self>) {
        let known = self.preview.take().filter(|(_, track)| track.as_ref().is_none_or(|track| !track.is_over()));
        if known.is_some_and(|(key, _)| key == sound) {
            return cx.core().listen(None);
        }
        self.preview = Some((sound, None));
        let this = cx.weak_entity();
        act_then(
            cx,
            |core| async move { core.preview_sound(sound).await },
            move |track, cx| {
                let _ = this.update(cx, |this, _| {
                    if let Some((_, kept)) = this.preview.as_mut().filter(|(key, _)| *key == sound) {
                        *kept = Some(track);
                    }
                });
            },
        );
    }

    fn tile(&self, tile: &Tile, (width, height): (f32, f32), cx: &Context<Self>) -> AnyElement {
        let m = cx.ui().metrics();
        let (radius, muted) = (cx.ui().radius(10.0), color(ColorRole::ON_SURFACE_VARIANT));
        let (sound, usable) = (tile.key, self.refused.is_none() && tile.locked.is_none());
        let mark = match &tile.emoji {
            Mark::Unicode(emoji) => turbocord_ui::base::emoji_glyph(emoji.clone(), 20.0, cx).into_any_element(),
            Mark::Picture(source) => {
                Picture::square("emoji", source.clone(), 20.0).fit(Fit::Contain).into_any_element()
            }
            Mark::None => icon(Glyph::Audio, px(18.0)).into_any_element(),
        };
        let group = SharedString::from("sound");
        // Small ones: the whole tile plays.
        let small = |id: &'static str, glyph, label: SharedString| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label.clone())
                .p(px(3.0))
                .rounded_full()
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.14)).text_color(color(ColorRole::ON_SURFACE)))
                .tooltip(tip(label))
                .child(icon(glyph, px(15.0)))
        };
        let (star, label) = match tile.favourite {
            true => (Glyph::StarFill, t::REMOVE_FAVOURITE),
            false => (Glyph::Star, t::ADD_FAVOURITE),
        };
        let star = small("star", star, cx.t(label)).on_click(move |_, _, cx| {
            cx.stop_propagation();
            cx.core().toggle_favourite_sound(sound);
        });
        let listen =
            small("preview", Glyph::Headphones, cx.t(t::PREVIEW)).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.listen(sound, cx);
            }));
        let why = tile.locked.or(self.refused).map(|why| cx.t(why));
        div()
            .id(("sound", sound.id.0))
            .debug_selector(move || format!("sound-{}", sound.id))
            .group(group.clone())
            .relative()
            .role(Role::Button)
            .aria_label(tile.name.clone())
            .flex()
            .flex_none()
            .items_center()
            .w(px(width))
            .h(px(height))
            .gap(px(m.gap * 0.5))
            .pl(px(m.gap))
            .pr(px(m.gap * 0.75))
            .rounded(radius)
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .child(div().flex_none().when(!usable, |d| d.opacity(0.45)).child(mark))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .type_scale(Type::Label)
                    .when(!usable, |d| d.opacity(0.45))
                    .child(tile.name.clone()),
            )
            .children(tile.favourite.then(|| icon(Glyph::StarFill, px(13.0)).text_color(muted)))
            // Over the name, which needs the whole width.
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .px(px(2.0))
                    .rounded(radius)
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                    .invisible()
                    .group_hover(group, |s| s.visible())
                    .child(listen)
                    .child(star),
            )
            .map(|d| match why.filter(|_| !usable) {
                Some(why) => d.aria_description(why.clone()).tooltip(tip(why)),
                None => d
                    .tab_index(0)
                    .cursor_pointer()
                    .hover(|s| s.bg(tint(ColorRole::PRIMARY, 0.22)))
                    .focus_visible(|s| s.shadow(focus_ring()))
                    .tooltip(tip(tile.name.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| this.play(sound, cx))),
            })
            .into_any_element()
    }
}

/// How loud the sounds of everybody are, here only.
pub fn volume(cx: &App) -> ThinSlider {
    let volume = cx.core().read(|s| s.settings.voice.soundboard).clamp(0.0, 2.0);
    let said = features::percent(cx.lang(), (volume * 100.0).round());
    let set = |to: f32, cx: &mut App| {
        // Around what they are, the pointer cannot be that precise.
        let to = if (to - 0.5).abs() < 0.03 { 1.0 } else { (to * 200.0).round() / 100.0 };
        cx.core().update_settings(|s| s.voice.soundboard = to);
    };
    ThinSlider::new("soundboard-volume", cx.t(t::SOUNDBOARD_VOLUME), volume / 2.0, said)
        .on_change(move |to, _, cx| set(to, cx))
        .usual(0.5, move |_, cx| set(0.5, cx))
}

impl Render for Soundboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let room = window.bounds().size;
        let size = size(px(430.0).min(room.width - px(24.0)), px(430.0).min(room.height - px(120.0)));
        let inside = f32::from(size.width) - m.gap * 2.5;
        let (height, gap) = (m.touch_target.clamp(32.0, 40.0), 6.0);
        let width = (inside - gap * (COLUMNS - 1) as f32 - 2.0) / COLUMNS as f32;
        let silent = cx.core().read(|s| s.settings.voice.soundboard <= 0.0);
        let refused = self.refused.filter(|_| !self.rows.is_empty()).map(|why| {
            div()
                .debug_selector(|| "no-soundboard".into())
                .w_full()
                .px(px(m.gap))
                .py(px(m.gap * 0.5))
                .rounded(cx.ui().radius(8.0))
                .bg(tint(ColorRole::WARNING, 0.16))
                .type_scale(Type::Small)
                .child(cx.t(why))
        });
        let list = if self.rows.is_empty() {
            let searched = !self.query.read(cx).value().trim().is_empty();
            let text = if searched { t::NO_SOUND } else { t::NO_SOUNDS };
            EmptyState::new(Glyph::Soundboard, cx.t(text)).into_any_element()
        } else {
            let rows = self.rows.clone();
            // Titles are as high as the rest, for the list to know where everything is.
            uniform_list(
                "sounds",
                rows.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            // A favourite is there twice.
                            let line = div()
                                .id(("row", i))
                                .flex()
                                .items_end()
                                .w_full()
                                .h(px(height + gap))
                                .pb(px(gap))
                                .gap(px(gap));
                            match &rows[i] {
                                Row::Title(title) => line.child(
                                    div().truncate().type_scale(Type::Label).text_color(muted).child(title.clone()),
                                ),
                                Row::Tiles(tiles) => {
                                    line.children(tiles.iter().map(|tile| this.tile(tile, (width, height), cx)))
                                }
                            }
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };
        let loud = div()
            .flex()
            .flex_none()
            .w_full()
            .items_center()
            .gap(px(m.gap))
            .pt(px(m.gap * 0.5))
            .text_color(muted)
            .child(icon(if silent { Glyph::VolumeOff } else { Glyph::Voice }, px(m.icon_small)))
            .child(volume(cx));
        PickerFrame::new("soundboard", size)
            .child(div().w_full().flex_none().child(SearchBox::new("find-sound", &self.query)))
            .children(refused.map(|refused| refused.mt(px(m.gap * 0.75))))
            .child(div().flex_1().min_h_0().w_full().pt(px(m.gap * 0.5)).child(list))
            .child(loud)
    }
}

impl Drop for Soundboard {
    fn drop(&mut self) {
        // What one listens to alone does not outlive what shows it.
        if let Some((_, Some(track))) = &self.preview {
            track.stop();
        }
    }
}
