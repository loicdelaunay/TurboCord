//! Choosing a colour: by hue and shade, by its code, or among suggestions.

use crate::controls::text_field;
use crate::strings::Label;
use crate::theme::{ColorRole, UiExt, color};
use gpui_kit::base::input::{InputEvent, InputState};
use gpui_kit::{prelude::*, *};
use std::cell::Cell;
use std::rc::Rc;

/// `0xRRGGBB`, each time it changes.
pub struct ColorPicked(pub u32);

/// Hue in turns, saturation and value, from 0 to 1. Kept apart from the colour:
/// grey has no hue, and the handle must not jump when passing by it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Hsv {
    h: f32,
    s: f32,
    v: f32,
}

impl Hsv {
    fn to_rgb(self) -> u32 {
        let channel = |n: f32| {
            let k = (n + self.h * 6.0) % 6.0;
            let c = self.v - self.v * self.s * k.min(4.0 - k).clamp(0.0, 1.0);
            (c * 255.0).round() as u32
        };
        channel(5.0) << 16 | channel(3.0) << 8 | channel(1.0)
    }

    fn from_rgb(rgb: u32) -> Self {
        let [r, g, b] = [16, 8, 0].map(|shift| (rgb >> shift & 0xFF) as f32 / 255.0);
        let max = r.max(g).max(b);
        let delta = max - r.min(g).min(b);
        let sixth = if delta == 0.0 {
            0.0
        } else if max == r {
            ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        Self { h: sixth / 6.0, s: if max == 0.0 { 0.0 } else { delta / max }, v: max }
    }
}

/// `#RGB` or `#RRGGBB`, with or without the `#`.
fn parse_hex(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    let value = u32::from_str_radix(digits, 16).ok().filter(|_| !digits.starts_with('+'))?;
    match digits.len() {
        3 => Some((value >> 8 & 0xF) * 0x11_0000 | (value >> 4 & 0xF) * 0x1100 | (value & 0xF) * 0x11),
        6 => Some(value),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Area {
    Shade,
    Hue,
}

/// What is being dragged: nothing to show under the pointer.
struct Handle(Area, EntityId);

impl Render for Handle {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct ColorPicker {
    value: Hsv,
    hex: Entity<InputState>,
    suggestions: Vec<u32>,
    places: [Rc<Cell<Bounds<Pixels>>>; 2],
    _typed: Subscription,
}

impl EventEmitter<ColorPicked> for ColorPicker {}

const SHADE_HEIGHT: f32 = 132.0;
const HUE_HEIGHT: f32 = 14.0;

impl ColorPicker {
    pub fn new(rgb: u32, suggestions: Vec<u32>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hex = cx.new(|cx| InputState::new(window, cx).default_value(format!("#{rgb:06X}")));
        let typed = cx.subscribe(&hex, |this, hex, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(rgb) = parse_hex(&hex.read(cx).value())
                && rgb != this.value.to_rgb()
            {
                this.value = Hsv::from_rgb(rgb);
                cx.emit(ColorPicked(rgb));
                cx.notify();
            }
        });
        Self { value: Hsv::from_rgb(rgb), hex, suggestions, places: Default::default(), _typed: typed }
    }

    pub fn rgb(&self) -> u32 {
        self.value.to_rgb()
    }

    /// Shows a colour chosen elsewhere, without telling anyone.
    pub fn set(&mut self, rgb: u32, window: &mut Window, cx: &mut Context<Self>) {
        if self.rgb() != rgb {
            self.value = Hsv::from_rgb(rgb);
            self.write(window, cx);
            cx.notify();
        }
    }

    fn write(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = format!("#{:06X}", self.rgb());
        self.hex.update(cx, |hex, cx| hex.set_value(text, window, cx));
    }

    fn choose(&mut self, value: Hsv, window: &mut Window, cx: &mut Context<Self>) {
        if self.value != value {
            self.value = value;
            self.write(window, cx);
            cx.emit(ColorPicked(self.rgb()));
            cx.notify();
        }
    }

    fn pointed(&mut self, area: Area, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = self.places[area as usize].get();
        if bounds.size.width <= px(0.0) || bounds.size.height <= px(0.0) {
            return;
        }
        let x = ((at.x - bounds.origin.x) / bounds.size.width).clamp(0.0, 1.0);
        let y = ((at.y - bounds.origin.y) / bounds.size.height).clamp(0.0, 1.0);
        let value = match area {
            Area::Shade => Hsv { s: x, v: 1.0 - y, ..self.value },
            // The end is the beginning: stay just before it.
            Area::Hue => Hsv { h: x.min(0.999), ..self.value },
        };
        self.choose(value, window, cx);
    }

    fn area(&self, area: Area, cx: &Context<Self>) -> Stateful<Div> {
        let place = self.places[area as usize].clone();
        let me = cx.entity_id();
        let id = if area == Area::Shade { "shade" } else { "hue" };
        div()
            .id(id)
            .relative()
            .w_full()
            .cursor_crosshair()
            .child(canvas(move |bounds, _, _| place.set(bounds), |_, (), _, _| ()).absolute().size_full())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| this.pointed(area, e.position, window, cx)),
            )
            .on_drag(Handle(area, me), |handle, _, _, cx| cx.new(|_| Handle(handle.0, handle.1)))
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Handle>, window, cx| {
                let handle = e.drag(cx);
                if (handle.0, handle.1) == (area, me) {
                    this.pointed(area, e.event.position, window, cx);
                }
            }))
    }
}

/// The ring showing where the value is.
fn ring(fill: u32) -> Div {
    div()
        .absolute()
        .size(px(16.0))
        .ml(px(-8.0))
        .mt(px(-8.0))
        .rounded_full()
        .border_2()
        .border_color(white())
        .shadow_sm()
        .bg(rgb(fill))
}

impl Render for ColorPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (value, current) = (self.value, self.rgb());
        let pure = Hsv { h: value.h, s: 1.0, v: 1.0 }.to_rgb();
        let clear = |c: Hsla| c.opacity(0.0);
        let radius = cx.ui().radius(10.0);
        let layer = |angle: f32, from: Hsla| {
            let end = linear_color_stop(clear(from), 1.0);
            div().absolute().size_full().rounded(radius).bg(linear_gradient(
                angle,
                linear_color_stop(from, 0.0),
                end,
            ))
        };
        let shade = self
            .area(Area::Shade, cx)
            .h(px(SHADE_HEIGHT))
            .rounded(radius)
            .bg(rgb(pure))
            .child(layer(90.0, white()))
            .child(layer(0.0, black()))
            .child(ring(current).left(relative(value.s)).top(relative(1.0 - value.v)));
        // A gradient has two colours: one part for each sixth of the wheel.
        let wheel = (0..6).map(|i| {
            let at = |i: i32| Hsla::from(rgb(Hsv { h: i as f32 / 6.0 % 1.0, s: 1.0, v: 1.0 }.to_rgb()));
            div()
                .flex_1()
                .h_full()
                .when(i == 0, |d| d.rounded_l_full())
                .when(i == 5, |d| d.rounded_r_full())
                .bg(linear_gradient(90.0, linear_color_stop(at(i), 0.0), linear_color_stop(at(i + 1), 1.0)))
        });
        let hue = self
            .area(Area::Hue, cx)
            .h(px(HUE_HEIGHT))
            .child(div().absolute().flex().size_full().children(wheel))
            .child(ring(pure).left(relative(value.h)).top(relative(0.5)));
        let suggestions = self.suggestions.iter().map(|suggested| {
            let suggested = *suggested;
            div()
                .id(("suggested", suggested as usize))
                .role(Role::Button)
                .aria_label(format!("#{suggested:06X}"))
                .tab_index(0)
                .size(px(24.0))
                .rounded_full()
                .bg(rgb(suggested))
                .cursor_pointer()
                .when(suggested == current, |d| d.border_2().border_color(color(ColorRole::ON_SURFACE)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose(Hsv::from_rgb(suggested), window, cx);
                }))
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(12.0))
            .child(shade)
            // Room for the ring, which is taller than the strip.
            .child(div().py(px(2.0)).px(px(8.0)).child(hue))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(div().flex_none().size(px(36.0)).rounded_full().bg(rgb(current)))
                    .child(div().flex_1().min_w_0().child(text_field("hex", &self.hex, cx.tr(Label::ColorCode), cx))),
            )
            .when(!self.suggestions.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap(px(8.0)).children(suggestions.collect::<Vec<_>>()))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_round_trip() {
        for rgb in [0x000000, 0xFFFFFF, 0x5865F2, 0xDA373C, 0x00FF00, 0x0000FF, 0x123456, 0xFEDCBA, 0x808080] {
            assert_eq!(Hsv::from_rgb(rgb).to_rgb(), rgb, "{rgb:06X}");
        }
        assert_eq!(Hsv { h: 1.0 / 3.0, s: 1.0, v: 1.0 }.to_rgb(), 0x00FF00);
    }

    #[test]
    fn codes() {
        assert_eq!(parse_hex("#5865f2"), Some(0x5865F2));
        assert_eq!(parse_hex(" abc "), Some(0xAABBCC));
        for wrong in ["", "#", "#12", "#12345", "#1234567", "zzz", "+12345", "é12"] {
            assert_eq!(parse_hex(wrong), None, "{wrong}");
        }
    }
}
