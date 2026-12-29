//! What appears over the rest: menus, dialogs, sheets, banners, snackbars.

use crate::base::{IconBtn, OnAction, OnClick, floating, focus_ring};
use crate::controls::{Emphasis, OnValue, ThinSlider, button};
use crate::icons::{Glyph, icon};
use crate::strings::Label;
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, tint};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::{MaterialBottomSheet, MaterialDialog, Snackbar, SnackbarDuration};
use gpui_kit_material::tokens::state;
use std::rc::Rc;

/// Something floating at a point of the window, kept inside it. A press outside
/// or Escape asks to dismiss it.
pub fn popup_at(
    position: Point<Pixels>,
    anchor: Anchor,
    content: impl IntoElement,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> Deferred {
    let on_dismiss: OnAction = Rc::new(on_dismiss);
    let escape = on_dismiss.clone();
    deferred(
        anchored().position(position).anchor(anchor).snap_to_window_with_margin(px(8.0)).child(
            div()
                .occlude()
                .on_mouse_down_out(move |_, window, cx| on_dismiss(window, cx))
                .on_key_down(move |event, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        escape(window, cx);
                    }
                })
                .child(content),
        ),
    )
    .with_priority(1)
}

/// A line of a [`Menu`].
pub struct MenuEntry {
    label: SharedString,
    glyph: Option<Glyph>,
    /// Keyboard shortcut or current value, on the right.
    detail: Option<SharedString>,
    danger: bool,
    disabled: bool,
    checked: Option<bool>,
    separated: bool,
    stays: bool,
    submenu: Vec<MenuEntry>,
    slides: Option<Slides>,
    on_click: Option<OnAction>,
}

/// A value to change from the menu.
#[derive(Clone)]
struct Slides {
    /// From 0 to 1.
    value: f32,
    usual: f32,
    step: f32,
    /// What the button that puts back the usual value says.
    reset: SharedString,
    on_change: OnValue,
}

impl MenuEntry {
    pub fn new(label: impl Into<SharedString>, on_click: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { on_click: Some(Rc::new(on_click)), ..Self::submenu(label, Vec::new()) }
    }

    pub fn submenu(label: impl Into<SharedString>, entries: Vec<MenuEntry>) -> Self {
        Self {
            label: label.into(),
            glyph: None,
            detail: None,
            danger: false,
            disabled: false,
            checked: None,
            separated: false,
            stays: false,
            submenu: entries,
            slides: None,
            on_click: None,
        }
    }

    /// A slider from 0 to 1, whose value in words is the detail. The left and right arrows move it
    /// by `step`. Enter, a double click or a button named `reset` puts back the `usual` value.
    pub fn slider(
        label: impl Into<SharedString>,
        (value, usual, step): (f32, f32, f32),
        detail: impl Into<SharedString>,
        reset: impl Into<SharedString>,
        on_change: impl Fn(f32, &mut Window, &mut App) + 'static,
    ) -> Self {
        let on_change = Rc::new(on_change);
        let back = on_change.clone();
        Self {
            slides: Some(Slides { value, usual, step, reset: reset.into(), on_change }),
            detail: Some(detail.into()),
            stays: true,
            on_click: Some(Rc::new(move |window, cx| back(usual, window, cx))),
            ..Self::submenu(label, Vec::new())
        }
    }

    pub fn label(&self) -> &SharedString {
        &self.label
    }

    pub fn icon(mut self, glyph: Glyph) -> Self {
        self.glyph = Some(glyph);
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Makes the entry a check box.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// Leaves the menu open, to check several entries in a row.
    pub fn stays(mut self) -> Self {
        self.stays = true;
        self
    }

    /// Draws a line above.
    pub fn separated(mut self) -> Self {
        self.separated = true;
        self
    }
}

/// A list of actions, driven by the mouse or the arrow keys. It takes the
/// keyboard focus when it appears and gives it back when it goes.
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    entries: Vec<MenuEntry>,
    on_dismiss: OnAction,
    /// Closes this submenu only.
    on_back: Option<OnAction>,
    header: Option<AnyElement>,
}

struct MenuState {
    active: Option<usize>,
    open: Option<usize>,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
}

impl Menu {
    pub fn new(
        id: impl Into<ElementId>,
        entries: Vec<MenuEntry>,
        on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { id: id.into(), entries, on_dismiss: Rc::new(on_dismiss), on_back: None, header: None }
    }

    /// Something above the entries, such as quick reactions.
    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_any_element());
        self
    }

    /// The menu in a popup at `position`: a context menu.
    pub fn at(self, position: Point<Pixels>) -> Deferred {
        self.at_corner(position, Anchor::TopLeft)
    }

    /// The same, `corner` being the one of the menu that goes at `position`.
    pub fn at_corner(self, position: Point<Pixels>, corner: Anchor) -> Deferred {
        let dismiss = self.on_dismiss.clone();
        popup_at(position, corner, self, move |window, cx| dismiss(window, cx))
    }
}

/// The next entry that can be chosen, going round.
fn next_entry(enabled: &[bool], from: Option<usize>, step: isize) -> Option<usize> {
    let count = enabled.len() as isize;
    let start = from.map_or(if step > 0 { -1 } else { count }, |i| i as isize);
    (1..=count).map(|n| (start + step * n).rem_euclid(count.max(1)) as usize).find(|i| enabled[*i])
}

impl RenderOnce for Menu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let state = window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            let previous = window.focused(cx);
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            MenuState { active: None, open: None, focus, previous }
        });
        let (active, open, focus) = {
            let state = state.read(cx);
            (state.active, state.open, state.focus.clone())
        };
        let dismiss: OnAction = {
            let (state, on_dismiss) = (state.clone(), self.on_dismiss.clone());
            Rc::new(move |window, cx| {
                if let Some(previous) = state.read(cx).previous.clone() {
                    window.focus(&previous, cx);
                }
                on_dismiss(window, cx);
            })
        };
        let has_icons = self.entries.iter().any(|e| e.glyph.is_some() || e.checked.is_some());
        let enabled: Vec<bool> = self.entries.iter().map(|e| !e.disabled).collect();
        let actions: Vec<_> =
            self.entries.iter().map(|e| (e.on_click.clone(), !e.submenu.is_empty(), e.stays)).collect();
        let slides: Vec<_> = self.entries.iter().map(|e| e.slides.clone().filter(|_| !e.disabled)).collect();
        let row_height = m.list_row.min(44.0) * 0.9;
        let radius = cx.ui().radius(12.0);
        let mut submenu = None;
        let mut offset = 0.0;
        let mut rows = Vec::new();
        for (i, entry) in self.entries.into_iter().enumerate() {
            if entry.separated && i > 0 {
                rows.push(
                    div().h(px(1.0)).my(px(4.0)).mx(px(8.0)).bg(color(ColorRole::OUTLINE_VARIANT)).into_any_element(),
                );
                offset += 9.0;
            }
            let has_submenu = !entry.submenu.is_empty();
            if open == Some(i) && has_submenu {
                submenu = Some((offset, entry.submenu));
            }
            offset += row_height;
            let (label, said) = (entry.label.clone(), entry.detail.clone().unwrap_or_default());
            let mut slider = None;
            let ink = if entry.danger { ColorRole::ERROR } else { ColorRole::ON_SURFACE };
            let soft = if entry.danger { ColorRole::ERROR } else { ColorRole::ON_SURFACE_VARIANT };
            let leading = match entry.checked {
                Some(true) => Some(Glyph::Check),
                _ => entry.glyph,
            };
            let row = div()
                .id(("entry", i))
                .role(Role::MenuItem)
                .aria_label(entry.label.clone())
                .flex()
                .flex_none()
                .items_center()
                .h(px(row_height))
                .mx(px(4.0))
                .px(px(m.gap.max(6.0)))
                .gap(px(m.gap * 1.25))
                .rounded(cx.ui().radius(8.0))
                .text_color(color(ink))
                .when(has_icons, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .size(px(m.icon_small))
                            .text_color(color(soft))
                            .children(leading.map(|g| icon(g, px(m.icon_small)))),
                    )
                })
                // A detail may come from elsewhere, and be as long as one wants there.
                .child(div().flex_1().min_w(relative(0.35)).truncate().child(entry.label))
                .children(entry.detail.map(|detail| {
                    div()
                        .min_w_0()
                        .truncate()
                        .type_scale(Type::Small)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(detail)
                }))
                .when(has_submenu, |d| d.child(icon(Glyph::ChevronRight, px(m.icon_small))));
            if let Some(slides) = &entry.slides {
                let height = (m.touch_target * 0.5).round() + 4.0;
                offset += height;
                let (change, usual) = (slides.on_change.clone(), slides.usual);
                let reset: OnAction = {
                    let change = change.clone();
                    Rc::new(move |window, cx| {
                        window.refresh();
                        change(usual, window, cx);
                    })
                };
                // Its place is always there: the slider must not shrink under the pointer.
                let button = div().flex_none().size(px(height)).when(slides.value != usual, |d| {
                    let reset = reset.clone();
                    let button = IconBtn::new(("reset", i), Glyph::Undo, slides.reset.clone());
                    d.child(
                        button
                            .size(height)
                            .icon_size(m.icon_small.min(height - 4.0))
                            .on_click(move |_, window, cx| reset(window, cx)),
                    )
                });
                let bar = ThinSlider::new(("slider", i), label, slides.value, said)
                    .step(slides.step)
                    .on_change(move |to, window, cx| {
                        // Drawn again with what it changed.
                        window.refresh();
                        change(to, window, cx);
                    })
                    .usual(usual, move |window, cx| reset(window, cx));
                let bar = div().flex().flex_none().items_center().gap(px(m.gap)).h(px(height)).child(bar);
                slider = Some(bar.child(button).mx(px(4.0 + m.gap.max(6.0))));
            }
            rows.push(if entry.disabled {
                row.opacity(state::DISABLED_CONTENT).into_any_element()
            } else {
                let (on_click, dismiss, on_hover_state) = (entry.on_click, dismiss.clone(), state.clone());
                let (stays, slides) = (entry.stays, entry.slides.is_some());
                let on_click_state = state.clone();
                row.when(!slides, |d| d.cursor_pointer())
                    .when(active == Some(i) || open == Some(i), |d| d.bg(tint(ink, state::PRESS)))
                    .on_hover(move |hovered, _, cx| {
                        on_hover_state.update(cx, |menu, cx| {
                            if *hovered {
                                menu.active = Some(i);
                                menu.open = has_submenu.then_some(i);
                            } else if menu.active == Some(i) {
                                menu.active = None;
                            }
                            cx.notify();
                        });
                    })
                    .on_click(move |_, window, cx| match &on_click {
                        // Only its slider is for the pointer.
                        _ if slides => {}
                        Some(f) => {
                            if stays {
                                // Drawn again with what it changed.
                                window.refresh();
                            } else {
                                dismiss(window, cx);
                            }
                            f(window, cx);
                        }
                        None => on_click_state.update(cx, |menu, cx| {
                            menu.open = Some(i);
                            cx.notify();
                        }),
                    })
                    .into_any_element()
            });
            rows.extend(slider.map(IntoElement::into_any_element));
        }
        let on_key = {
            let (state, on_back) = (state.clone(), self.on_back);
            let dismiss = dismiss.clone();
            move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                let active = state.read(cx).active;
                let set = |active: Option<usize>, open: Option<usize>, cx: &mut App| {
                    state.update(cx, |menu, cx| {
                        (menu.active, menu.open) = (active, open);
                        cx.notify();
                    });
                };
                match event.keystroke.key.as_str() {
                    "down" => set(next_entry(&enabled, active, 1), None, cx),
                    "up" => set(next_entry(&enabled, active, -1), None, cx),
                    "home" => set(next_entry(&enabled, None, 1), None, cx),
                    "end" => set(next_entry(&enabled, None, -1), None, cx),
                    key @ ("left" | "right") if active.is_some_and(|i| slides[i].is_some()) => {
                        if let Some(slides) = active.and_then(|i| slides[i].as_ref()) {
                            let step = if key == "left" { -slides.step } else { slides.step };
                            window.refresh();
                            (slides.on_change)((slides.value + step).clamp(0.0, 1.0), window, cx);
                        }
                    }
                    "right" if active.is_some_and(|i| actions[i].1) => set(active, active, cx),
                    "left" if on_back.is_some() => {
                        if let Some(previous) = state.read(cx).previous.clone() {
                            window.focus(&previous, cx);
                        }
                        if let Some(back) = &on_back {
                            back(window, cx);
                        }
                    }
                    "enter" | "space" => match active.map(|i| (i, actions[i].clone())) {
                        Some((i, (_, true, _))) => set(Some(i), Some(i), cx),
                        Some((_, (Some(f), _, stays))) => {
                            if stays {
                                window.refresh();
                            } else {
                                dismiss(window, cx);
                            }
                            f(window, cx);
                        }
                        _ => {}
                    },
                    "tab" | "escape" => dismiss(window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }
        };
        let submenu = submenu.map(|(top, entries)| {
            let (parent, on_dismiss) = (state.clone(), dismiss);
            div().pt(px(top)).child(Menu {
                id: ("submenu", open.unwrap_or(0)).into(),
                entries,
                on_dismiss,
                on_back: Some(Rc::new(move |_, cx| {
                    parent.update(cx, |menu, cx| {
                        menu.open = None;
                        cx.notify();
                    });
                })),
                header: None,
            })
        });
        // Side by side in one box, so that a press on the submenu is not outside.
        div()
            .id(self.id)
            .flex()
            .items_start()
            .gap(px(4.0))
            .child(
                floating(radius)
                    .id("panel")
                    .role(Role::Menu)
                    .track_focus(&focus)
                    .on_key_down(on_key)
                    .flex()
                    .flex_col()
                    .flex_none()
                    .min_w(px(180.0))
                    .max_w(px(320.0))
                    .py(px(6.0))
                    .type_scale(Type::Body)
                    .children(self.header)
                    .children(rows),
            )
            .children(submenu)
    }
}

/// A modal dialog, open while it is rendered. Add content and actions to it.
/// It is as wide as those of Discord, or as the window allows.
pub fn dialog(
    id: impl Into<ElementId>,
    headline: impl Into<SharedString>,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> MaterialDialog {
    MaterialDialog::new(id).modal(true).width(440.0).headline(headline).on_dismiss(on_dismiss)
}

/// The content of a dialog, in line with its headline.
pub fn dialog_body() -> Div {
    div().flex().flex_col().w_full().px(px(24.0)).gap(px(12.0))
}

/// A question with a way out and one action, which is red when `danger`.
pub fn confirm_dialog(
    id: impl Into<ElementId>,
    headline: impl Into<SharedString>,
    text: impl Into<SharedString>,
    (action, danger, focus): (SharedString, bool, &FocusHandle),
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> MaterialDialog {
    let on_dismiss: OnAction = Rc::new(on_dismiss);
    let cancel = on_dismiss.clone();
    let emphasis = if danger { Emphasis::Danger } else { Emphasis::Filled };
    dialog(id, headline, move |window, cx| on_dismiss(window, cx))
        .supporting_text(text)
        .action(
            button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx)
                .on_click(move |_, window, cx| cancel(window, cx)),
        )
        .action(
            button("confirm", action, emphasis, cx)
                .track_focus(focus)
                .on_click(move |_, window, cx| on_confirm(window, cx)),
        )
}

/// A sheet rising from the bottom of the window. Add children to it.
pub fn bottom_sheet(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    open: bool,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> MaterialBottomSheet {
    MaterialBottomSheet::new(id)
        .open(open)
        .modal(true)
        .label(label)
        .drag_handle(cx.tr(Label::DragHandle))
        .on_dismiss(on_dismiss)
}

/// A panel over the content, for lists that have no room of their own.
#[derive(IntoElement)]
pub struct OverlayPanel {
    id: ElementId,
    width: Pixels,
    left: bool,
    children: Vec<AnyElement>,
    on_dismiss: OnAction,
}

impl OverlayPanel {
    /// Against the left edge of the window (`left`), or the right one.
    pub fn new(
        id: impl Into<ElementId>,
        width: impl Into<Pixels>,
        left: bool,
        on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self { id: id.into(), width: width.into(), left, children: Vec::new(), on_dismiss: Rc::new(on_dismiss) }
    }
}

impl ParentElement for OverlayPanel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for OverlayPanel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let radius = cx.ui().radius(16.0);
        let (scrim, escape) = (self.on_dismiss.clone(), self.on_dismiss);
        deferred(
            div()
                .id(self.id)
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .when(!self.left, |d| d.justify_end())
                .bg(tint(ColorRole::SCRIM, 0.32))
                .on_click(move |_, window, cx| scrim(window, cx))
                .on_key_down(move |event, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        escape(window, cx);
                    }
                })
                .child(
                    div()
                        .id("panel")
                        .occlude()
                        .flex()
                        .h_full()
                        .w(self.width)
                        .max_w_full()
                        .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
                        .map(|d| if self.left { d.rounded_r(radius) } else { d.rounded_l(radius) })
                        .overflow_hidden()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .children(self.children),
                ),
        )
    }
}

/// A short message, for [`at_the_bottom`]. It leaves by itself, then `on_dismiss` is called.
pub fn snackbar(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> Snackbar {
    Snackbar::new(id, message).debug_name("snackbar").duration(SnackbarDuration::Short).on_dismiss(on_dismiss)
}

/// The place of a [`snackbar`], in its positioned parent. The kit has one too, where a text longer
/// than a narrow window is cut: here it takes several lines.
pub fn at_the_bottom(bar: Snackbar) -> Div {
    let room = div().flex().flex_col().max_w_full().child(bar);
    div().absolute().bottom(px(16.0)).left(px(16.0)).right(px(16.0)).flex().flex_col().items_center().child(room)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BannerKind {
    Info,
    Warning,
    Error,
}

/// A lasting message across the top of a panel.
#[derive(IntoElement)]
pub struct Banner {
    id: ElementId,
    kind: BannerKind,
    text: SharedString,
    action: Option<(SharedString, OnClick)>,
    on_dismiss: Option<OnClick>,
}

impl Banner {
    pub fn new(id: impl Into<ElementId>, kind: BannerKind, text: impl Into<SharedString>) -> Self {
        Self { id: id.into(), kind, text: text.into(), action: None, on_dismiss: None }
    }

    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Box::new(f)));
        self
    }

    pub fn on_dismiss(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Banner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let (container, content, glyph) = match self.kind {
            BannerKind::Info => (ColorRole::SECONDARY_CONTAINER, ColorRole::ON_SECONDARY_CONTAINER, Glyph::Info),
            BannerKind::Warning => (ColorRole::TERTIARY_CONTAINER, ColorRole::ON_TERTIARY_CONTAINER, Glyph::Warning),
            BannerKind::Error => (ColorRole::ERROR_CONTAINER, ColorRole::ON_ERROR_CONTAINER, Glyph::Error),
        };
        div()
            .id(self.id)
            .role(Role::Status)
            .aria_label(self.text.clone())
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .min_h(px(m.list_row))
            .gap(px(m.gap))
            .px(px(m.padding))
            .py(px(m.gap * 0.5))
            .bg(color(container))
            .text_color(color(content))
            .type_scale(Type::Body)
            .child(icon(glyph, px(m.icon_small)))
            .child(div().flex_1().min_w_0().child(self.text))
            .children(self.action.map(|(label, f)| {
                div()
                    .id("action")
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .tab_index(0)
                    .flex_none()
                    .px(px(m.gap * 1.25))
                    .py(px(m.gap * 0.5))
                    .rounded_full()
                    .cursor_pointer()
                    .font_weight(FontWeight::SEMIBOLD)
                    .hover(|s| s.bg(tint(content, state::HOVER)))
                    .active(|s| s.bg(tint(content, state::DRAG)))
                    .focus_visible(|s| s.shadow(focus_ring()))
                    .child(label)
                    .on_click(f)
            }))
            .children(self.on_dismiss.map(|f| {
                div().text_color(color(content)).child(
                    IconBtn::new("dismiss", Glyph::Close, cx.tr(Label::Dismiss))
                        .size(m.touch_target.min(32.0))
                        .icon_size(m.icon_small)
                        .on_click(f),
                )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Menu, MenuEntry, next_entry};
    use gpui_kit::{Context, IntoElement, ParentElement, Render, Styled, TestAppContext, Window, div};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn arrows_skip_disabled_entries_and_go_round() {
        let enabled = [false, true, true, false];
        assert_eq!(next_entry(&enabled, None, 1), Some(1));
        assert_eq!(next_entry(&enabled, None, -1), Some(2));
        assert_eq!(next_entry(&enabled, Some(2), 1), Some(1));
        assert_eq!(next_entry(&enabled, Some(1), -1), Some(2));
        assert_eq!(next_entry(&[false], None, 1), None);
        assert_eq!(next_entry(&[], None, 1), None);
    }

    type Log = Rc<RefCell<Vec<&'static str>>>;

    struct Page(Log);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let log = |what: &'static str| {
                let log = self.0.clone();
                move |_: &mut Window, _: &mut gpui_kit::App| log.borrow_mut().push(what)
            };
            let entries = vec![
                MenuEntry::new("Copy", log("copy")),
                MenuEntry::new("Pin", log("pin")).disabled(true),
                MenuEntry::submenu("Mute", vec![MenuEntry::new("1 h", log("1 h")), MenuEntry::new("8 h", log("8 h"))]),
            ];
            div().size_full().child(Menu::new("menu", entries, log("closed")))
        }
    }

    #[gpui_kit::test]
    fn the_keyboard_drives_menus_and_submenus(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Default::default(), Default::default(), crate::Strings::keys(), cx));
        let log = Log::default();
        let kept = log.clone();
        let (_, cx) = cx.add_window_view(|_, _| Page(kept));
        cx.run_until_parked();
        for key in ["down", "enter"] {
            cx.simulate_keystrokes(key);
        }
        assert_eq!(log.take(), ["closed", "copy"]);
        // "Pin" is skipped; back and forth in the submenu.
        cx.update(|window, _| window.refresh());
        for key in ["down", "right", "left", "right", "up", "enter"] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
        }
        assert_eq!(log.take(), ["closed", "8 h"]);
    }
}
