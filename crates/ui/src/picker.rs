//! Pickers of emoji, GIFs and stickers. Only the visible rows exist.

use crate::base::{IconBtn, OnIndex, emoji_glyph, floating};
use crate::composer::LOCKED;
use crate::controls::SearchBox;
use crate::emoji::{self, Group};
use crate::icons::{Glyph, icon};
use crate::media::{Fit, Picture, Source};
use crate::strings::Label;
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, tint};
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::tokens::state;
use std::ops::Range;
use std::rc::Rc;

/// Results shown for a search; nobody reads further.
const MAX_RESULTS: usize = 240;
/// Emoji per row, as in Discord.
const COLUMNS: usize = 9;

/// An emoji uploaded to a guild.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomEmoji {
    pub id: u64,
    pub name: SharedString,
    pub image: Source,
    /// Why it cannot be used here: shown faded.
    pub locked: Option<SharedString>,
}

/// The emoji of a guild.
#[derive(Clone, Debug, PartialEq)]
pub struct EmojiSection {
    pub title: SharedString,
    pub icon: Option<Source>,
    pub emoji: Vec<CustomEmoji>,
}

/// What was chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum EmojiChoice {
    /// With its skin tone.
    Unicode(SharedString),
    Custom(CustomEmoji),
}

#[derive(Clone, Debug, PartialEq)]
pub enum EmojiPickerEvent {
    /// `keep_open` when Shift was held.
    Pick {
        choice: EmojiChoice,
        keep_open: bool,
    },
    ToneChanged(u8),
}

/// An emoji by its place, so that building the rows copies nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cell {
    Unicode(emoji::Emoji),
    Custom(u16, u16),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Recent,
    Custom(usize),
    Group(Group),
    Results,
}

enum Row {
    Title(Section),
    /// Range in `cells`.
    Cells(Range<usize>),
}

/// The emoji picker, with a search field that has the focus.
pub struct EmojiPicker {
    query: Entity<InputState>,
    custom: Vec<EmojiSection>,
    recent: Vec<EmojiChoice>,
    tone: u8,
    cells: Vec<Cell>,
    rows: Vec<Row>,
    selected: usize,
    scroll: UniformListScrollHandle,
    choosing_tone: bool,
    _query_changed: Subscription,
}

impl EventEmitter<EmojiPickerEvent> for EmojiPicker {}

impl EmojiPicker {
    /// `recent` holds the most used first; `tone` goes from 0 (none) to 5.
    pub fn new(
        custom: Vec<EmojiSection>,
        recent: Vec<EmojiChoice>,
        tone: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = cx.tr(Label::SearchEmoji);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let changed =
            cx.subscribe_in(&query, window, |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.selected = 0;
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    this.rebuild(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } => this.pick(this.selected, *shift, window, cx),
                _ => {}
            });
        query.update(cx, |query, cx| query.focus(window, cx));
        let mut this = Self {
            query,
            custom,
            recent,
            tone: tone.min(5),
            cells: Vec::new(),
            rows: Vec::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            choosing_tone: false,
            _query_changed: changed,
        };
        this.rebuild(cx);
        this
    }

    /// Side of a cell, and height of every row.
    fn cell(cx: &App) -> f32 {
        (cx.ui().metrics().touch_target * 1.2).clamp(28.0, 52.0)
    }

    fn rebuild(&mut self, cx: &App) {
        let query = self.query.read(cx).value();
        let query = query.trim();
        let mut sections: Vec<(Section, Vec<Cell>)> = Vec::new();
        let customs = |keep: &dyn Fn(&str) -> bool, section: usize, custom: &EmojiSection| -> Vec<Cell> {
            custom
                .emoji
                .iter()
                .enumerate()
                .filter(|(_, e)| keep(&e.name))
                .filter_map(|(i, _)| Some(Cell::Custom(section.try_into().ok()?, i.try_into().ok()?)))
                .collect()
        };
        if query.is_empty() {
            let recent = self.recent.iter().filter_map(|choice| self.find(choice)).collect();
            sections.push((Section::Recent, recent));
            for (i, custom) in self.custom.iter().enumerate() {
                sections.push((Section::Custom(i), customs(&|_| true, i, custom)));
            }
            for group in Group::ALL {
                let cells = emoji::all().iter().filter(|e| e.group() == group).map(|e| Cell::Unicode(*e)).collect();
                sections.push((Section::Group(group), cells));
            }
        } else {
            let lower = query.trim_matches(':').to_lowercase();
            let mut found: Vec<Cell> = Vec::new();
            for (i, custom) in self.custom.iter().enumerate() {
                found.extend(customs(&|name| name.to_lowercase().contains(&lower), i, custom));
            }
            let lang = cx.ui().strings().lang();
            found.extend(emoji::search(query, lang, MAX_RESULTS).into_iter().map(Cell::Unicode));
            found.truncate(MAX_RESULTS);
            sections.push((Section::Results, found));
        }
        self.cells.clear();
        self.rows.clear();
        for (section, cells) in sections {
            if cells.is_empty() {
                continue;
            }
            self.rows.push(Row::Title(section));
            let start = self.cells.len();
            self.cells.extend(cells);
            let end = self.cells.len();
            self.rows.extend((start..end).step_by(COLUMNS).map(|i| Row::Cells(i..(i + COLUMNS).min(end))));
        }
    }

    fn find(&self, choice: &EmojiChoice) -> Option<Cell> {
        match choice {
            EmojiChoice::Unicode(glyph) => emoji::by_glyph(glyph).map(Cell::Unicode),
            EmojiChoice::Custom(wanted) => self.custom.iter().enumerate().find_map(|(i, section)| {
                let j = section.emoji.iter().position(|e| e.id == wanted.id)?;
                Some(Cell::Custom(i.try_into().ok()?, j.try_into().ok()?))
            }),
        }
    }

    fn custom(&self, section: u16, index: u16) -> Option<&CustomEmoji> {
        self.custom.get(usize::from(section))?.emoji.get(usize::from(index))
    }

    fn pick(&mut self, index: usize, keep_open: bool, _: &mut Window, cx: &mut Context<Self>) {
        let choice = match self.cells.get(index) {
            Some(Cell::Unicode(emoji)) => EmojiChoice::Unicode(emoji.with_tone(self.tone).into()),
            Some(Cell::Custom(section, i)) => match self.custom(*section, *i) {
                Some(emoji) if emoji.locked.is_none() => EmojiChoice::Custom(emoji.clone()),
                _ => return,
            },
            None => return,
        };
        cx.emit(EmojiPickerEvent::Pick { choice, keep_open });
    }

    fn row_of(&self, cell: usize) -> Option<usize> {
        self.rows.iter().position(|row| matches!(row, Row::Cells(range) if range.contains(&cell)))
    }

    /// Up and down change row; left and right only when they would not move in the query.
    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let empty = self.query.read(cx).value().is_empty();
        let last = self.cells.len().saturating_sub(1);
        let vertical = |down: bool| {
            let row = self.row_of(self.selected)?;
            let Row::Cells(current) = &self.rows[row] else { return None };
            let column = self.selected - current.start;
            let target = if down {
                self.rows[row + 1..].iter().find_map(|r| if let Row::Cells(c) = r { Some(c) } else { None })
            } else {
                self.rows[..row].iter().rev().find_map(|r| if let Row::Cells(c) = r { Some(c) } else { None })
            }?;
            Some((target.start + column).min(target.end - 1))
        };
        let selected = match event.keystroke.key.as_str() {
            "down" => vertical(true),
            "up" => vertical(false),
            "right" if empty => Some((self.selected + 1).min(last)),
            "left" if empty => Some(self.selected.saturating_sub(1)),
            _ => return,
        };
        cx.stop_propagation();
        if let Some(selected) = selected {
            self.selected = selected;
            if let Some(row) = self.row_of(selected) {
                self.scroll.scroll_to_item(row, ScrollStrategy::Center);
            }
            cx.notify();
        }
    }

    fn title(&self, section: Section, cx: &App) -> SharedString {
        match section {
            Section::Recent => cx.tr(Label::FrequentlyUsed),
            Section::Custom(i) => self.custom[i].title.clone(),
            Section::Group(group) => cx.tr(Label::EmojiGroup(group)),
            Section::Results => cx.tr(Label::Results(self.cells.len() as u32)),
        }
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let side = Self::cell(cx);
        let row = match &self.rows[index] {
            Row::Title(section) => {
                return div()
                    .flex()
                    .items_end()
                    .h(px(side))
                    .px(px(6.0))
                    .pb(px(6.0))
                    .type_scale(Type::Small)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(div().truncate().child(self.title(*section, cx)))
                    .into_any_element();
            }
            Row::Cells(range) => range.clone(),
        };
        let image = side * 0.72;
        let cells = row.map(|i| {
            let (face, locked, name) = match self.cells[i] {
                Cell::Unicode(emoji) => (
                    emoji_glyph(emoji.with_tone(self.tone), image, cx).into_any_element(),
                    None,
                    SharedString::from(emoji.name(cx.ui().strings().lang())),
                ),
                Cell::Custom(section, j) => match self.custom(section, j) {
                    Some(custom) => (
                        Picture::square("image", custom.image.clone(), image).fit(Fit::Contain).into_any_element(),
                        custom.locked.clone(),
                        custom.name.clone(),
                    ),
                    None => return div().into_any_element(),
                },
            };
            div()
                .id(("emoji", i))
                .role(Role::ListBoxOption)
                .aria_label(name)
                .aria_selected(i == self.selected)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(side))
                .rounded(cx.ui().radius(8.0))
                .when(locked.is_none(), |d| d.cursor_pointer())
                .when_some(locked, |d, why| {
                    d.opacity(LOCKED).aria_description(why.clone()).tooltip(crate::base::tip(why))
                })
                .when(i == self.selected, |d| d.bg(tint(ColorRole::ON_SURFACE, state::PRESS)))
                .active(|s| s.bg(tint(ColorRole::PRIMARY, state::DRAG)))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered && this.selected != i {
                        this.selected = i;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.pick(i, event.modifiers().shift, window, cx);
                }))
                .child(face)
                .into_any_element()
        });
        div().flex().h(px(side)).children(cells).into_any_element()
    }

    /// Jumps to each section.
    fn shortcuts(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let m = *cx.ui().metrics();
        let side = m.touch_target.min(36.0);
        let buttons: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(row, r)| if let Row::Title(section) = r { Some((row, *section)) } else { None })
            .map(|(row, section)| {
                let title = self.title(section, cx);
                let jump = cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.scroll.scroll_to_item(row, ScrollStrategy::Top);
                    cx.notify();
                });
                let glyph = match section {
                    Section::Recent => Glyph::Schedule,
                    Section::Results => Glyph::Search,
                    Section::Group(group) => group_glyph(group),
                    Section::Custom(i) => {
                        let face = match &self.custom[i].icon {
                            Some(source) => Picture::square("icon", source.clone(), side - 10.0)
                                .radius(cx.ui().radius((side - 10.0) * 0.3))
                                .into_any_element(),
                            None => crate::avatar::Avatar::new("icon", title.clone(), side - 10.0)
                                .letters(1)
                                .into_any_element(),
                        };
                        return div()
                            .id(("section", row))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(side))
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, state::HOVER)))
                            .tooltip(crate::base::tip(title))
                            .child(face)
                            .on_click(jump)
                            .into_any_element();
                    }
                };
                IconBtn::new(("section", row), glyph, title)
                    .size(side)
                    .icon_size(m.icon_small)
                    .on_click(jump)
                    .into_any_element()
            })
            .collect();
        div().id("sections").flex().flex_none().w_full().overflow_x_scroll().children(buttons)
    }

    /// Name of the selected emoji, and the skin tone.
    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let m = *cx.ui().metrics();
        let lang = cx.ui().strings().lang();
        let (name, code) = match self.cells.get(self.selected) {
            Some(Cell::Unicode(e)) => (e.name(lang).into(), format!(":{}:", e.shortcode())),
            Some(Cell::Custom(s, i)) => {
                let said =
                    |c: &CustomEmoji| c.locked.as_ref().map_or_else(|| format!(":{}:", c.name), |w| w.to_string());
                self.custom(*s, *i).map(|c| (c.name.clone(), said(c))).unwrap_or_default()
            }
            None => (SharedString::default(), String::new()),
        };
        let tones = (0..=5u8).filter(|t| self.choosing_tone || *t == self.tone).map(|tone| {
            let wave = emoji::by_shortcode("wave").map(|e| e.with_tone(tone)).unwrap_or_default();
            div()
                .id(("tone", usize::from(tone)))
                .role(Role::Button)
                .aria_label(cx.tr(Label::SkinTone(tone)))
                .tab_index(0)
                .flex_none()
                .px(px(3.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, state::HOVER)))
                .focus_visible(|s| s.shadow(crate::base::focus_ring()))
                .tooltip(crate::base::tip(cx.tr(Label::SkinTone(tone))))
                .child(emoji_glyph(wave, m.icon * 1.2, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.choosing_tone && this.tone != tone {
                        this.tone = tone;
                        cx.emit(EmojiPickerEvent::ToneChanged(tone));
                    }
                    this.choosing_tone = !this.choosing_tone;
                    cx.notify();
                }))
        });
        let tones: Vec<_> = tones.collect();
        div()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(m.list_row.max(32.0)))
            .px(px(6.0))
            .gap(px(m.gap))
            .type_scale(Type::Small)
            .child(div().min_w_0().truncate().child(name))
            .child(div().flex_1().min_w_0().truncate().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(code))
            .children(tones)
    }
}

fn group_glyph(group: Group) -> Glyph {
    match group {
        Group::Smileys => Glyph::Smileys,
        Group::People => Glyph::HandWave,
        Group::Nature => Glyph::Nature,
        Group::Food => Glyph::Food,
        Group::Travel => Glyph::Travel,
        Group::Activities => Glyph::Activities,
        Group::Objects => Glyph::Objects,
        Group::Symbols => Glyph::Symbols,
        Group::Flags => Glyph::Flags,
    }
}

impl Focusable for EmojiPicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.read(cx).focus_handle(cx)
    }
}

impl Render for EmojiPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let side = Self::cell(cx);
        let count = self.rows.len();
        let grid = uniform_list(
            "grid",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.row(i, cx)).collect::<Vec<_>>()),
        )
        .track_scroll(&self.scroll)
        .size_full();
        div()
            .flex()
            .flex_col()
            .w(px(side * COLUMNS as f32))
            .h_full()
            .gap(px(6.0))
            .capture_key_down(cx.listener(Self::on_key))
            .child(SearchBox::new("query", &self.query))
            .child(self.shortcuts(cx))
            .child(div().flex_1().min_h_0().map(|d| if count == 0 { d.child(no_results(cx)) } else { d.child(grid) }))
            .child(self.footer(cx))
    }
}

fn no_results(cx: &App) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .size_full()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
        .type_scale(Type::Body)
        .child(icon(Glyph::Search, px(32.0)))
        .child(cx.tr(Label::NoResults))
}

/// A GIF or a sticker.
#[derive(Clone, Debug, PartialEq)]
pub struct TileItem {
    pub image: Source,
    pub label: SharedString,
    pub favourite: bool,
    /// Why it cannot be used here: shown faded.
    pub locked: Option<SharedString>,
}

/// Grid of images of the same size: GIFs (cropped) or stickers (whole).
#[derive(IntoElement)]
pub struct TileGrid {
    id: ElementId,
    items: Rc<Vec<TileItem>>,
    columns: usize,
    tile: Size<Pixels>,
    fit: Fit,
    scroll: UniformListScrollHandle,
    on_pick: OnIndex,
    on_favourite: Option<OnIndex>,
    on_end: Option<crate::base::OnAction>,
}

impl TileGrid {
    /// `scroll` must be kept by the caller from one frame to the next.
    pub fn new(
        id: impl Into<ElementId>,
        items: Rc<Vec<TileItem>>,
        (columns, tile, fit): (usize, Size<Pixels>, Fit),
        scroll: &UniformListScrollHandle,
        on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            items,
            columns: columns.max(1),
            tile,
            fit,
            scroll: scroll.clone(),
            on_pick: Rc::new(on_pick),
            on_favourite: None,
            on_end: None,
        }
    }

    /// Called when the last row is about to be seen, to add more.
    pub fn on_end(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_end = Some(Rc::new(f));
        self
    }

    /// Shows a star on hover, and on favourites.
    pub fn on_favourite(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_favourite = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for TileGrid {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        const GAP: f32 = 6.0;
        if self.items.is_empty() {
            return no_results(cx).into_any_element();
        }
        let rows = self.items.len().div_ceil(self.columns);
        uniform_list(self.id, rows, move |range, window, cx| {
            let radius = cx.ui().radius(10.0);
            if let Some(more) = self.on_end.clone().filter(|_| range.end + 1 >= rows) {
                window.defer(cx, move |window, cx| more(window, cx));
            }
            range
                .map(|row| {
                    let start = row * self.columns;
                    let tiles = (start..(start + self.columns).min(self.items.len())).map(|i| {
                        let item = &self.items[i];
                        let on_pick = self.on_pick.clone();
                        let group = SharedString::from("tile");
                        let star = self.on_favourite.clone().map(|f| {
                            let glyph = if item.favourite { Glyph::StarFill } else { Glyph::Star };
                            div()
                                .id("star")
                                .absolute()
                                .top(px(4.0))
                                .right(px(4.0))
                                .p(px(3.0))
                                .rounded_full()
                                .bg(tint(ColorRole::SCRIM, 0.55))
                                .text_color(white())
                                .when(!item.favourite, |d| d.invisible().group_hover(group.clone(), |s| s.visible()))
                                .child(icon(glyph, px(16.0)))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    f(i, window, cx);
                                })
                        });
                        div()
                            .id(("tile", i))
                            .group(group)
                            .role(Role::Button)
                            .aria_label(item.label.clone())
                            .relative()
                            .flex_none()
                            .w(self.tile.width)
                            .h(self.tile.height)
                            .rounded(radius)
                            .p(px(2.0))
                            .child(
                                Picture::new(
                                    "image",
                                    item.image.clone(),
                                    size(self.tile.width - px(4.0), self.tile.height - px(4.0)),
                                )
                                .fit(self.fit)
                                .radius(radius),
                            )
                            .children(star)
                            .map(|d| match item.locked.clone() {
                                Some(why) => {
                                    d.opacity(LOCKED).aria_description(why.clone()).tooltip(crate::base::tip(why))
                                }
                                None => d
                                    .tab_index(0)
                                    .cursor_pointer()
                                    .hover(|s| s.shadow(crate::base::focus_ring()))
                                    .focus_visible(|s| s.shadow(crate::base::focus_ring()))
                                    .on_click(move |_, window, cx| on_pick(i, window, cx)),
                            })
                    });
                    div().flex().gap(px(GAP)).pb(px(GAP)).children(tiles)
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
        .size_full()
        .into_any_element()
    }
}

/// The floating frame around a picker, with its pages as tabs.
#[derive(IntoElement)]
pub struct PickerFrame {
    id: ElementId,
    pages: Vec<(SharedString, Glyph)>,
    selected: usize,
    size: Size<Pixels>,
    children: Vec<AnyElement>,
    on_page: Option<OnIndex>,
}

impl PickerFrame {
    pub fn new(id: impl Into<ElementId>, size: Size<Pixels>) -> Self {
        Self { id: id.into(), pages: Vec::new(), selected: 0, size, children: Vec::new(), on_page: None }
    }

    pub fn pages(
        mut self,
        pages: Vec<(SharedString, Glyph)>,
        selected: usize,
        on_page: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.pages = pages;
        self.selected = selected;
        self.on_page = Some(Rc::new(on_page));
        self
    }
}

impl ParentElement for PickerFrame {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for PickerFrame {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        use crate::base::StatesExt;
        let m = *cx.ui().metrics();
        let tabs: Vec<_> = self
            .pages
            .into_iter()
            .enumerate()
            .map(|(i, (label, glyph))| {
                let selected = i == self.selected;
                let container = selected.then_some(ColorRole::SECONDARY_CONTAINER);
                let content = if selected { ColorRole::ON_SECONDARY_CONTAINER } else { ColorRole::ON_SURFACE_VARIANT };
                div()
                    .id(("page", i))
                    .role(Role::Tab)
                    .aria_label(label.clone())
                    .aria_selected(selected)
                    .tab_index(0)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(m.touch_target))
                    .px(px(m.gap * 1.5))
                    .rounded_full()
                    .when_some(container, |d, c| d.bg(color(c)))
                    .text_color(color(content))
                    .type_scale(Type::Label)
                    .states(container, content)
                    .child(icon(glyph, px(m.icon_small)))
                    .child(label)
                    .when_some(self.on_page.clone(), |d, f| d.on_click(move |_, window, cx| f(i, window, cx)))
            })
            .collect();
        floating(cx.ui().radius(16.0))
            .id(self.id)
            .occlude()
            .flex()
            .flex_col()
            .w(self.size.width)
            .h(self.size.height)
            .p(px(m.gap * 1.25))
            .gap(px(m.gap))
            .when(!tabs.is_empty(), |d| d.child(div().flex().flex_none().gap(px(4.0)).children(tabs)))
            .child(div().flex().flex_col().flex_1().min_h_0().items_center().children(self.children))
    }
}

/// Size of a [`PickerFrame`] that holds an [`EmojiPicker`].
pub fn emoji_picker_size(cx: &App) -> Size<Pixels> {
    let side = EmojiPicker::cell(cx);
    size(px(side * COLUMNS as f32 + cx.ui().metrics().gap * 2.5), px(side * 11.0 + 40.0))
}

#[cfg(test)]
mod tests {
    use super::{CustomEmoji, EmojiChoice, EmojiPicker, EmojiPickerEvent, EmojiSection};
    use crate::{Media, Strings};
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;

    type Picks = Rc<RefCell<Vec<EmojiPickerEvent>>>;

    fn open(cx: &mut TestAppContext) -> (Entity<EmojiPicker>, Picks, &mut VisualTestContext) {
        cx.update(|cx| {
            crate::init(Default::default(), Default::default(), Strings::keys(), cx);
            Media::init(gpui_kit::http_client::FakeHttpClient::with_404_response(), 1 << 20, Default::default(), cx);
        });
        let emoji = |id, name: &'static str, locked: bool| CustomEmoji {
            id,
            name: name.into(),
            image: "https://pictures.test/emoji".into(),
            locked: locked.then(|| "needs a role".into()),
        };
        let section = EmojiSection {
            title: "Guild".into(),
            icon: None,
            emoji: vec![emoji(1, "party_cat", false), emoji(2, "secret", true)],
        };
        let (picker, cx) = cx.add_window_view(|window, cx| EmojiPicker::new(vec![section], Vec::new(), 2, window, cx));
        let picks = Picks::default();
        let kept = picks.clone();
        cx.update(|_, cx| cx.subscribe(&picker, move |_, event, _| kept.borrow_mut().push(event.clone())).detach());
        cx.run_until_parked();
        (picker, picks, cx)
    }

    fn pick(choice: EmojiChoice) -> EmojiPickerEvent {
        EmojiPickerEvent::Pick { choice, keep_open: false }
    }

    #[gpui_kit::test]
    fn typing_then_enter_picks_the_best_match(cx: &mut TestAppContext) {
        let (_, picks, cx) = open(cx);
        cx.simulate_input("thumbsup");
        cx.simulate_keystrokes("enter");
        assert_eq!(*picks.borrow(), [pick(EmojiChoice::Unicode("👍🏼".into()))], "with the skin tone");
    }

    #[gpui_kit::test]
    fn custom_emoji_come_first_and_locked_ones_do_nothing(cx: &mut TestAppContext) {
        let (picker, picks, cx) = open(cx);
        cx.simulate_input("party");
        cx.simulate_keystrokes("enter");
        assert!(
            matches!(&picks.borrow()[..], [EmojiPickerEvent::Pick { choice: EmojiChoice::Custom(e), .. }] if e.id == 1)
        );
        picks.borrow_mut().clear();
        let clear = picker.read_with(cx, |p, _| p.query.clone());
        cx.update(|window, cx| clear.update(cx, |query, cx| query.replace_all("secret", window, cx)));
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        assert!(picks.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn arrows_move_by_rows(cx: &mut TestAppContext) {
        let (picker, _, cx) = open(cx);
        // Two custom emoji, then rows of nine smileys.
        for (key, expected) in [("down", 2), ("right", 3), ("down", 12), ("up", 3), ("up", 1), ("left", 0), ("up", 0)] {
            cx.simulate_keystrokes(key);
            assert_eq!(picker.read_with(cx, |p, _| p.selected), expected, "{key}");
        }
    }
}
