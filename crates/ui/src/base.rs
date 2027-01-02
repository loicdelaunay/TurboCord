//! What every component is made of: state layers, focus ring, tooltips, badges.

use crate::icons::{Glyph, icon};
use crate::media::{Fit, Picture, Source};
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, tint};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::Ripple;
use gpui_kit_material::tokens::{elevation, state};
use std::rc::Rc;

// Callbacks, as components keep them.
pub(crate) type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub(crate) type SharedClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub(crate) type OnIndex = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub(crate) type OnKey = Rc<dyn Fn(u64, &mut Window, &mut App)>;
pub(crate) type OnAction = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type SharedMenu = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;
pub(crate) type OnMenu = Box<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;
/// Buttons built only when they are about to be seen.
pub(crate) type Buttons = Box<dyn FnOnce(&mut App) -> Vec<IconBtn>>;

/// Ring of the element that has keyboard focus, drawn inside so that nothing clips it.
pub fn focus_ring() -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.0), px(0.0), color(ColorRole::PRIMARY).into()).spread_radius(px(2.0)).inset()]
}

pub(crate) trait StatesExt: StatefulInteractiveElement + Styled + Sized {
    /// Material state layers: `content` over `container`, or over whatever is behind.
    fn states(self, container: Option<ColorRole>, content: ColorRole) -> Self {
        let layer = |opacity| match container {
            Some(container) => Hsla::from(state::layer(color(container), color(content), opacity)),
            None => tint(content, opacity),
        };
        let (hover, press) = (layer(state::HOVER), layer(state::PRESS + state::HOVER));
        self.cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(press))
            .focus_visible(|s| s.shadow(focus_ring()))
    }

    fn tip(self, text: impl Into<SharedString>) -> Self {
        self.tooltip(tip(text))
    }
}

impl<E: StatefulInteractiveElement + Styled> StatesExt for E {}

pub(crate) trait InputExt: StatefulInteractiveElement + Sized {
    fn middle_click(self, f: Option<OnClick>) -> Self {
        let Some(f) = f else { return self };
        self.on_aux_click(move |e, window, cx| {
            if e.is_middle_click() {
                f(e, window, cx);
            }
        })
    }

    /// A right click, with its position in the window.
    fn context_menu(self, f: Option<OnMenu>) -> Self {
        let Some(f) = f else { return self };
        self.on_mouse_down(MouseButton::Right, move |e, window, cx| {
            cx.stop_propagation();
            f(e.position, window, cx);
        })
    }
}

impl<E: StatefulInteractiveElement> InputExt for E {}

/// Adds the Material press wave to a rounded surface.
pub(crate) fn ripple(id: impl Into<ElementId>, radius: Pixels, content: ColorRole, child: impl IntoElement) -> Ripple {
    Ripple::new(id, child).corners(Corners::all(radius)).ink(color(content))
}

/// The surface of a bubble, of the same family as menus and cards.
fn bubble(cx: &App) -> Div {
    div()
        .max_w(px(360.0))
        .rounded(cx.ui().radius(10.0))
        .border_1()
        .border_color(tint(ColorRole::OUTLINE_VARIANT, 0.8))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
        .text_color(color(ColorRole::ON_SURFACE))
        .font_family(cx.ui().font_family())
        .shadow(elevation::level2())
}

struct Tip {
    text: SharedString,
    detail: Option<SharedString>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        bubble(cx)
            .px(px(10.0))
            .py(px(6.0))
            .type_scale(Type::Small)
            .child(div().font_weight(FontWeight::MEDIUM).child(self.text.clone()))
            .children(
                self.detail.clone().map(|detail| div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(detail)),
            )
    }
}

type Drawn = Rc<dyn Fn(&App) -> AnyElement>;

struct RichTip(Drawn);

impl Render for RichTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        bubble(cx).p(px(12.0)).min_w(px(160.0)).child((self.0)(cx))
    }
}

/// A bubble with more than words, drawn when it shows.
pub fn tip_rich(draw: impl Fn(&App) -> AnyElement + 'static) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let draw: Drawn = Rc::new(draw);
    move |_, cx| cx.new(|_| RichTip(draw.clone())).into()
}

/// The ground of a bubble, for a view that changes while it is shown.
pub fn tip_view(content: impl IntoElement, cx: &App) -> Div {
    bubble(cx).p(px(12.0)).child(content)
}

/// Builder for GPUI's `tooltip`.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    tip_with(text, None)
}

pub fn tip_with(
    text: impl Into<SharedString>,
    detail: Option<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip { text: text.clone(), detail: detail.clone() }).into()
}

/// A Unicode emoji in colour, centred in a square.
pub fn emoji_glyph(emoji: impl Into<SharedString>, side: f32, cx: &App) -> Div {
    let emoji = emoji.into();
    if cx.ui().emoji_images() {
        let picture = Picture::square(emoji.clone(), Source::Emoji(emoji.clone()), side)
            .fit(Fit::Contain)
            .placeholder(div())
            .failed(emoji_text(emoji, side, cx));
        return div().flex_none().size(px(side)).child(picture);
    }
    emoji_text(emoji, side, cx)
}

fn emoji_text(emoji: SharedString, side: f32, cx: &App) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(side))
        .font_family(cx.ui().emoji_family())
        .text_size(px(side * 0.86))
        .line_height(px(side * 1.15))
        .child(emoji)
}

/// Red counter of unread mentions.
pub fn count_badge(count: u32, cx: &App) -> Div {
    let height = (cx.ui().metrics().touch_target * 0.5).round().clamp(12.0, 18.0);
    let (container, content) = crate::theme::danger();
    let text = if count > 99 { "99+".into() } else { SharedString::from(count.to_string()) };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(height))
        .min_w(px(height))
        .px(px(height * 0.25))
        .rounded_full()
        .bg(color(container))
        .text_color(color(content))
        .text_size(px(height * 0.69))
        .line_height(px(height))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

/// Container of what floats: menus, pickers, cards.
pub(crate) fn floating(radius: Pixels) -> Div {
    div()
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
        .text_color(color(ColorRole::ON_SURFACE))
        .rounded(radius)
        .shadow(elevation::level2())
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Standard,
    /// On a tonal container.
    Tonal,
    /// The main action, on the primary colour.
    Filled,
    Danger,
    /// Full and red: hanging up.
    Stop,
    /// Full and green: answering.
    Go,
}

/// Square button holding one icon, as small as the density allows.
#[derive(IntoElement)]
pub struct IconBtn {
    id: ElementId,
    glyph: Glyph,
    label: SharedString,
    size: Option<f32>,
    icon_size: Option<f32>,
    tone: Tone,
    selected: bool,
    toggles: bool,
    disabled: bool,
    badge: u32,
    on_click: Option<OnClick>,
}

impl IconBtn {
    /// `label` is the tooltip and the accessible name.
    pub fn new(id: impl Into<ElementId>, glyph: Glyph, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            glyph,
            label: label.into(),
            size: None,
            icon_size: None,
            tone: Tone::Standard,
            selected: false,
            toggles: false,
            disabled: false,
            badge: 0,
            on_click: None,
        }
    }

    /// Side in pixels; the density's touch target by default.
    pub fn size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon_size = Some(size);
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// A button that stays pressed: also said to those who cannot see it.
    pub fn toggle(mut self, pressed: bool) -> Self {
        (self.selected, self.toggles) = (pressed, true);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn badge(mut self, count: u32) -> Self {
        self.badge = count;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for IconBtn {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let metrics = cx.ui().metrics();
        let size = self.size.unwrap_or(metrics.touch_target);
        let icon_size = self.icon_size.unwrap_or(metrics.icon).min(size - 2.0);
        // Selection changes the shape, as Material's expressive toggle buttons do.
        let radius = if self.selected { cx.ui().radius(size * 0.3) } else { cx.ui().round(size) };
        let (container, content) = match (self.selected, self.tone) {
            (_, Tone::Stop) => {
                let (container, content) = crate::theme::danger();
                (Some(container), content)
            }
            (_, Tone::Go) => (Some(ColorRole::SUCCESS), ColorRole::ON_SUCCESS),
            (true, Tone::Danger) => (Some(ColorRole::SURFACE_CONTAINER_HIGHEST), ColorRole::ERROR),
            (true, _) => (Some(ColorRole::SECONDARY_CONTAINER), ColorRole::ON_SECONDARY_CONTAINER),
            (_, Tone::Standard) => (None, ColorRole::ON_SURFACE_VARIANT),
            (_, Tone::Tonal) => (Some(ColorRole::SECONDARY_CONTAINER), ColorRole::ON_SECONDARY_CONTAINER),
            (_, Tone::Filled) => (Some(ColorRole::PRIMARY), ColorRole::ON_PRIMARY),
            (_, Tone::Danger) => (None, ColorRole::ERROR),
        };
        let button = div()
            .id(self.id.clone())
            .role(Role::Button)
            .aria_label(self.label.clone())
            .when(self.toggles, |b| b.aria_toggled(self.selected.into()))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(size))
            .rounded(radius)
            .text_color(color(content))
            .child(icon(self.glyph, px(icon_size)));
        if self.disabled {
            return button.opacity(state::DISABLED_CONTENT).into_any_element();
        }
        let button = button
            .when_some(container, |b, role| b.bg(color(role)))
            .tab_index(0)
            .states(container, content)
            .tip(self.label)
            .when(self.badge > 0, |b| b.child(count_badge(self.badge, cx).absolute().top(px(-2.0)).right(px(-2.0))))
            .when_some(self.on_click, |b, f| b.on_click(f));
        ripple(ElementId::from((self.id, "ripple")), radius, content, button).into_any_element()
    }
}

/// Small rounded label: "APP", "NEW", "GIF".
pub fn tag(text: impl Into<SharedString>, container: ColorRole, content: ColorRole) -> Div {
    div()
        .flex_none()
        .px(px(5.0))
        .rounded(px(4.0))
        .bg(color(container))
        .text_color(color(content))
        .text_size(px(10.0))
        .line_height(px(15.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}
