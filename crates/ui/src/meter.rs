//! How loud something is, with the limit above which it counts.

use crate::{
    base::focus_ring,
    controls::{Dragged, Place},
    theme::{ColorRole, UiExt, color},
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;

type OnValue = Rc<dyn Fn(f32, &mut Window, &mut App)>;

/// A level that changes many times a second: give it a view of its own, for it alone to be drawn
/// again. Levels go from 0 to 1.
#[derive(IntoElement)]
pub struct LevelMeter {
    id: ElementId,
    label: SharedString,
    level: f32,
    counts: bool,
    limit: Option<(f32, SharedString)>,
    on_change: Option<OnValue>,
}

impl LevelMeter {
    /// `counts`: it is over the limit, whatever decides of it.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, level: f32, counts: bool) -> Self {
        let level = level.clamp(0.0, 1.0);
        Self { id: id.into(), label: label.into(), level, counts, limit: None, on_change: None }
    }

    /// Draws the limit. `text` says it to those who do not see it.
    pub fn limit(mut self, at: f32, text: impl Into<SharedString>) -> Self {
        self.limit = Some((at.clamp(0.0, 1.0), text.into()));
        self
    }

    /// Lets the limit be moved, with the pointer and the arrow keys.
    pub fn on_change(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

/// How far an arrow key goes.
const STEP: f32 = 0.02;

impl RenderOnce for LevelMeter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let height = (cx.ui().metrics().touch_target * 0.6).round().max(20.0);
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Place::default());
        let place = state.read(cx).0.clone();
        let ink = if self.counts { ColorRole::PRIMARY } else { ColorRole::OUTLINE };
        let bar = div()
            .w_full()
            .h(px(8.0))
            .rounded_full()
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .child(div().h_full().w(relative(self.level)).rounded_full().bg(color(ink)));
        let meter = div()
            .id(self.id)
            .aria_label(self.label)
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(1.0)
            .relative()
            .flex()
            .items_center()
            .w_full()
            .h(px(height))
            .rounded(px(4.0))
            .child(bar);
        let Some((limit, text)) = self.limit else {
            return meter.role(Role::Meter).aria_numeric_value(f64::from(self.level));
        };
        let mark = div()
            .absolute()
            .left(relative(limit))
            .ml(px(-2.0))
            .w(px(4.0))
            .h(px(height.min(22.0)))
            .rounded(px(2.0))
            .bg(color(ColorRole::ON_SURFACE));
        let meter = meter.child(mark).aria_value(text).aria_numeric_value(f64::from(limit));
        let Some(on_change) = self.on_change else { return meter.role(Role::Meter) };
        let at = {
            let place = place.clone();
            move |x: Pixels| {
                let bounds = place.get();
                (bounds.size.width > px(0.0)).then(|| ((x - bounds.origin.x) / bounds.size.width).clamp(0.0, 1.0))
            }
        };
        let by = {
            let on_change = on_change.clone();
            Rc::new(move |step: f32, window: &mut Window, cx: &mut App| {
                on_change((limit + step).clamp(0.0, 1.0), window, cx);
            })
        };
        let (more, less) = (by.clone(), by.clone());
        let (pressed_at, pressed) = (at.clone(), on_change.clone());
        let me = state.entity_id();
        meter
            .role(Role::Slider)
            .tab_index(0)
            .cursor_pointer()
            .focus_visible(|s| s.shadow(focus_ring()))
            .child(canvas(move |bounds, _, _| place.set(bounds), |_, (), _, _| ()).absolute().size_full())
            .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                if let Some(value) = pressed_at(e.position.x) {
                    pressed(value, window, cx);
                }
            })
            .on_key_down(move |e, window, cx| {
                let step = match e.keystroke.key.as_str() {
                    "right" | "up" => STEP,
                    "left" | "down" => -STEP,
                    _ => return,
                };
                cx.stop_propagation();
                by(step, window, cx);
            })
            .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| more(STEP, window, cx))
            .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| less(-STEP, window, cx))
            .on_drag(Dragged(me), move |_, _, _, cx| cx.new(|_| Dragged(me)))
            .on_drag_move(move |e: &DragMoveEvent<Dragged>, window, cx| {
                if e.drag(cx).0 == me
                    && let Some(value) = at(e.event.position.x)
                {
                    on_change(value, window, cx);
                }
            })
    }
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::LevelMeter;
    use core::prelude::v1::test;
    use gpui_kit::{prelude::*, *};
    use std::{cell::RefCell, rc::Rc};

    /// A meter over the whole window, which is 200 wide, and where its limit was moved.
    struct Page {
        limit: f32,
        moves: bool,
        moved: Rc<RefCell<Vec<f32>>>,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let moved = self.moved.clone();
            let meter = LevelMeter::new("meter", "Microphone", 0.3, false).limit(self.limit, "-35 dB");
            div().w_full().child(match self.moves {
                true => meter.on_change(move |to, _, _| moved.borrow_mut().push(to)),
                false => meter,
            })
        }
    }

    #[gpui_kit::test]
    fn the_limit_is_moved_only_when_it_can_be(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Default::default(), Default::default(), crate::Strings::keys(), cx));
        for moves in [true, false] {
            let moved = Rc::<RefCell<Vec<f32>>>::default();
            let kept = moved.clone();
            let (_, cx) = cx.add_window_view(|_, _| Page { limit: 0.5, moves, moved: kept });
            cx.simulate_resize(size(px(200.0), px(100.0)));
            cx.run_until_parked();
            let at = |x: f32| point(px(x), px(5.0));
            cx.simulate_mouse_down(at(20.0), MouseButton::Left, Modifiers::default());
            for x in [40.0, 150.0, 300.0] {
                cx.simulate_mouse_move(at(x), MouseButton::Left, Modifiers::default());
            }
            cx.simulate_mouse_up(at(300.0), MouseButton::Left, Modifiers::default());
            let seen = moved.take();
            let expected = if moves { (Some(&0.1), Some(&1.0)) } else { (None, None) };
            assert_eq!((seen.first(), seen.last()), expected, "{seen:?}");
            cx.simulate_keystrokes("right left a");
            assert_eq!(moved.take().len(), if moves { 2 } else { 0 });
        }
    }
}
