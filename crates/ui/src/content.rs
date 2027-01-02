//! What a message can hold besides text.

use crate::base::{IconBtn, OnClick, OnIndex, StatesExt, Tone, emoji_glyph, focus_ring, tag};
use crate::controls::OnValue;
use crate::icons::{Glyph, icon};
use crate::markdown::{Document, Inline, RichText, TextResolver, render};
use crate::media::{Picture, Source};
use crate::strings::Label;
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, tint};
use crate::wave::{Wave, bars};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;

/// Largest side of an image in a message, whatever the window.
const MAX_IMAGE: (f32, f32) = (420.0, 320.0);
const GRID_WIDTH: f32 = 480.0;
const GRID_GAP: f32 = 4.0;
const CARD_WIDTH: f32 = 440.0;

/// Size of an image that fits in `max`, never enlarged. Unknown dimensions give `max`.
fn fitted(dimensions: Option<(u32, u32)>, max: (f32, f32)) -> Size<Pixels> {
    let Some((w, h)) = dimensions.filter(|(w, h)| *w > 0 && *h > 0) else { return size(px(max.0), px(max.1)) };
    let (w, h) = (w as f32, h as f32);
    let scale = (max.0 / w).min(max.1 / h).min(1.0);
    size(px((w * scale).round().max(1.0)), px((h * scale).round().max(1.0)))
}

/// An image shown in a grid or an embed.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaItem {
    pub source: Source,
    /// Width and height, when known.
    pub dimensions: Option<(u32, u32)>,
    pub description: Option<SharedString>,
    pub spoiler: bool,
    /// Shows a play button: the picture is only a preview.
    pub video: bool,
}

impl MediaItem {
    pub fn new(source: impl Into<Source>, dimensions: Option<(u32, u32)>) -> Self {
        Self { source: source.into(), dimensions, description: None, spoiler: false, video: false }
    }
}

type OnIndexMenu = Rc<dyn Fn(usize, Point<Pixels>, &mut Window, &mut App)>;

/// What can be done with images, by their place among those shown.
#[derive(Clone, Default)]
pub struct ImageActions {
    open: Option<OnIndex>,
    save: Option<OnIndex>,
    menu: Option<OnIndexMenu>,
}

impl ImageActions {
    pub fn on_open(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.open = Some(Rc::new(f));
        self
    }

    /// Shows a button under the pointer.
    pub fn on_save(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.save = Some(Rc::new(f));
        self
    }

    /// A right click, which then goes no further.
    pub fn on_menu(mut self, f: impl Fn(usize, Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.menu = Some(Rc::new(f));
        self
    }
}

/// One to ten images, laid out as Discord does. More are counted on the last one.
#[derive(IntoElement)]
pub struct ImageGrid {
    id: ElementId,
    items: Vec<MediaItem>,
    width: f32,
    actions: ImageActions,
}

impl ImageGrid {
    pub fn new(id: impl Into<ElementId>, items: Vec<MediaItem>) -> Self {
        Self { id: id.into(), items, width: GRID_WIDTH, actions: ImageActions::default() }
    }

    /// Where there is less room than usual.
    pub fn max_width(mut self, width: f32) -> Self {
        self.width = width.clamp(80.0, GRID_WIDTH);
        self
    }

    pub fn actions(mut self, actions: ImageActions) -> Self {
        self.actions = actions;
        self
    }
}

/// Images per row: the first rows hold what does not fill rows of three.
fn grid_rows(count: usize) -> Vec<usize> {
    match count {
        0 => Vec::new(),
        1..=2 => vec![count],
        4 => vec![2, 2],
        _ => {
            let mut rows = match count % 3 {
                0 => Vec::new(),
                1 => vec![2, 2],
                _ => vec![2],
            };
            rows.resize(rows.len() + (count - rows.iter().sum::<usize>()) / 3, 3);
            rows
        }
    }
}

impl RenderOnce for ImageGrid {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        const MAX: usize = 10;
        let hidden = self.items.len().saturating_sub(MAX);
        let shown = self.items.len().min(MAX);
        let mut items = self.items.into_iter().take(shown).enumerate();
        let grid = div().id(self.id).flex().flex_col().gap(px(GRID_GAP));
        if shown == 1 {
            return grid.children(items.next().map(|(i, item)| {
                let area = fitted(item.dimensions, (MAX_IMAGE.0.min(self.width), MAX_IMAGE.1));
                Tile { index: i, item, area, more: 0, actions: self.actions }
            }));
        }
        let rows = grid_rows(shown).into_iter().map(|columns| {
            let side = (self.width - GRID_GAP * (columns - 1) as f32) / columns as f32;
            let height = if shown == 2 { side } else { (side * 0.75).max(self.width * 0.25) };
            let tiles: Vec<_> = items
                .by_ref()
                .take(columns)
                .map(|(i, item)| Tile {
                    index: i,
                    item,
                    area: size(px(side), px(height)),
                    more: if i + 1 == shown { hidden } else { 0 },
                    actions: self.actions.clone(),
                })
                .collect();
            div().flex().gap(px(GRID_GAP)).children(tiles)
        });
        let rows: Vec<_> = rows.collect();
        grid.children(rows)
    }
}

/// What is hovered to see its button.
const TILE: &str = "tile";

#[derive(IntoElement)]
struct Tile {
    index: usize,
    item: MediaItem,
    area: Size<Pixels>,
    more: usize,
    actions: ImageActions,
}

impl RenderOnce for Tile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let radius = cx.ui().radius(12.0);
        let revealed = window.use_keyed_state(("revealed", self.index), cx, |_, _| !self.item.spoiler);
        let index = self.index;
        let label = self
            .item
            .description
            .clone()
            .unwrap_or_else(|| cx.tr(if self.item.video { Label::PlayVideo } else { Label::OpenImage }));
        let tile = div()
            .id(("image", index))
            .role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .relative()
            .flex_none()
            .w(self.area.width)
            .h(self.area.height)
            .rounded(radius)
            .cursor_pointer()
            .focus_visible(|s| s.shadow(focus_ring()));
        let centred = || div().absolute().inset_0().flex().items_center().justify_center();
        // A spoiler is not even downloaded before it is asked for.
        if !*revealed.read(cx) {
            return tile
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .hover(|s| s.bg(color(ColorRole::SURFACE_VARIANT)))
                .child(
                    centred().child(
                        tag(cx.tr(Label::SpoilerTag), ColorRole::INVERSE_SURFACE, ColorRole::INVERSE_ON_SURFACE)
                            .rounded_full()
                            .px(px(10.0))
                            .py(px(4.0)),
                    ),
                )
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    revealed.update(cx, |revealed, cx| {
                        *revealed = true;
                        cx.notify();
                    });
                });
        }
        let ImageActions { open, save, menu } = self.actions;
        // Smaller ones would disappear behind it.
        let roomy = self.area.width >= px(96.0) && self.area.height >= px(72.0);
        let save = save.filter(|_| roomy && self.more == 0).map(|f| {
            div().absolute().top(px(6.0)).right(px(6.0)).invisible().group_hover(TILE, |s| s.visible()).child(
                IconBtn::new("save", Glyph::Download, cx.tr(Label::Download))
                    .tone(Tone::Tonal)
                    .size(32.0)
                    .icon_size(18.0)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        f(index, window, cx);
                    }),
            )
        });
        let scrim = || centred().rounded(radius).bg(tint(ColorRole::SCRIM, 0.45)).text_color(white());
        tile.child(Picture::new("picture", self.item.source, self.area).radius(radius))
            .when(self.item.video && self.more == 0, |d| {
                d.child(
                    centred().child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(48.0))
                            .rounded_full()
                            .bg(tint(ColorRole::SCRIM, 0.6))
                            .text_color(white())
                            .child(icon(Glyph::Play, px(30.0))),
                    ),
                )
            })
            .when(self.more > 0, |d| {
                d.child(scrim().type_scale(Type::Headline).child(cx.tr(Label::MoreImages(self.more as u32))))
            })
            .when(save.is_some(), |d| d.group(TILE))
            .children(save)
            .when_some(menu, |d, f| {
                d.on_mouse_down(MouseButton::Right, move |e, window, cx| {
                    cx.stop_propagation();
                    f(index, e.position, window, cx);
                })
            })
            .when_some(open, |d, f| {
                d.on_click(move |_, window, cx| {
                    // What holds the message, such as a search result, has a click of its own.
                    cx.stop_propagation();
                    f(index, window, cx);
                })
            })
    }
}

/// A file that has no preview.
#[derive(IntoElement)]
pub struct FileCard {
    id: ElementId,
    name: SharedString,
    detail: SharedString,
    glyph: Glyph,
    on_open: Option<OnClick>,
    on_download: Option<OnClick>,
}

impl FileCard {
    /// `detail` is the size, the length...
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, detail: impl Into<SharedString>) -> Self {
        let name = name.into();
        Self { id: id.into(), glyph: glyph_for(&name), name, detail: detail.into(), on_open: None, on_download: None }
    }

    pub fn on_open(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Box::new(f));
        self
    }

    pub fn on_download(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_download = Some(Box::new(f));
        self
    }
}

/// An icon for a file, from its extension.
pub fn glyph_for(name: &str) -> Glyph {
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "svg" | "bmp" => Glyph::Image,
        "mp4" | "webm" | "mkv" | "mov" | "avi" => Glyph::Video,
        "mp3" | "ogg" | "opus" | "wav" | "flac" | "m4a" => Glyph::Audio,
        "zip" | "7z" | "rar" | "gz" | "xz" | "zst" | "tar" | "bz2" => Glyph::Archive,
        "rs" | "py" | "js" | "ts" | "c" | "h" | "cpp" | "java" | "go" | "json" | "toml" | "yml" | "yaml" | "html"
        | "css" | "sh" | "lua" | "xml" => Glyph::Code,
        _ => Glyph::File,
    }
}

impl RenderOnce for FileCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let opens = self.on_open.is_some();
        div()
            .id(self.id)
            .flex()
            .items_center()
            .w_full()
            .max_w(px(CARD_WIDTH))
            .gap(px(m.gap * 1.25))
            .px(px(m.padding * 0.85))
            .py(px(m.gap))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .child(div().flex_none().text_color(color(ColorRole::PRIMARY)).child(icon(self.glyph, px(m.icon * 1.4))))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("name")
                            .truncate()
                            .type_scale(Type::Label)
                            .text_color(color(if opens { ColorRole::PRIMARY } else { ColorRole::ON_SURFACE }))
                            .child(self.name)
                            .when_some(self.on_open, |d, f| d.cursor_pointer().hover(|s| s.underline()).on_click(f)),
                    )
                    .child(
                        div()
                            .truncate()
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(self.detail),
                    ),
            )
            .children(
                self.on_download.map(|f| IconBtn::new("download", Glyph::Download, cx.tr(Label::Download)).on_click(f)),
            )
    }
}

/// A sound, with the shape of a voice message when known. It plays where it is when the application
/// knows how, or is listened to outside.
#[derive(IntoElement)]
pub struct AudioCard {
    id: ElementId,
    name: SharedString,
    detail: SharedString,
    /// Loudness over time, from 0 to 255.
    wave: Vec<u8>,
    hint: SharedString,
    glyph: Glyph,
    /// How far it was heard, from 0 to 1.
    heard: Option<f32>,
    on_open: Option<OnClick>,
    on_seek: Option<OnValue>,
    on_download: Option<OnClick>,
}

impl AudioCard {
    /// `hint` tells what the button does.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        hint: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            detail: detail.into(),
            wave: Vec::new(),
            hint: hint.into(),
            glyph: Glyph::Play,
            heard: None,
            on_open: None,
            on_seek: None,
            on_download: None,
        }
    }

    /// What the button shows, such as a pause.
    pub fn glyph(mut self, glyph: Glyph) -> Self {
        self.glyph = glyph;
        self
    }

    /// Being listened to, or paused: how far, from 0 to 1.
    pub fn heard(mut self, heard: Option<f32>) -> Self {
        self.heard = heard;
        self
    }

    /// Lets a press on the shape go elsewhere.
    pub fn on_seek(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_seek = Some(Rc::new(f));
        self
    }

    pub fn wave(mut self, wave: Vec<u8>) -> Self {
        self.wave = wave;
        self
    }

    pub fn on_open(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Box::new(f));
        self
    }

    pub fn on_download(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_download = Some(Box::new(f));
        self
    }
}

impl RenderOnce for AudioCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        const BARS: usize = 48;
        let m = *cx.ui().metrics();
        let height = m.touch_target * 0.7;
        let bars = bars(&self.wave, BARS);
        let wave = (!bars.is_empty()).then(|| {
            Wave::new("wave", self.name.clone(), bars, height)
                .when_some(self.heard, |wave, heard| wave.heard(heard, self.detail.clone()))
                .when_some(self.on_seek, |wave, f| wave.on_seek(move |at, window, cx| f(at, window, cx)))
        });
        let mut play = IconBtn::new("open", self.glyph, self.hint).tone(crate::base::Tone::Filled);
        if let Some(f) = self.on_open {
            play = play.on_click(f);
        }
        div()
            .id(self.id)
            .flex()
            .items_center()
            .w_full()
            .max_w(px(CARD_WIDTH))
            .gap(px(m.gap * 1.25))
            .px(px(m.padding * 0.85))
            .py(px(m.gap))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .child(play)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .map(|d| match wave {
                        None => d.child(div().truncate().type_scale(Type::Label).child(self.name)),
                        Some(wave) => d.child(div().flex().w_full().h(px(height)).child(wave)),
                    })
                    .child(
                        div()
                            .truncate()
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(self.detail),
                    ),
            )
            .children(
                self.on_download.map(|f| IconBtn::new("download", Glyph::Download, cx.tr(Label::Download)).on_click(f)),
            )
    }
}

/// Name, link and icon of an author, provider or footer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EmbedCredit {
    pub name: SharedString,
    pub url: Option<SharedString>,
    pub icon: Option<Source>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EmbedField {
    pub name: Inline,
    pub value: Document,
    pub inline: bool,
}

/// Everything an embed may show; all of it is optional.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EmbedData {
    pub color: Option<u32>,
    pub provider: Option<SharedString>,
    pub author: Option<EmbedCredit>,
    pub title: Option<Inline>,
    pub url: Option<SharedString>,
    pub description: Option<Document>,
    pub fields: Vec<EmbedField>,
    pub thumbnail: Option<MediaItem>,
    pub image: Option<MediaItem>,
    /// Text of the footer, with the date.
    pub footer: Option<EmbedCredit>,
}

type OnOpenUrl = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Embed {
    id: ElementId,
    data: Rc<EmbedData>,
    resolver: Rc<dyn TextResolver>,
    on_open: Option<OnOpenUrl>,
    image: ImageActions,
}

impl Embed {
    pub fn new(id: impl Into<ElementId>, data: Rc<EmbedData>, resolver: Rc<dyn TextResolver>) -> Self {
        Self { id: id.into(), data, resolver, on_open: None, image: ImageActions::default() }
    }

    /// A click on the title or on the author.
    pub fn on_open(mut self, f: impl Fn(SharedString, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(f));
        self
    }

    /// Of its large image, the only one.
    pub fn image_actions(mut self, actions: ImageActions) -> Self {
        self.image = actions;
        self
    }
}

impl RenderOnce for Embed {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let data = &*self.data;
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let accent = data.color.map_or_else(|| color(ColorRole::OUTLINE_VARIANT).into(), |c| Hsla::from(rgb(c)));
        let on_open = self.on_open.clone();
        let link = |id: &'static str, url: Option<SharedString>| {
            let area = div().id(id).min_w_0();
            match (url, on_open.clone()) {
                (Some(url), Some(f)) => area
                    .role(Role::Link)
                    .tab_index(0)
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .focus_visible(|s| s.shadow(focus_ring()))
                    .on_click(move |_, window, cx| f(url.clone(), window, cx)),
                _ => area,
            }
        };
        let credit = |id: &'static str, credit: &EmbedCredit, side: f32| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .min_w_0()
                .children(
                    credit
                        .icon
                        .clone()
                        .map(|i| Picture::square((id, 0usize), i, side).radius(cx.ui().radius(side / 2.0))),
                )
                .child(link(id, credit.url.clone()).child(credit.name.clone()))
        };
        let text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(4.0))
            .children(data.provider.clone().map(|p| div().type_scale(Type::Small).text_color(muted).child(p)))
            .children(data.author.as_ref().map(|a| credit("author", a, 20.0).type_scale(Type::Label)))
            .children(data.title.clone().map(|title| {
                let linked = data.url.is_some();
                link("title", data.url.clone())
                    .type_scale(Type::Title)
                    .when(linked, |d| d.text_color(color(ColorRole::PRIMARY)))
                    .child(RichText::new("title-text", title, self.resolver.clone()))
            }))
            .children(data.description.as_ref().map(|d| render("description", d, &self.resolver, None)));

        // Consecutive inline fields share rows of three.
        let mut rows: Vec<Vec<usize>> = Vec::new();
        for (i, field) in data.fields.iter().enumerate() {
            match rows.last_mut() {
                Some(row) if field.inline && row.len() < 3 && data.fields[row[0]].inline => row.push(i),
                _ => rows.push(vec![i]),
            }
        }
        let fields = rows.into_iter().map(|row| {
            div().flex().w_full().gap(px(12.0)).children(row.into_iter().map(|i| {
                let field = &data.fields[i];
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(RichText::new(
                        ("field-name", i),
                        field.name.clone(),
                        self.resolver.clone(),
                    )))
                    .child(render(("field", i), &field.value, &self.resolver, None))
            }))
        });
        let thumbnail = data.thumbnail.clone().map(|t| {
            let area = fitted(t.dimensions, (72.0, 72.0));
            Picture::new("thumbnail", t.source, area).radius(cx.ui().radius(8.0))
        });
        let max_image = (CARD_WIDTH - 2.0 * m.padding, 280.0);
        let image = data.image.clone().map(|item| {
            let area = fitted(item.dimensions, max_image);
            Tile { index: 0, item, area, more: 0, actions: self.image }
        });
        let footer = data.footer.as_ref().map(|f| credit("footer", f, 16.0).type_scale(Type::Small).text_color(muted));
        div()
            .id(self.id)
            .flex()
            .w_full()
            .max_w(px(CARD_WIDTH))
            .rounded(cx.ui().radius(8.0))
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .type_scale(Type::Body)
            .text_color(color(ColorRole::ON_SURFACE))
            .child(div().flex_none().w(px(4.0)).bg(accent))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.0))
                    .px(px(m.padding * 0.85))
                    .py(px(m.gap * 1.1))
                    .child(div().flex().gap(px(12.0)).child(text).children(thumbnail))
                    .children(fields)
                    .children(image)
                    .children(footer),
            )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PollAnswer {
    pub text: Inline,
    /// A Unicode emoji.
    pub emoji: Option<SharedString>,
    pub votes: u32,
    /// Voted for by the user or, before voting, selected.
    pub chosen: bool,
}

/// A poll. The application keeps the selection and sends the vote.
#[derive(IntoElement)]
pub struct Poll {
    id: ElementId,
    question: Inline,
    answers: Vec<PollAnswer>,
    resolver: Rc<dyn TextResolver>,
    multiple: bool,
    /// Results are shown instead of being asked for.
    answered: bool,
    /// Remaining time, or the date it ended.
    detail: SharedString,
    ended: bool,
    on_select: Option<OnIndex>,
    on_vote: Option<OnClick>,
}

impl Poll {
    pub fn new(
        id: impl Into<ElementId>,
        question: Inline,
        answers: Vec<PollAnswer>,
        detail: impl Into<SharedString>,
        resolver: Rc<dyn TextResolver>,
    ) -> Self {
        Self {
            id: id.into(),
            question,
            answers,
            resolver,
            multiple: false,
            answered: false,
            detail: detail.into(),
            ended: false,
            on_select: None,
            on_vote: None,
        }
    }

    pub fn multiple(mut self, multiple: bool) -> Self {
        self.multiple = multiple;
        self
    }

    pub fn answered(mut self, answered: bool) -> Self {
        self.answered = answered;
        self
    }

    pub fn ended(mut self, ended: bool) -> Self {
        self.ended = ended;
        self
    }

    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }

    pub fn on_vote(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_vote = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Poll {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let results = self.answered || self.ended;
        let total: u32 = self.answers.iter().map(|a| a.votes).sum();
        let best = self.answers.iter().map(|a| a.votes).max().unwrap_or(0);
        let can_vote = !results && self.answers.iter().any(|a| a.chosen);
        let radius = cx.ui().radius(8.0);
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let answers: Vec<_> = self
            .answers
            .into_iter()
            .enumerate()
            .map(|(i, answer)| {
                let share = if total == 0 { 0.0 } else { answer.votes as f32 / total as f32 };
                let won = self.ended && best > 0 && answer.votes == best;
                let filled =
                    if answer.chosen || won { ColorRole::PRIMARY_CONTAINER } else { ColorRole::SECONDARY_CONTAINER };
                let bar = results.then(|| {
                    div().absolute().left_0().top_0().h_full().w(relative(share)).rounded(radius).bg(color(filled))
                });
                let check = (!results || answer.chosen).then(|| {
                    let mark = div().flex_none().size(px(m.icon_small));
                    if answer.chosen {
                        mark.text_color(color(ColorRole::PRIMARY)).child(icon(Glyph::CheckCircle, px(m.icon_small)))
                    } else {
                        mark.p(px(m.icon_small * 0.1))
                            .child(div().size_full().rounded_full().border_2().border_color(color(ColorRole::OUTLINE)))
                    }
                });
                div()
                    .id(("answer", i))
                    .role(if self.multiple { Role::CheckBox } else { Role::RadioButton })
                    .aria_label(answer.text.text.clone())
                    .aria_toggled(answer.chosen.into())
                    .relative()
                    .flex()
                    .items_center()
                    .w_full()
                    .min_h(px(m.list_row))
                    .gap(px(m.gap))
                    .px(px(m.gap * 1.25))
                    .py(px(4.0))
                    .rounded(radius)
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                    .children(bar)
                    .children(answer.emoji.map(|e| emoji_glyph(e, m.icon * 1.1, cx).relative()))
                    .child(div().relative().flex_1().min_w_0().type_scale(Type::Label).child(RichText::new(
                        "text",
                        answer.text,
                        self.resolver.clone(),
                    )))
                    .when(results, |d| {
                        d.child(
                            div()
                                .relative()
                                .flex()
                                .flex_none()
                                .gap(px(6.0))
                                .type_scale(Type::Small)
                                .child(div().text_color(muted).child(cx.tr(Label::Votes(answer.votes))))
                                .child(cx.tr(Label::Percent((share * 100.0).round() as u8))),
                        )
                    })
                    .children(check.map(|c| c.relative()))
                    .when_some(self.on_select.clone().filter(|_| !results), |d, f| {
                        d.tab_index(0)
                            .states(Some(ColorRole::SURFACE_CONTAINER_HIGHEST), ColorRole::ON_SURFACE)
                            .on_click(move |_, window, cx| f(i, window, cx))
                    })
            })
            .collect();
        let status = if self.ended { cx.tr(Label::PollEnded) } else { self.detail.clone() };
        let vote = (!results).then(|| {
            crate::controls::button("vote", cx.tr(Label::Vote), crate::controls::Emphasis::Filled, cx)
                .disabled(!can_vote)
                .when_some(self.on_vote, |b, f| b.on_click(f))
        });
        div()
            .id(self.id)
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(CARD_WIDTH))
            .gap(px(m.gap))
            .p(px(m.padding))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER))
            .child(div().type_scale(Type::Title).child(RichText::new("question", self.question, self.resolver.clone())))
            .when(self.multiple && !results, |d| {
                d.child(div().type_scale(Type::Small).text_color(muted).child(cx.tr(Label::PollSelectSeveral)))
            })
            .children(answers)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .type_scale(Type::Small)
                    .text_color(muted)
                    .child(div().min_w_0().child(format!("{} · {status}", cx.tr(Label::Votes(total)))))
                    .children(vote),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Glyph, fitted, glyph_for, grid_rows};
    use gpui_kit::{px, size};

    #[test]
    fn grids_hold_every_image() {
        for count in 1..=10 {
            let rows = grid_rows(count);
            assert_eq!(rows.iter().sum::<usize>(), count);
            assert!(rows.iter().all(|r| (1..=3).contains(r)), "{rows:?}");
        }
        assert_eq!(grid_rows(5), [2, 3]);
        assert_eq!(grid_rows(7), [2, 2, 3]);
    }

    #[test]
    fn images_are_never_enlarged() {
        assert_eq!(fitted(Some((100, 50)), (400.0, 300.0)), size(px(100.0), px(50.0)));
        assert_eq!(fitted(Some((4000, 1000)), (400.0, 300.0)), size(px(400.0), px(100.0)));
        assert_eq!(fitted(Some((0, 10)), (400.0, 300.0)), size(px(400.0), px(300.0)));
        assert_eq!(fitted(Some((1, 100_000)), (400.0, 300.0)), size(px(1.0), px(300.0)));
    }

    #[test]
    fn files_get_an_icon() {
        assert_eq!(glyph_for("A.B.RS"), Glyph::Code);
        assert_eq!(glyph_for("noextension"), Glyph::File);
    }
}
