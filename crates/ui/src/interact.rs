//! What applications put in their messages: buttons, menus and layouts.

use crate::base::{OnClick, StatesExt, emoji_glyph, focus_ring};
use crate::icons::{Glyph, icon};
use crate::media::{Fit, Picture};
use crate::message::ReactionEmoji;
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, readable, tint};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::tokens::state;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ActionStyle {
    Primary,
    #[default]
    Secondary,
    Success,
    Danger,
    /// Leaves the application: an arrow says so.
    Link,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ActionState {
    #[default]
    Ready,
    Disabled,
    /// Pressed, without an answer yet.
    Waiting,
}

/// Green has no role in Material: this one is made readable on every theme.
const SUCCESS: u32 = 0x2E_A0_4F;

/// A button of an application, with its emoji.
#[derive(IntoElement)]
pub struct ActionButton {
    id: ElementId,
    label: SharedString,
    emoji: Option<ReactionEmoji>,
    style: ActionStyle,
    state: ActionState,
    on_click: Option<OnClick>,
}

impl ActionButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, style: ActionStyle) -> Self {
        Self { id: id.into(), label: label.into(), emoji: None, style, state: ActionState::default(), on_click: None }
    }

    pub fn emoji(mut self, emoji: Option<ReactionEmoji>) -> Self {
        self.emoji = emoji;
        self
    }

    pub fn state(mut self, state: ActionState) -> Self {
        self.state = state;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

fn small_emoji(emoji: ReactionEmoji, side: f32, cx: &App) -> AnyElement {
    match emoji {
        ReactionEmoji::Unicode(emoji) => emoji_glyph(emoji, side, cx).into_any_element(),
        ReactionEmoji::Custom { image, .. } => {
            Picture::square("emoji", image, side).fit(Fit::Contain).into_any_element()
        }
    }
}

impl RenderOnce for ActionButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let height = m.touch_target.clamp(24.0, 40.0);
        let (container, content) = match self.style {
            ActionStyle::Primary => (ColorRole::PRIMARY, ColorRole::ON_PRIMARY),
            ActionStyle::Danger => (ColorRole::ERROR, ColorRole::ON_ERROR),
            _ => (ColorRole::SURFACE_CONTAINER_HIGHEST, ColorRole::ON_SURFACE),
        };
        let name = match &self.emoji {
            Some(ReactionEmoji::Unicode(name) | ReactionEmoji::Custom { name, .. }) if self.label.is_empty() => {
                name.clone()
            }
            _ => self.label.clone(),
        };
        let button = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(name)
            .flex()
            .flex_none()
            .max_w_full()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .h(px(height))
            .px(px(m.gap * 1.75))
            .rounded_full()
            .type_scale(Type::Label)
            .text_color(color(content))
            .children(self.emoji.map(|e| small_emoji(e, height * 0.5, cx)))
            .when(self.state == ActionState::Waiting, |d| d.child(icon(Glyph::Schedule, px(m.icon_small))))
            .when(!self.label.is_empty(), |d| d.child(div().min_w_0().truncate().child(self.label)))
            .when(self.style == ActionStyle::Link, |d| d.child(icon(Glyph::OpenNew, px(m.icon_small * 0.85))));
        let ready = self.state == ActionState::Ready;
        let button = if self.style == ActionStyle::Success {
            let ink = readable(SUCCESS);
            button.bg(ink.opacity(0.22)).text_color(ink).when(ready, |d| {
                d.cursor_pointer().hover(move |s| s.bg(ink.opacity(0.32))).focus_visible(|s| s.shadow(focus_ring()))
            })
        } else {
            button.bg(color(container)).when(ready, |d| d.states(Some(container), content))
        };
        match self.state {
            ActionState::Ready => button.tab_index(0).when_some(self.on_click, |d, f| d.on_click(f)),
            ActionState::Disabled => button.opacity(state::DISABLED_CONTENT),
            ActionState::Waiting => button.opacity(0.7),
        }
    }
}

/// A menu of an application, closed: it shows what is chosen and opens elsewhere.
#[derive(IntoElement)]
pub struct SelectBox {
    id: ElementId,
    text: SharedString,
    /// Something is chosen, as opposed to a hint.
    chosen: bool,
    state: ActionState,
    on_click: Option<OnClick>,
}

impl SelectBox {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>, chosen: bool) -> Self {
        Self { id: id.into(), text: text.into(), chosen, state: ActionState::default(), on_click: None }
    }

    pub fn state(mut self, state: ActionState) -> Self {
        self.state = state;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for SelectBox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let container = ColorRole::SURFACE_CONTAINER_HIGHEST;
        let ink = if self.chosen { ColorRole::ON_SURFACE } else { ColorRole::ON_SURFACE_VARIANT };
        let glyph = if self.state == ActionState::Waiting { Glyph::Schedule } else { Glyph::DropDown };
        let field = div()
            .id(self.id)
            .role(Role::ComboBox)
            .aria_label(self.text.clone())
            .flex()
            .items_center()
            .w_full()
            .max_w(px(400.0))
            .h(px((m.touch_target * 1.1).clamp(26.0, 44.0)))
            .pl(px(m.gap * 1.5))
            .pr(px(m.gap * 0.75))
            .gap(px(m.gap))
            .rounded(cx.ui().radius(8.0))
            .bg(color(container))
            .text_color(color(ink))
            .type_scale(Type::Body)
            .child(div().flex_1().min_w_0().truncate().child(self.text))
            .child(icon(glyph, px(m.icon)));
        match self.state {
            ActionState::Ready => field
                .tab_index(0)
                .states(Some(container), ColorRole::ON_SURFACE)
                .when_some(self.on_click, |d, f| d.on_click(f)),
            ActionState::Disabled => field.opacity(state::DISABLED_CONTENT),
            ActionState::Waiting => field.opacity(0.7),
        }
    }
}

/// A card holding other components, with a coloured edge.
pub fn container(id: impl Into<ElementId>, accent: Option<u32>, cx: &App) -> Stateful<Div> {
    let m = cx.ui().metrics();
    let edge = accent.map_or_else(|| Hsla::from(color(ColorRole::OUTLINE_VARIANT)), |c| Hsla::from(rgb(c)));
    let edge = div().absolute().left_0().top_0().bottom_0().w(px(4.0)).bg(edge);
    div()
        .id(id)
        .relative()
        .flex()
        .flex_col()
        .w_full()
        .max_w(px(600.0))
        .gap(px(m.gap))
        .py(px(m.gap * 1.5))
        .pl(px(m.gap * 1.5 + 4.0))
        .pr(px(m.gap * 1.5))
        .rounded(cx.ui().radius(12.0))
        .overflow_hidden()
        .bg(color(ColorRole::SURFACE_CONTAINER))
        .child(edge)
}

/// The space between two components, with or without a line.
pub fn separator(line: bool, large: bool) -> Div {
    let space = if large { 10.0 } else { 3.0 };
    div()
        .w_full()
        .py(px(space))
        .when(line, |d| d.child(div().h(px(1.0)).w_full().bg(color(ColorRole::OUTLINE_VARIANT))))
}

/// Covers what is hidden until a click.
pub fn veil(id: impl Into<ElementId>, label: SharedString, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .tab_index(0)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .w_full()
        .max_w(px(600.0))
        .min_h(px(64.0))
        .rounded(cx.ui().radius(12.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
        .type_scale(Type::Label)
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
        .cursor_pointer()
        .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.16)))
        .focus_visible(|s| s.shadow(focus_ring()))
        .child(icon(Glyph::Visibility, px(16.0)))
        .child(label)
}
