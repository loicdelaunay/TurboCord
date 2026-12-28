//! A picture as large as the window allows.

use crate::{
    chat::Medium,
    files,
    i18n::{Translate, popups as t},
    overlay,
};
use gpui_kit::{prelude::*, *};
use turbocord_ui::{
    base::{IconBtn, Tone},
    icons::Glyph,
    media::{Fit, Picture},
    theme::{ColorRole, tint},
};

pub fn open(pictures: Vec<Medium>, index: usize, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Viewer { pictures, index, focus: cx.focus_handle() });
    overlay::dialog(view.clone(), window, cx);
    view.read(cx).focus.clone().focus(window, cx);
}

struct Viewer {
    pictures: Vec<Medium>,
    index: usize,
    focus: FocusHandle,
}

impl Viewer {
    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.pictures.len() as isize;
        self.index = (self.index as isize + by).rem_euclid(count.max(1)) as usize;
        cx.notify();
    }
}

/// The largest size with the proportions of a picture that fits in the window.
fn fitted(dimensions: Option<(u32, u32)>, room: Size<Pixels>) -> Size<Pixels> {
    let Some((w, h)) = dimensions.filter(|(w, h)| *w > 0 && *h > 0) else { return room };
    let (w, h) = (w as f32, h as f32);
    // Small pictures are enlarged a little, not to the point of being blurred.
    let scale = (f32::from(room.width) / w).min(f32::from(room.height) / h).min(2.0);
    size(px((w * scale).max(1.0)), px((h * scale).max(1.0)))
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let several = self.pictures.len() > 1;
        let picture = self.pictures.get(self.index).cloned();
        let bounds = window.bounds().size;
        let room = size((bounds.width - px(120.0)).max(px(80.0)), (bounds.height - px(120.0)).max(px(80.0)));
        let shown = picture.clone().map(|p| {
            div().id("picture").on_click(|_, _, cx| cx.stop_propagation()).child(
                Picture::new(("viewed", self.index), p.full, fitted(p.item.dimensions, room))
                    .fit(Fit::Contain)
                    .radius(px(8.0)),
            )
        });
        let arrow = |id: &'static str, glyph, label, by: isize, cx: &Context<Self>| {
            IconBtn::new(id, glyph, cx.t(label)).size(44.0).tone(Tone::Tonal).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.step(by, cx);
                },
            ))
        };
        let (left, right) = (
            several.then(|| arrow("previous", Glyph::ChevronLeft, t::PREVIOUS, -1, cx)),
            several.then(|| arrow("next", Glyph::ChevronRight, t::NEXT, 1, cx)),
        );
        let actions = picture.map(|p| {
            let (url, saved, name) = (p.url.clone(), p.url, p.name);
            [
                IconBtn::new("open", Glyph::OpenNew, cx.t(t::OPEN_ORIGINAL)).tone(Tone::Tonal).on_click(
                    move |_, _, cx| {
                        cx.stop_propagation();
                        turbocord_ui::open_link(&url, cx);
                    },
                ),
                IconBtn::new("save", Glyph::Download, cx.t(t::SAVE)).tone(Tone::Tonal).on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    files::save_as(saved.to_string(), &name, cx);
                }),
            ]
        });
        div()
            .id("viewer")
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| match e.keystroke.key.as_str() {
                "left" => this.step(-1, cx),
                "right" => this.step(1, cx),
                "escape" => {
                    cx.stop_propagation();
                    window.defer(cx, |window, cx| _ = overlay::close(window, cx));
                }
                _ => {}
            }))
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .p(px(12.0))
            .bg(tint(ColorRole::SCRIM, 0.82))
            .on_click(|_, window, cx| _ = overlay::close(window, cx))
            .child(div().w(px(44.0)).children(left))
            .children(shown)
            .child(div().w(px(44.0)).children(right))
            .child(
                div()
                    .absolute()
                    .top(px(16.0))
                    .right(px(16.0))
                    .flex()
                    .gap(px(8.0))
                    .children(actions.into_iter().flatten()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::fitted;
    use gpui_kit::{px, size};

    #[test]
    fn pictures_fill_the_room_without_being_stretched() {
        let room = size(px(1000.0), px(500.0));
        assert_eq!(fitted(Some((4000, 1000)), room), size(px(1000.0), px(250.0)));
        assert_eq!(fitted(Some((100, 100)), room), size(px(200.0), px(200.0)));
        assert_eq!(fitted(None, room), room);
        assert_eq!(fitted(Some((0, 5)), room), room);
    }
}
