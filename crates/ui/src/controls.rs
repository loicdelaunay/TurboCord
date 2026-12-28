//! Material form controls, sized for the density.

use crate::theme::{ColorRole, Type, TypeExt, UiExt, color};
use gpui_kit::base::input::{InputState, TextareaState};
use gpui_kit::base::slider::SliderState;
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::{
    ButtonSize, ButtonTone, ButtonVariant, ConnectedButtonGroup, FilterChip, MaterialButton, MaterialSlider,
    MaterialSwitch, SliderSize, TextField, TextFieldDensity,
};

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
