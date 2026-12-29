//! Larger pieces: settings, search, empty states, placeholders.

use crate::base::{IconBtn, OnAction, OnClick, StatesExt};
use crate::channels::section_title;
use crate::controls::SearchBox;
use crate::icons::{Glyph, icon};
use crate::strings::Label;
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, text_px};
use gpui_kit::base::input::InputState;
use gpui_kit::{prelude::*, *};
use std::rc::Rc;

type OnEntry = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

/// An entry of the settings' navigation.
#[derive(Clone, Debug, PartialEq)]
pub struct NavEntry {
    pub key: SharedString,
    pub label: SharedString,
    pub glyph: Glyph,
    pub danger: bool,
}

impl NavEntry {
    pub fn new(key: impl Into<SharedString>, label: impl Into<SharedString>, glyph: Glyph) -> Self {
        Self { key: key.into(), label: label.into(), glyph, danger: false }
    }

    /// In red, for what cannot be undone.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

/// Full-window settings: categories on the left, content in the middle, a close
/// button on the right. Children are the content.
#[derive(IntoElement)]
pub struct SettingsPage {
    id: ElementId,
    title: SharedString,
    sections: Vec<(Option<SharedString>, Vec<NavEntry>)>,
    selected: SharedString,
    /// Shows either the categories or the content, for narrow windows.
    narrow: Option<bool>,
    scroll: ScrollHandle,
    children: Vec<AnyElement>,
    fills: bool,
    on_select: OnEntry,
    on_close: OnAction,
    on_back: Option<OnClick>,
}

impl SettingsPage {
    /// `scroll` must be kept by the caller from one frame to the next.
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        selected: impl Into<SharedString>,
        scroll: &ScrollHandle,
        on_select: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
        on_close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            sections: Vec::new(),
            selected: selected.into(),
            narrow: None,
            scroll: scroll.clone(),
            children: Vec::new(),
            fills: false,
            on_select: Rc::new(on_select),
            on_close: Rc::new(on_close),
            on_back: None,
        }
    }

    pub fn section(mut self, title: Option<SharedString>, entries: Vec<NavEntry>) -> Self {
        self.sections.push((title, entries));
        self
    }

    /// Gives the content the height of the window instead of scrolling it, for
    /// long lists that scroll by themselves.
    pub fn fills(mut self, fills: bool) -> Self {
        self.fills = fills;
        self
    }

    /// One column: the content when `content`, otherwise the categories.
    pub fn narrow(mut self, content: bool, on_back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.narrow = Some(content);
        self.on_back = Some(Box::new(on_back));
        self
    }
}

impl ParentElement for SettingsPage {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SettingsPage {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let row = m.list_row.min(44.0);
        let mut nav = div()
            .id("categories")
            .role(Role::Navigation)
            .flex()
            .flex_col()
            .flex_none()
            .h_full()
            .gap(px(2.0))
            .overflow_y_scroll()
            .p(px(m.padding))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .map(|d| if self.narrow.is_some() { d.w_full() } else { d.w(px(m.sidebar_width)) });
        let leave = |close: OnAction| {
            IconBtn::new("close", Glyph::Close, cx.tr(Label::Close))
                .tone(crate::base::Tone::Tonal)
                .on_click(move |_, window, cx| close(window, cx))
        };
        if self.narrow == Some(false) {
            // The button of the content is not there.
            nav = nav.child(div().flex().flex_none().justify_end().child(leave(self.on_close.clone())));
        }
        for (title, entries) in self.sections {
            if let Some(title) = title {
                nav = nav.child(section_title(title, cx));
            }
            for entry in entries {
                let selected = entry.key == self.selected && self.narrow.is_none();
                let container = selected.then_some(ColorRole::SECONDARY_CONTAINER);
                let content = match (selected, entry.danger) {
                    (true, _) => ColorRole::ON_SECONDARY_CONTAINER,
                    (_, true) => ColorRole::ERROR,
                    _ => ColorRole::ON_SURFACE_VARIANT,
                };
                let on_select = self.on_select.clone();
                let key = entry.key.clone();
                nav = nav.child(
                    div()
                        .id(ElementId::Name(entry.key))
                        .role(Role::Link)
                        .aria_label(entry.label.clone())
                        .aria_selected(selected)
                        .tab_index(0)
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(px(row))
                        .px(px(m.gap * 1.5))
                        .gap(px(m.gap * 1.25))
                        .rounded(cx.ui().radius(row / 2.0))
                        .when_some(container, |d, c| d.bg(color(c)))
                        .text_color(color(content))
                        .type_scale(Type::Label)
                        .states(container, content)
                        .child(icon(entry.glyph, px(m.icon_small)))
                        .child(div().truncate().child(entry.label))
                        .on_click(move |_, window, cx| on_select(&key, window, cx)),
                );
            }
        }
        let content = div()
            .id("content")
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .justify_center()
            // Stretched, the column would hide what goes beyond the window.
            .when(!self.fills, |d| d.items_start().overflow_y_scroll().track_scroll(&self.scroll))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .map(|d| if self.fills { d.max_w(px(960.0)).h_full() } else { d.max_w(px(760.0)).h_auto() })
                    .p(px(m.padding * 1.5))
                    .gap(px(m.padding))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(m.gap))
                            .children(
                                self.on_back
                                    .filter(|_| self.narrow == Some(true))
                                    .map(|f| IconBtn::new("back", Glyph::ArrowBack, cx.tr(Label::Close)).on_click(f)),
                            )
                            .child(div().flex_1().min_w_0().type_scale(Type::Headline).child(self.title))
                            .child(leave(self.on_close.clone())),
                    )
                    .children(self.children),
            );
        let escape = self.on_close;
        div()
            .id(self.id)
            .flex()
            .size_full()
            .bg(color(ColorRole::SURFACE))
            .text_color(color(ColorRole::ON_SURFACE))
            .on_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    escape(window, cx);
                }
            })
            .when(self.narrow != Some(true), |d| d.child(nav))
            .when(self.narrow != Some(false), |d| d.child(content))
    }
}

/// Settings that go together, on one card. Children are usually [`SettingRow`]s.
pub fn setting_group(title: Option<SharedString>, rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    let m = cx.ui().metrics();
    let mut card = div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(cx.ui().radius(16.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
        .px(px(m.padding))
        .py(px(m.gap * 0.5));
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            card = card.child(div().h(px(1.0)).w_full().bg(color(ColorRole::OUTLINE_VARIANT)).opacity(0.5));
        }
        card = card.child(row);
    }
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(m.gap))
        .children(title.map(|t| div().type_scale(Type::Label).text_color(color(ColorRole::PRIMARY)).child(t)))
        .child(card)
}

/// A setting: what it does on the left, its control on the right, or below when wide.
#[derive(IntoElement)]
pub struct SettingRow {
    title: SharedString,
    detail: Option<SharedString>,
    control: Option<AnyElement>,
    below: bool,
}

impl SettingRow {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), detail: None, control: None, below: false }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }

    /// Gives the control the whole width, under the text.
    pub fn below(mut self) -> Self {
        self.below = true;
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = cx.ui().metrics();
        let text =
            div().flex().flex_col().flex_1().min_w_0().child(div().type_scale(Type::Label).child(self.title)).children(
                self.detail
                    .map(|d| div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(d)),
            );
        div()
            .flex()
            .w_full()
            .min_h(px(m.list_row))
            .py(px(m.gap))
            .gap(px(m.padding))
            .map(|d| if self.below { d.flex_col().gap(px(m.gap)) } else { d.items_center() })
            .child(if self.below { text.flex_none() } else { text })
            .children(
                self.control.map(|c| if self.below { div().w_full().child(c) } else { div().flex_none().child(c) }),
            )
    }
}

/// Header of a panel: search field, filters, number of results. Children are
/// the results.
#[derive(IntoElement)]
pub struct SearchPanel {
    id: ElementId,
    state: Entity<InputState>,
    filters: Vec<AnyElement>,
    status: SearchStatus,
    children: Vec<AnyElement>,
    on_close: OnClick,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchStatus {
    /// Nothing asked yet.
    Idle,
    Loading,
    Found(u32),
}

impl SearchPanel {
    pub fn new(
        id: impl Into<ElementId>,
        state: &Entity<InputState>,
        status: SearchStatus,
        on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            filters: Vec::new(),
            status,
            children: Vec::new(),
            on_close: Box::new(on_close),
        }
    }

    pub fn filter(mut self, chip: impl IntoElement) -> Self {
        self.filters.push(chip.into_any_element());
        self
    }
}

impl ParentElement for SearchPanel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SearchPanel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let status = match self.status {
            SearchStatus::Idle => None,
            SearchStatus::Loading => Some(cx.tr(Label::Loading)),
            SearchStatus::Found(0) => None,
            SearchStatus::Found(n) => Some(cx.tr(Label::Results(n))),
        };
        let body = match self.status {
            SearchStatus::Loading => message_skeletons(4, cx).into_any_element(),
            SearchStatus::Found(0) => EmptyState::new(Glyph::Search, cx.tr(Label::NoResults)).into_any_element(),
            _ => div().flex().flex_col().w_full().gap(px(m.gap)).children(self.children).into_any_element(),
        };
        div()
            .id(self.id)
            .flex()
            .flex_col()
            .size_full()
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(m.gap))
                    .p(px(m.gap * 1.25))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(m.gap))
                            .child(div().flex_1().min_w_0().child(SearchBox::new("query", &self.state)))
                            .child(IconBtn::new("close", Glyph::Close, cx.tr(Label::Close)).on_click(self.on_close)),
                    )
                    .when(!self.filters.is_empty(), |d| {
                        d.child(div().flex().flex_wrap().gap(px(6.0)).children(self.filters))
                    })
                    .children(status.map(|s| {
                        div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(s)
                    })),
            )
            .child(
                div()
                    .id("results")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(m.gap * 1.25))
                    .pb(px(m.padding))
                    .child(body),
            )
    }
}

/// A result: the channel it is in, if not empty, above the message given as a child.
pub fn search_result(
    id: impl Into<ElementId>,
    place: impl Into<SharedString>,
    message: impl IntoElement,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let place = place.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(place.clone())
        .tab_index(0)
        .w_full()
        .rounded(cx.ui().radius(12.0))
        .bg(color(ColorRole::SURFACE_CONTAINER))
        .overflow_hidden()
        .pt(px(8.0))
        .pb(px(8.0))
        .states(Some(ColorRole::SURFACE_CONTAINER), ColorRole::ON_SURFACE)
        .when(!place.is_empty(), |d| {
            d.child(
                div()
                    .px(px(cx.ui().metrics().padding))
                    .truncate()
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(place),
            )
        })
        .child(message)
        .on_click(on_click)
}

/// When there is nothing to show, and what to do about it.
#[derive(IntoElement)]
pub struct EmptyState {
    glyph: Glyph,
    title: SharedString,
    detail: Option<SharedString>,
    action: Option<AnyElement>,
}

impl EmptyState {
    pub fn new(glyph: Glyph, title: impl Into<SharedString>) -> Self {
        Self { glyph, title: title.into(), detail: None, action: None }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn action(mut self, button: impl IntoElement) -> Self {
        self.action = Some(button.into_any_element());
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let side = m.icon * 3.6;
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(side * 2.0))
            .items_center()
            .justify_center()
            .p(px(m.padding))
            .gap(px(m.gap * 1.5))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(side))
                    .rounded(cx.ui().radius(side * 0.32))
                    .bg(color(ColorRole::SECONDARY_CONTAINER))
                    .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
                    .child(icon(self.glyph, px(side * 0.5))),
            )
            .child(div().max_w(px(360.0)).text_center().type_scale(Type::Title).child(self.title))
            .children(self.detail.map(|d| {
                div()
                    .max_w(px(360.0))
                    .text_center()
                    .type_scale(Type::Body)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(d)
            }))
            .children(self.action)
    }
}

/// A still block standing for something being loaded. It does not shimmer: a
/// slow connection must not cost a running animation.
pub fn skeleton(width: impl Into<Length>, height: impl Into<Length>, cx: &App) -> Div {
    div()
        .flex_none()
        .w(width.into())
        .h(height.into())
        .rounded(cx.ui().radius(6.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
}

/// Rows of placeholder messages.
pub fn message_skeletons(count: usize, cx: &App) -> Div {
    let m = *cx.ui().metrics();
    // Fixed widths that do not look regular.
    const WIDTHS: [(f32, f32); 5] = [(0.2, 0.8), (0.28, 0.5), (0.16, 0.92), (0.24, 0.66), (0.3, 0.38)];
    div().flex().flex_col().w_full().gap(px(m.group_gap.max(8.0))).p(px(m.padding)).children((0..count).map(|i| {
        let (name, text) = WIDTHS[i % WIDTHS.len()];
        let avatar = m.avatar_message;
        div()
            .flex()
            .w_full()
            .gap(px(m.gap * 1.5))
            .when(avatar > 0.0, |d| d.child(skeleton(px(avatar), px(avatar), cx).rounded(cx.ui().round(avatar))))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.0))
                    .when(avatar > 0.0, |d| d.child(skeleton(relative(name), text_px(12.0), cx)))
                    .child(skeleton(relative(text), text_px(12.0), cx)),
            )
    }))
}

/// Rows of placeholder channels or members.
pub fn row_skeletons(count: usize, row: f32, round: f32, cx: &App) -> Div {
    const WIDTHS: [f32; 5] = [0.6, 0.45, 0.7, 0.35, 0.55];
    let gap = cx.ui().metrics().gap;
    div().flex().flex_col().w_full().px(px(gap)).children((0..count).map(|i| {
        div()
            .flex()
            .items_center()
            .h(px(row))
            .gap(px(gap))
            .child(skeleton(px(round), px(round), cx).rounded(cx.ui().round(round)))
            .child(skeleton(relative(WIDTHS[i % WIDTHS.len()]), text_px(12.0), cx))
    }))
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::{NavEntry, SettingsPage};
    use crate::icons::Glyph;
    use core::prelude::v1::test;
    use gpui_kit::{prelude::*, *};
    use std::{cell::Cell, rc::Rc};

    struct Page(Option<bool>, Rc<Cell<usize>>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let closed = self.1.clone();
            let close = move |_: &mut Window, _: &mut App| closed.set(closed.get() + 1);
            let page = SettingsPage::new("page", "Roles", "roles", &ScrollHandle::new(), |_, _, _| (), close)
                .section(None, vec![NavEntry::new("roles", "Roles", Glyph::Badge)]);
            match self.0 {
                Some(content) => page.narrow(content, |_, _, _| ()),
                None => page,
            }
        }
    }

    #[gpui_kit::test]
    fn there_is_always_a_way_out_in_the_corner(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Default::default(), Default::default(), crate::Strings::keys(), cx));
        for shown in [None, Some(true), Some(false)] {
            let closed = Rc::new(Cell::new(0));
            let kept = closed.clone();
            let (_, cx) = cx.add_window_view(|_, _| Page(shown, kept));
            cx.simulate_resize(size(px(420.0), px(600.0)));
            cx.run_until_parked();
            cx.simulate_click(point(px(420.0 - 36.0), px(36.0)), Modifiers::default());
            assert_eq!(closed.get(), 1, "{shown:?}");
        }
    }
}
