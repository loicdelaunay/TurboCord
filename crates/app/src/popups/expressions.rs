//! GIFs, stickers and emoji, in one pop-up with three pages.

use super::emoji;
use crate::{
    i18n::{Lang, Translate, media as t},
    images, interface, overlay, settings,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::{rc::Rc, sync::Arc, time::Duration};
use turbocord_core::{
    Key, Snowflake, State,
    gif::{GifError, GifItem, GifSource},
};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::tip,
    controls::{Emphasis, SearchBox, button, chip},
    icons::Glyph,
    media::{Fit, Source},
    page::{EmptyState, skeleton},
    picker::{EmojiPicker, EmojiPickerEvent, PickerFrame, TileGrid, TileItem, emoji_picker_size},
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// In the order of Discord.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Gifs,
    Stickers,
    Emoji,
}

pub enum Chosen {
    /// What to write, and what it stands for.
    Emoji {
        text: String,
        wire: Option<String>,
    },
    Gif(Box<GifItem>),
    Sticker(Snowflake),
}

type OnChosen = Rc<dyn Fn(Chosen, &mut Window, &mut App)>;

pub fn open(
    channel: Key,
    page: Page,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    chosen: impl Fn(Chosen, &mut Window, &mut App) + 'static,
) {
    let chosen: OnChosen = Rc::new(chosen);
    let view = cx.new(|cx| {
        let mut this = Expressions { channel, page, chosen, emoji: None, gifs: None, stickers: None };
        this.show(page, window, cx);
        this
    });
    // Above the buttons, for them to change the page.
    let at = point(at.x + px(40.0), at.y - px(24.0));
    overlay::popup(view.clone(), at, Anchor::BottomRight, window, cx);
    view.update(cx, |view, cx| view.focus(window, cx));
}

/// Each page is made the first time it is shown.
struct Expressions {
    channel: Key,
    page: Page,
    chosen: OnChosen,
    emoji: Option<(Entity<EmojiPicker>, Subscription)>,
    gifs: Option<Entity<Gifs>>,
    stickers: Option<Entity<Stickers>>,
}

impl Expressions {
    fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        let (channel, chosen) = (self.channel, self.chosen.clone());
        match page {
            Page::Gifs if self.gifs.is_none() => {
                self.gifs = Some(cx.new(|cx| Gifs::new(channel, chosen, window, cx)));
            }
            Page::Stickers if self.stickers.is_none() => {
                self.stickers = Some(cx.new(|cx| Stickers::new(channel, chosen, window, cx)));
            }
            Page::Emoji if self.emoji.is_none() => {
                let picker = emoji::picker(channel, true, window, cx);
                let events = cx.subscribe_in(&picker, window, move |_, _, event: &EmojiPickerEvent, window, cx| {
                    let Some((choice, keep_open)) = emoji::chosen(event, cx) else { return };
                    let (text, wire) = emoji::written(channel, &choice, cx);
                    pick(&chosen, Chosen::Emoji { text, wire }, keep_open, window, cx);
                });
                self.emoji = Some((picker, events));
            }
            _ => {}
        }
        cx.notify();
    }

    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = match self.page {
            Page::Gifs => self.gifs.as_ref().map(|g| g.read(cx).query.focus_handle(cx)),
            Page::Stickers => self.stickers.as_ref().map(|s| s.read(cx).query.focus_handle(cx)),
            Page::Emoji => self.emoji.as_ref().map(|(e, _)| e.focus_handle(cx)),
        };
        if let Some(handle) = handle {
            handle.focus(window, cx);
        }
    }
}

/// Later: closing gives up the very view that was clicked.
fn pick(chosen: &OnChosen, what: Chosen, keep_open: bool, window: &mut Window, cx: &mut App) {
    let chosen = chosen.clone();
    window.defer(cx, move |window, cx| {
        if !keep_open {
            overlay::close(window, cx);
        }
        chosen(what, window, cx);
    });
}

impl Render for Expressions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        const PAGES: [Page; 3] = [Page::Gifs, Page::Stickers, Page::Emoji];
        let labels = [(cx.t(t::GIFS), Glyph::Gif), (cx.t(t::STICKERS), Glyph::Sticker), (cx.t(t::EMOJI), Glyph::Emoji)];
        let selected = PAGES.iter().position(|p| *p == self.page).unwrap_or(0);
        let this = cx.weak_entity();
        let content = match self.page {
            Page::Gifs => self.gifs.clone().map(AnyView::from),
            Page::Stickers => self.stickers.clone().map(AnyView::from),
            Page::Emoji => self.emoji.as_ref().map(|(e, _)| e.clone().into()),
        };
        let mut size = emoji_picker_size(cx);
        // The tabs take a line of their own.
        let tabs = px(cx.ui().metrics().touch_target + cx.ui().metrics().gap);
        size.height = (size.height + tabs).min(window.bounds().size.height - px(80.0));
        PickerFrame::new("expressions", size)
            .pages(labels.into(), selected, move |i, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.show(PAGES[i], window, cx);
                    this.focus(window, cx);
                });
            })
            .children(content)
    }
}

/// Room inside the frame.
fn width(cx: &App) -> f32 {
    f32::from(emoji_picker_size(cx).width) - cx.ui().metrics().gap * 2.5
}

// ---- GIFs ----

struct Gifs {
    chosen: OnChosen,
    query: Entity<InputState>,
    sources: Vec<GifSource>,
    source: Option<GifSource>,
    items: Vec<GifItem>,
    tiles: Rc<Vec<TileItem>>,
    next: Option<u32>,
    error: Option<GifError>,
    /// Dropped by the next search, whose results are the only ones wanted.
    asking: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
    _follow: Subscription,
}

/// The providers count requests: one by letter would be too many.
const PAUSE: Duration = Duration::from_millis(350);

fn is_usable(state: &State, source: GifSource) -> bool {
    match source {
        GifSource::Klipy | GifSource::Giphy => state.gif_keys.contains(&source),
        GifSource::Folder => state.settings.gifs.folder.is_some(),
        GifSource::Instance(_) | GifSource::Favourites => true,
    }
}

/// Those the user did not switch off, whether they work already or not: this is
/// also how one learns that they exist.
fn sources(state: &State, channel: Key) -> Vec<GifSource> {
    let wanted = &state.settings.gifs;
    let own = state.instance(channel.instance).is_some_and(|i| i.config.endpoints.quirks.gif_search);
    let all = [
        (GifSource::Instance(channel.instance), wanted.instance && own),
        (GifSource::Klipy, wanted.klipy),
        (GifSource::Giphy, wanted.giphy),
        (GifSource::Favourites, wanted.favourites),
        (GifSource::Folder, true),
    ];
    all.into_iter().filter(|(_, on)| *on).map(|(s, _)| s).collect()
}

fn name(source: GifSource, cx: &App) -> SharedString {
    match source {
        GifSource::Instance(id) => {
            cx.core().read(|s| s.instance(id).map(|i| i.config.name.clone()).unwrap_or_default()).into()
        }
        GifSource::Klipy => "KLIPY".into(),
        GifSource::Giphy => "GIPHY".into(),
        GifSource::Favourites => cx.t(t::FAVOURITES),
        GifSource::Folder => cx.t(t::FOLDER),
    }
}

impl Gifs {
    fn new(channel: Key, chosen: OnChosen, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe(&query, |this: &mut Self, _, event: &InputEvent, cx| match event {
            InputEvent::Change => this.search(true, cx),
            InputEvent::PressEnter { .. } => this.search(false, cx),
            _ => {}
        });
        // A key was added, or a favourite changed.
        let follow = crate::bridge::follow(cx, |this: &mut Self, batch, cx| {
            if batch.has(turbocord_core::Change::Settings) {
                this.mark(cx);
                cx.notify();
            }
        });
        let last = interface::read(cx.core()).gif_source;
        let (sources, usable) = cx.core().read(|s| {
            let sources = sources(s, channel);
            let usable = sources.iter().copied().find(|x| is_usable(s, *x) && *x != GifSource::Favourites);
            (sources, usable)
        });
        // The last one used, unless its key or its folder went away.
        let last = last.filter(|l| sources.contains(l) && cx.core().read(|s| is_usable(s, *l)));
        let source = last.or(usable).or(sources.first().copied());
        let mut this = Self {
            chosen,
            query,
            sources,
            source,
            items: Vec::new(),
            tiles: Rc::default(),
            next: None,
            error: None,
            asking: None,
            scroll: UniformListScrollHandle::new(),
            _typed: typed,
            _follow: follow,
        };
        this.name_field(window, cx);
        this.search(false, cx);
        this
    }

    /// Some providers impose what their search field says.
    fn name_field(&self, window: &mut Window, cx: &mut Context<Self>) {
        let imposed = self.source.and_then(GifSource::attribution).and_then(|a| a.placeholder);
        let text = imposed.map_or_else(|| cx.t(t::SEARCH_GIFS), Into::into);
        self.query.update(cx, |query, cx| query.set_placeholder(text, window, cx));
    }

    fn select(&mut self, source: GifSource, window: &mut Window, cx: &mut Context<Self>) {
        self.source = Some(source);
        interface::update(cx, |i| i.gif_source = Some(source));
        self.name_field(window, cx);
        self.search(false, cx);
        self.query.update(cx, |query, cx| query.focus(window, cx));
    }

    fn search(&mut self, wait: bool, cx: &mut Context<Self>) {
        self.items.clear();
        self.mark(cx);
        (self.next, self.error) = (None, None);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.load(0, wait, cx);
    }

    fn load(&mut self, cursor: u32, wait: bool, cx: &mut Context<Self>) {
        cx.notify();
        let usable = self.source.filter(|source| cx.core().read(|s| is_usable(s, *source)));
        let Some(source) = usable else {
            self.asking = None;
            return;
        };
        // What is on this computer costs nobody anything.
        let wait = wait && !matches!(source, GifSource::Favourites | GifSource::Folder);
        let query = self.query.read(cx).value();
        let core = cx.core().clone();
        self.asking = Some(cx.spawn(async move |this, cx| {
            if wait {
                cx.background_executor().timer(PAUSE).await;
            }
            let page = core.gifs(source, &query, cursor).await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                match page {
                    Ok(page) => {
                        // An empty page would be asked again for ever.
                        this.next = page.next.filter(|_| !page.items.is_empty());
                        this.items.extend(page.items);
                        this.mark(cx);
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        }));
    }

    /// Makes the tiles, with the stars of the favourites.
    fn mark(&mut self, cx: &App) {
        let tiles = cx.core().read(|s| {
            let kept = |g: &GifItem| s.saved.gif_favourites.iter().any(|f| (f.source, &f.id) == (g.source, &g.id));
            let tile = |g: &GifItem| TileItem {
                image: match &g.file {
                    Some(path) => Source::File(Arc::from(path.as_path())),
                    None => {
                        let address = [&g.animation, &g.preview, &g.url].into_iter().find(|a| !a.is_empty());
                        address.cloned().unwrap_or_default().into()
                    }
                },
                label: g.title.clone().into(),
                favourite: kept(g),
                locked: None,
            };
            self.items.iter().map(tile).collect()
        });
        self.tiles = Rc::new(tiles);
    }

    fn empty(&self, source: GifSource, usable: bool, cx: &App) -> EmptyState {
        let settings = |label| {
            button("settings", cx.t(label), Emphasis::Filled, cx).on_click(|_, window, cx| {
                overlay::close(window, cx);
                settings::open(settings::Page::Gifs, window, cx);
            })
        };
        if !usable {
            return if source == GifSource::Folder {
                EmptyState::new(Glyph::Folder, cx.t(t::NO_FOLDER))
                    .detail(cx.t(t::NO_FOLDER_DETAIL))
                    .action(settings(t::CHOOSE_FOLDER))
            } else {
                EmptyState::new(Glyph::Key, t::needs_key(cx.lang(), name(source, cx)))
                    .detail(cx.t(t::NEEDS_KEY_DETAIL))
                    .action(settings(t::ADD_KEY))
            };
        }
        match self.error {
            Some(GifError::BadKey | GifError::NoKey) => {
                EmptyState::new(Glyph::Key, cx.t(t::BAD_KEY)).action(settings(t::OPEN_SETTINGS))
            }
            Some(GifError::RateLimited) => EmptyState::new(Glyph::Schedule, cx.t(t::RATE_LIMITED)),
            Some(GifError::Folder) => {
                EmptyState::new(Glyph::Folder, cx.t(t::FOLDER_ERROR)).action(settings(t::CHOOSE_FOLDER))
            }
            Some(GifError::Network | GifError::Unavailable) => EmptyState::new(Glyph::CloudOff, cx.t(t::UNREACHABLE)),
            None if source == GifSource::Favourites && self.query.read(cx).value().is_empty() => {
                EmptyState::new(Glyph::Star, cx.t(t::NO_FAVOURITE)).detail(cx.t(t::NO_FAVOURITE_DETAIL))
            }
            None => EmptyState::new(Glyph::Gif, cx.t(t::NO_GIF)),
        }
    }
}

const GAP: f32 = 6.0;

impl Render for Gifs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = width(cx);
        let page = div().flex().flex_col().w(px(room)).h_full().gap(px(6.0));
        let Some(source) = self.source else {
            return page.child(EmptyState::new(Glyph::Gif, cx.t(t::NO_SOURCE)).action(
                button("settings", cx.t(t::OPEN_SETTINGS), Emphasis::Tonal, cx).on_click(|_, window, cx| {
                    overlay::close(window, cx);
                    settings::open(settings::Page::Gifs, window, cx);
                }),
            ));
        };
        let usable = cx.core().read(|s| is_usable(s, source));
        let tabs = self.sources.iter().enumerate().map(|(i, s)| {
            let s = *s;
            let toggle = cx.listener(move |this, _: &bool, window, cx| this.select(s, window, cx));
            chip(("source", i), name(s, cx), s == source, toggle)
        });
        let tabs: Vec<_> = tabs.collect();
        let columns = 2;
        let side = (room - GAP) / columns as f32;
        let tile = size(px(side), px(side * 0.68));
        let content = if !self.tiles.is_empty() {
            let items = Rc::new(self.items.clone());
            let (chosen, starred) = (self.chosen.clone(), items.clone());
            let this = cx.weak_entity();
            TileGrid::new(
                "gifs",
                self.tiles.clone(),
                (columns, tile, Fit::Cover),
                &self.scroll,
                move |i, window, cx| {
                    if let Some(gif) = items.get(i) {
                        pick(&chosen, Chosen::Gif(Box::new(gif.clone())), false, window, cx);
                    }
                },
            )
            .on_favourite(move |i, _, cx| {
                if let Some(gif) = starred.get(i) {
                    cx.core().toggle_gif_favourite(gif);
                }
            })
            .on_end(move |_, cx| {
                let _ = this.update(cx, |this, cx| {
                    if let Some(next) = this.next.filter(|_| this.asking.is_none()) {
                        this.load(next, false, cx);
                    }
                });
            })
            .into_any_element()
        } else if self.asking.is_some() {
            let row =
                || div().flex().gap(px(GAP)).children((0..columns).map(|_| skeleton(tile.width, tile.height, cx)));
            div().flex().flex_col().gap(px(GAP)).children((0..4).map(|_| row())).into_any_element()
        } else {
            self.empty(source, usable, cx).into_any_element()
        };
        let credit = source.attribution().filter(|_| usable).map(|a| {
            div()
                .id("credit")
                .flex()
                .flex_none()
                .justify_end()
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .cursor_pointer()
                .hover(|s| s.text_color(color(ColorRole::ON_SURFACE)))
                .tooltip(tip(a.website))
                .child(a.text)
                .on_click(move |_, _, cx| _ = turbocord_ui::open_link(a.website, cx))
        });
        page.child(SearchBox::new("query", &self.query))
            .child(div().flex().flex_none().flex_wrap().gap(px(6.0)).children(tabs))
            .child(div().flex_1().min_h_0().overflow_hidden().child(content))
            .children(credit)
    }
}

// ---- Stickers ----

struct Pack {
    name: SharedString,
    icon: Option<Source>,
    stickers: Vec<(Snowflake, TileItem)>,
}

struct Stickers {
    chosen: OnChosen,
    query: Entity<InputState>,
    packs: Vec<Pack>,
    selected: usize,
    scroll: UniformListScrollHandle,
    _typed: Subscription,
}

/// By guild, the one on screen first.
fn packs(state: &State, channel: Key, lang: Lang) -> Vec<Pack> {
    let Some((instance, rules)) = state.instance(channel.instance).zip(state.expression_rules(channel)) else {
        return Vec::new();
    };
    let here = state.guild_of(channel).map(|g| g.id);
    let hide = state.settings.features.hide_locked_emojis;
    let mut guilds: Vec<_> = instance.guilds.values().collect();
    guilds.sort_by_key(|g| (Some(g.info.id) != here, g.info.name.to_lowercase()));
    let pack = |g: &turbocord_core::state::GuildState| {
        // Lottie animations cannot be drawn: nobody could tell them apart.
        let drawn = g.info.stickers.iter().filter_map(|s| {
            let image = images::sticker(instance, s)?;
            let locked = rules.sticker(g, s).map(|l| emoji::reason(l, lang));
            let tile = TileItem { image, label: s.name.clone().into(), favourite: false, locked };
            (tile.locked.is_none() || !hide).then_some((s.id, tile))
        });
        Pack {
            name: g.info.name.clone().into(),
            icon: images::guild_icon(instance, &g.info, 24.0),
            stickers: drawn.collect(),
        }
    };
    guilds.into_iter().map(pack).filter(|p| !p.stickers.is_empty()).collect()
}

impl Stickers {
    fn new(channel: Key, chosen: OnChosen, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = cx.t(t::SEARCH_STICKERS);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed = cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let lang = cx.lang();
        let packs = cx.core().read(|s| packs(s, channel, lang));
        Self { chosen, query, packs, selected: 0, scroll: UniformListScrollHandle::new(), _typed: typed }
    }
}

impl Render for Stickers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = width(cx);
        let m = *cx.ui().metrics();
        let page = div().flex().flex_col().w(px(room)).h_full().gap(px(6.0));
        if self.packs.is_empty() {
            return page.child(EmptyState::new(Glyph::Sticker, cx.t(t::NO_STICKER)).detail(cx.t(t::NO_STICKER_DETAIL)));
        }
        let wanted = self.query.read(cx).value().trim().to_lowercase();
        let shown: Vec<_> = if wanted.is_empty() {
            self.packs.get(self.selected).map(|p| p.stickers.clone()).unwrap_or_default()
        } else {
            let all = self.packs.iter().flat_map(|p| &p.stickers);
            all.filter(|(_, tile)| tile.label.to_lowercase().contains(&wanted)).cloned().collect()
        };
        let side = m.touch_target.clamp(28.0, 40.0);
        let tabs = self.packs.iter().enumerate().map(|(i, pack)| {
            let on = i == self.selected && wanted.is_empty();
            div()
                .id(("pack", i))
                .role(Role::Tab)
                .aria_label(pack.name.clone())
                .aria_selected(on)
                .tab_index(0)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(side))
                .rounded(cx.ui().radius(side * 0.3))
                .cursor_pointer()
                .when(on, |d| d.bg(color(ColorRole::SECONDARY_CONTAINER)))
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.12)))
                .tooltip(tip(pack.name.clone()))
                .child(Avatar::new("icon", pack.name.clone(), side - 8.0).image(pack.icon.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = i;
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }))
        });
        let tabs: Vec<_> = tabs.collect();
        let columns = 4;
        let tile = (room - GAP * (columns - 1) as f32) / columns as f32;
        let ids: Vec<_> = shown.iter().map(|(id, _)| *id).collect();
        let tiles = Rc::new(shown.into_iter().map(|(_, tile)| tile).collect());
        let chosen = self.chosen.clone();
        let grid = TileGrid::new(
            "stickers",
            tiles,
            (columns, size(px(tile), px(tile)), Fit::Contain),
            &self.scroll,
            move |i, window, cx| {
                if let Some(id) = ids.get(i) {
                    pick(&chosen, Chosen::Sticker(*id), false, window, cx);
                }
            },
        );
        let title = self.packs.get(self.selected).filter(|_| wanted.is_empty()).map(|p| {
            div()
                .flex_none()
                .type_scale(Type::Small)
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(p.name.clone())
        });
        page.child(SearchBox::new("query", &self.query))
            .child(div().id("packs").flex().flex_none().gap(px(4.0)).overflow_x_scroll().children(tabs))
            .children(title)
            .child(div().flex_1().min_h_0().overflow_hidden().child(grid))
    }
}
