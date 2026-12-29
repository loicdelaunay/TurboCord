//! Material form controls, sized for the density.

use crate::base::{OnAction, focus_ring};
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, tint};
use gpui_kit::base::input::{InputState, TextareaState};
use gpui_kit::base::slider::SliderState;
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::{
    ButtonSize, ButtonTone, ButtonVariant, ConnectedButtonGroup, FilterChip, MaterialButton, MaterialSlider,
    MaterialSwitch, SliderSize, TextField, TextFieldDensity,
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Emphasis {
    Filled,
    Tonal,
    Outlined,
    Text,
    /// Filled, for what cannot be undone.
    Danger,
}

/// The kit's buttons start at 40 pixels: smaller densities use its smaller size.
fn button_size(cx: &App) -> ButtonSize {
    if cx.ui().metrics().list_row < 40.0 { ButtonSize::ExtraSmall } else { ButtonSize::Small }
}

/// A Material button; add `on_click`, `disabled` or an `icon` to it.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    emphasis: Emphasis,
    cx: &App,
) -> MaterialButton {
    let label = label.into();
    let button = MaterialButton::new(id)
        .variant(match emphasis {
            // The pair of `theme::danger`.
            Emphasis::Danger if cx.ui().theme().dark => ButtonVariant::Tonal,
            Emphasis::Filled | Emphasis::Danger => ButtonVariant::Filled,
            Emphasis::Tonal => ButtonVariant::Tonal,
            Emphasis::Outlined => ButtonVariant::Outlined,
            Emphasis::Text => ButtonVariant::Text,
        })
        .button_size(button_size(cx))
        .accessibility_label(label.clone())
        .child(label);
    if emphasis == Emphasis::Danger { button.tone(ButtonTone::Danger) } else { button }
}

pub fn switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> MaterialSwitch {
    MaterialSwitch::new(id, label).checked(checked).on_change(on_change)
}

/// `format` turns the value into the text shown while dragging.
pub fn slider(
    state: &Entity<SliderState>,
    label: impl Into<SharedString>,
    format: impl Fn(f32) -> SharedString + 'static,
) -> MaterialSlider {
    MaterialSlider::new(state, label).size(SliderSize::XSmall).value_indicator(true).format(format)
}

pub(crate) type OnValue = Rc<dyn Fn(f32, &mut Window, &mut App)>;

/// What a [`ThinSlider`] remembers: where it was drawn.
#[derive(Default)]
pub(crate) struct Place(pub Rc<Cell<Bounds<Pixels>>>);

/// The slider being dragged: nothing to show under the pointer.
pub(crate) struct Dragged(pub EntityId);

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A slider of a few pixels, for cards: Material's own is 44 high. Values go from 0 to 1.
/// Without `on_change`, it only shows how far something is.
#[derive(IntoElement)]
pub struct ThinSlider {
    id: ElementId,
    label: SharedString,
    value: f32,
    text: SharedString,
    step: f32,
    drags: bool,
    /// Where it is without having been moved.
    usual: Option<f32>,
    on_change: Option<OnValue>,
    on_reset: Option<OnAction>,
}

impl ThinSlider {
    /// `text` says the value to those who do not see it.
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: f32,
        text: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value: value.clamp(0.0, 1.0),
            text: text.into(),
            step: 0.05,
            drags: true,
            usual: None,
            on_change: None,
            on_reset: None,
        }
    }

    /// How far an arrow key goes.
    pub fn step(mut self, step: f32) -> Self {
        self.step = step;
        self
    }

    /// Only changes where it is pressed.
    pub fn without_drag(mut self) -> Self {
        self.drags = false;
        self
    }

    pub fn on_change(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Marks its usual value, to which a double click goes back.
    pub fn usual(mut self, value: f32, reset: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.usual = Some(value.clamp(0.0, 1.0));
        self.on_reset = Some(Rc::new(reset));
        self
    }
}

impl RenderOnce for ThinSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let height = (cx.ui().metrics().touch_target * 0.5).round();
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Place::default());
        let place = state.read(cx).0.clone();
        let value = self.value;
        let part = |role| div().h(px(4.0)).rounded_full().bg(color(role));
        let bar = div()
            .id(self.id)
            .aria_label(self.label)
            .aria_value(self.text)
            .aria_numeric_value(f64::from(value))
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(1.0)
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .h(px(height))
            .rounded(px(4.0))
            .child(part(ColorRole::PRIMARY).w(relative(value)))
            .child(div().flex_1().h(px(4.0)).rounded_full().bg(tint(ColorRole::ON_SURFACE, 0.2)));
        let Some(on_change) = self.on_change else { return bar.role(Role::ProgressIndicator) };
        let handle = div()
            .absolute()
            .left(relative(value))
            .ml(px(-2.0))
            .w(px(4.0))
            .h(px(height.min(14.0)))
            .rounded(px(2.0))
            .bg(color(ColorRole::PRIMARY));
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
                on_change((value + step).clamp(0.0, 1.0), window, cx);
            })
        };
        let (step, more, less) = (self.step, by.clone(), by.clone());
        let (pressed_at, pressed, reset) = (at.clone(), on_change.clone(), self.on_reset);
        let usual = self.usual.map(|usual| {
            let mark = div().absolute().left(relative(usual)).ml(px(-1.0)).w(px(2.0)).h(px(height.min(10.0)));
            mark.rounded_full().bg(color(ColorRole::ON_SURFACE_VARIANT))
        });
        let me = state.entity_id();
        bar.role(Role::Slider)
            .tab_index(0)
            .cursor_pointer()
            .focus_visible(|s| s.shadow(focus_ring()))
            .children(usual)
            .child(handle)
            .child(canvas(move |bounds, _, _| place.set(bounds), |_, (), _, _| ()).absolute().size_full())
            .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                if let Some(reset) = reset.as_ref().filter(|_| e.click_count == 2) {
                    reset(window, cx);
                } else if let Some(value) = pressed_at(e.position.x) {
                    pressed(value, window, cx);
                }
            })
            .on_key_down(move |e, window, cx| {
                let step = match e.keystroke.key.as_str() {
                    "right" | "up" => step,
                    "left" | "down" => -step,
                    _ => return,
                };
                cx.stop_propagation();
                by(step, window, cx);
            })
            .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| more(step, window, cx))
            .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| less(-step, window, cx))
            .when(self.drags, |d| {
                d.on_drag(Dragged(me), move |_, _, _, cx| cx.new(|_| Dragged(me))).on_drag_move(
                    move |e: &DragMoveEvent<Dragged>, window, cx| {
                        if e.drag(cx).0 == me
                            && let Some(value) = at(e.event.position.x)
                        {
                            on_change(value, window, cx);
                        }
                    },
                )
            })
    }
}

/// Exclusive choice between a few options, given as value and label.
pub fn segmented(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    options: impl IntoIterator<Item = (SharedString, SharedString)>,
    selected: impl Into<SharedString>,
    on_change: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    cx: &App,
) -> ConnectedButtonGroup {
    ConnectedButtonGroup::new(id, label)
        .options(options)
        .selected(selected)
        .button_size(button_size(cx))
        .fit_content()
        .on_change(on_change)
}

pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> FilterChip {
    FilterChip::new(id, label).selected(selected).on_toggle(on_toggle)
}

fn field_density(cx: &App) -> TextFieldDensity {
    if cx.ui().metrics().list_row < 40.0 { TextFieldDensity::Compact } else { TextFieldDensity::Default }
}

/// A labelled one-line field; add `error`, `supporting_text` or `input_type` to it.
pub fn text_field(
    id: impl Into<ElementId>,
    state: &Entity<InputState>,
    label: impl Into<SharedString>,
    cx: &App,
) -> TextField {
    TextField::new(id, state).outlined().density(field_density(cx)).label(label).w_full()
}

pub fn text_area(
    id: impl Into<ElementId>,
    state: &Entity<TextareaState>,
    label: impl Into<SharedString>,
    cx: &App,
) -> TextField {
    TextField::multi_line(id, state).outlined().density(field_density(cx)).label(label).w_full()
}

/// The one-line search field of panels and pickers: no label, an icon, a clear button.
#[derive(IntoElement)]
pub struct SearchBox {
    id: ElementId,
    state: Entity<InputState>,
}

impl SearchBox {
    pub fn new(id: impl Into<ElementId>, state: &Entity<InputState>) -> Self {
        Self { id: id.into(), state: state.clone() }
    }
}

impl RenderOnce for SearchBox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        use crate::icons::{Glyph, icon};
        let m = *cx.ui().metrics();
        let height = m.list_row.min(44.0);
        let filled = !self.state.read(cx).value().is_empty();
        let state = self.state.clone();
        div()
            .id(self.id)
            .flex()
            .items_center()
            .w_full()
            .h(px(height))
            .pl(px(height * 0.32))
            .pr(px(2.0))
            .gap(px(m.gap))
            .rounded(cx.ui().radius(height / 2.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .type_scale(Type::Body)
            .child(
                div()
                    .flex_none()
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(icon(Glyph::Search, px(m.icon_small))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(gpui_kit::component::input::Input::new(&self.state).appearance(false).bordered(false).p_0()),
            )
            .when(filled, |d| {
                d.child(
                    crate::base::IconBtn::new("clear", Glyph::Close, cx.tr(crate::Label::Clear))
                        .size(height - 6.0)
                        .icon_size(m.icon_small)
                        .on_click(move |_, window, cx| {
                            state.update(cx, |state, cx| {
                                // Unlike `set_value`, this one tells the owner.
                                state.replace_all("", window, cx);
                                state.focus(window, cx);
                            });
                        }),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    // Not the one of GPUI, which its own attribute would find.
    use super::ThinSlider;
    use core::prelude::v1::test;
    use gpui_kit::{prelude::*, *};
    use std::{cell::RefCell, rc::Rc};

    /// A slider over the whole window, which is 200 wide, and what it was moved to.
    struct Page {
        drags: bool,
        moved: Rc<RefCell<Vec<f32>>>,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let moved = self.moved.clone();
            let slider = ThinSlider::new("slider", "Volume", 0.5, "50%").step(0.25);
            let slider = if self.drags { slider } else { slider.without_drag() };
            let reset = self.moved.clone();
            let slider = slider.usual(0.5, move |_, _| reset.borrow_mut().push(-1.0));
            div().flex().w_full().child(slider.on_change(move |to, _, _| moved.borrow_mut().push(to)))
        }
    }

    #[gpui_kit::test]
    fn a_thin_slider_goes_where_it_is_pressed(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Default::default(), Default::default(), crate::Strings::keys(), cx));
        for drags in [true, false] {
            let moved = Rc::<RefCell<Vec<f32>>>::default();
            let kept = moved.clone();
            let (_, cx) = cx.add_window_view(|_, _| Page { drags, moved: kept });
            cx.simulate_resize(size(px(200.0), px(100.0)));
            cx.run_until_parked();
            let at = |x: f32| point(px(x), px(5.0));
            cx.simulate_mouse_down(at(20.0), MouseButton::Left, Modifiers::default());
            for x in [40.0, 150.0, 300.0] {
                cx.simulate_mouse_move(at(x), MouseButton::Left, Modifiers::default());
            }
            cx.simulate_mouse_up(at(300.0), MouseButton::Left, Modifiers::default());
            let seen = moved.take();
            assert_eq!((seen.first(), seen.last()), (Some(&0.1), Some(if drags { &1.0 } else { &0.1 })), "{seen:?}");
            for click_count in [1, 2] {
                let modifiers = Modifiers::default();
                let (position, button) = (at(20.0), MouseButton::Left);
                cx.simulate_event(MouseDownEvent { position, button, modifiers, click_count, first_mouse: false });
                cx.simulate_event(MouseUpEvent { position, button, modifiers, click_count });
            }
            assert_eq!(moved.take(), [0.1, -1.0], "a double click goes back to the usual value");
            cx.simulate_keystrokes("right left up a");
            assert_eq!(moved.take(), [0.75, 0.25, 0.75], "one step from where it is");
        }
    }
}
