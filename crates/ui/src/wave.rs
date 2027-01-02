//! The shape of a sound: a voice message, one being recorded.

use crate::{
    base::focus_ring,
    controls::{OnValue, Place},
    theme::{ColorRole, UiExt, color, tint},
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;

/// Bars as high as the sound was loud. What was heard already stands out.
#[derive(IntoElement)]
pub struct Wave {
    id: ElementId,
    label: SharedString,
    /// Loudness over time, from 0 to 255.
    values: Vec<u8>,
    height: f32,
    /// From 0 to 1, with the words for those who do not see it.
    heard: Option<(f32, SharedString)>,
    on_seek: Option<OnValue>,
}

impl Wave {
    /// One bar for each value: see [`bars`] for a sound that has too many.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, values: Vec<u8>, height: f32) -> Self {
        Self { id: id.into(), label: label.into(), values, height, heard: None, on_seek: None }
    }

    /// How far it was played. Without it, everything stands out.
    pub fn heard(mut self, heard: f32, text: impl Into<SharedString>) -> Self {
        self.heard = Some((heard.clamp(0.0, 1.0), text.into()));
        self
    }

    /// Lets a press go elsewhere in the sound, from 0 to 1, and the arrow keys too.
    pub fn on_seek(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_seek = Some(Rc::new(f));
        self
    }
}

/// The loudest value of each of `count` equal parts.
pub fn bars(wave: &[u8], count: usize) -> Vec<u8> {
    let part = |i: usize| {
        let (from, to) = (i * wave.len() / count, ((i + 1) * wave.len()).div_ceil(count));
        wave[from..to.max(from + 1).min(wave.len())].iter().copied().max().unwrap_or(0)
    };
    if wave.is_empty() { Vec::new() } else { (0..count).map(part).collect() }
}

/// How far an arrow key goes.
const STEP: f32 = 0.05;

impl RenderOnce for Wave {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (count, height) = (self.values.len().max(1) as f32, self.height);
        let (heard, text) = self.heard.clone().unwrap_or((1.0, SharedString::default()));
        let bars = self.values.into_iter().enumerate().map(|(i, value)| {
            let was_heard = (i as f32 + 0.5) / count <= heard;
            let high = (height * f32::from(value) / 255.0).max(3.0);
            div().flex_1().max_w(px(3.0)).h(px(high)).rounded_full().map(|d| match was_heard {
                true => d.bg(color(ColorRole::PRIMARY)),
                false => d.bg(tint(ColorRole::ON_SURFACE, 0.3)),
            })
        });
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Place::default());
        let place = state.read(cx).0.clone();
        let wave = div()
            .id(self.id)
            .aria_label(self.label)
            .aria_value(text)
            .aria_numeric_value(f64::from(heard))
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(1.0)
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .items_center()
            .justify_between()
            .gap(px(1.0))
            .h(px(height))
            .rounded(cx.ui().radius(4.0))
            .children(bars);
        let Some(on_seek) = self.on_seek else { return wave.role(Role::Image) };
        let pressed = on_seek.clone();
        let measured = place.clone();
        wave.role(Role::Slider)
            .tab_index(0)
            .cursor_pointer()
            .focus_visible(|s| s.shadow(focus_ring()))
            .child(canvas(move |bounds, _, _| measured.set(bounds), |_, (), _, _| ()).absolute().size_full())
            .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                let bounds = place.get();
                if bounds.size.width > px(0.0) {
                    let at = (e.position.x - bounds.origin.x) / bounds.size.width;
                    pressed(at.clamp(0.0, 1.0), window, cx);
                }
            })
            .on_key_down(move |e, window, cx| {
                let step = match e.keystroke.key.as_str() {
                    "right" => STEP,
                    "left" => -STEP,
                    _ => return,
                };
                cx.stop_propagation();
                on_seek((heard + step).clamp(0.0, 1.0), window, cx);
            })
    }
}

#[cfg(test)]
mod tests {
    use super::bars;

    #[test]
    fn every_part_shows_its_loudest_moment() {
        assert_eq!(bars(&[1, 9, 2, 3], 2), [9, 3]);
        assert_eq!(bars(&[1, 2], 4), [1, 1, 2, 2]);
        assert_eq!(bars(&[7], 3), [7, 7, 7]);
        assert!(bars(&[], 3).is_empty());
    }
}
