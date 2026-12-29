//! What plugins add next to a channel, a guild or a person: small avatars, a
//! badge, a tooltip. The application draws it, plugins only describe it.

use crate::avatar::Avatar;
use crate::base::tip;
use crate::channels::Typist;
use crate::theme::{ColorRole, UiExt, color, text_px};
use gpui_kit::{prelude::*, *};

#[derive(Clone, PartialEq, Debug)]
pub struct Ornament {
    pub people: Vec<Typist>,
    pub badge: Option<SharedString>,
    pub tooltip: Option<SharedString>,
    /// Of the ring around the avatars and of the badge.
    pub ink: ColorRole,
}

impl Ornament {
    /// `on` is the surface below, which keeps overlapping avatars apart.
    pub fn render(&self, id: impl Into<ElementId>, side: f32, on: ColorRole, cx: &App) -> Stateful<Div> {
        let ring = (side * 0.1).max(1.0);
        let people = self.people.iter().enumerate().map(|(i, person)| {
            div()
                .flex_none()
                .p(px(ring))
                .rounded_full()
                .bg(color(on))
                .when(i > 0, |d| d.ml(px(-side * 0.35)))
                .child(Avatar::new(("person", i), person.name.clone(), side).image(person.avatar.clone()).letters(1))
        });
        let badge = self.badge.clone().map(|text| {
            div()
                .flex_none()
                .px(px(side * 0.25))
                .rounded_full()
                .bg(color(on))
                .text_color(color(self.ink))
                .text_size(text_px(10.0))
                .line_height(px(side))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        });
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .font_family(cx.ui().font_family())
            .children(people)
            .children(badge)
            .when_some(self.tooltip.clone(), |d, text| d.tooltip(tip(text)))
    }
}
