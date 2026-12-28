//! A picture as large as the window allows, and closer.

use crate::{
    chat::Medium,
    files,
    i18n::{Translate, media, popups as t},
    overlay,
    shared::copy,
};
use gpui_kit::{prelude::*, *};
use turbocord_ui::{
    base::{IconBtn, Tone},
    icons::Glyph,
    media::{Fit, Picture},
    theme::{ColorRole, Type, TypeExt, tint},
};

pub fn open(pictures: Vec<Medium>, index: usize, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Viewer {
        pictures,
        index,
        zoom: 1.0,
        offset: Point::default(),
        dragged: None,
        moved: false,
        focus: cx.focus_handle(),
    });
    overlay::dialog(view.clone(), window, cx);
    view.read(cx).focus.clone().focus(window, cx);
}

struct Viewer {
    pictures: Vec<Medium>,
    index: usize,
    /// 1 when the whole picture fits.
    zoom: f32,
    /// Of the centre of the picture from the one of the window.
    offset: Point<Pixels>,
    /// Where the pointer was, while it holds the picture.
    dragged: Option<Point<Pixels>>,
    /// The press became a drag: its end is not a click.
    moved: bool,
    focus: FocusHandle,
}

const MAX_ZOOM: f32 = 8.0;
/// Decoded once at this many times the fitted size, then stretched.
const DETAIL: f32 = 2.5;

/// Zooming keeps what is under the pointer where it is. `at` is from the centre.
fn zoomed(offset: Point<Pixels>, zoom: f32, to: f32, at: Point<Pixels>) -> Point<Pixels> {
    let ratio = to / zoom;
    point(at.x - (at.x - offset.x) * ratio, at.y - (at.y - offset.y) * ratio)
}

/// At least a part of the picture stays in the window.
fn bounded(offset: Point<Pixels>, picture: Size<Pixels>, window: Size<Pixels>) -> Point<Pixels> {
    let clamp = |at: Pixels, picture: Pixels, window: Pixels| {
        let free = ((picture - window) / 2.0 + px(60.0)).max(px(0.0));
        if picture <= window { px(0.0) } else { at.clamp(-free, free) }
    };
    point(clamp(offset.x, picture.width, window.width), clamp(offset.y, picture.height, window.height))
}

impl Viewer {
    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.pictures.len() as isize;
        self.index = (self.index as isize + by).rem_euclid(count.max(1)) as usize;
        (self.zoom, self.offset) = (1.0, Point::default());
        cx.notify();
    }

    fn fitted(&self, window: &Window) -> Size<Pixels> {
        let bounds = window.bounds().size;
        let room = size((bounds.width - px(120.0)).max(px(80.0)), (bounds.height - px(120.0)).max(px(80.0)));
        fitted(self.pictures.get(self.index).and_then(|p| p.item.dimensions), room)
    }

    /// `at` is a position in the window, its centre by default.
    fn zoom_to(&mut self, zoom: f32, at: Option<Point<Pixels>>, window: &Window, cx: &mut Context<Self>) {
        let bounds = window.bounds().size;
        let centre = point(bounds.width / 2.0, bounds.height / 2.0);
        let at = at.map_or_else(Point::default, |at| at - centre);
        let zoom = zoom.clamp(1.0, MAX_ZOOM);
        let offset = zoomed(self.offset, self.zoom, zoom, at);
        self.zoom = zoom;
        self.offset = bounded(offset, self.fitted(window).map(|s| s * zoom), bounds);
        cx.notify();
    }

    fn drag(&mut self, to: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(from) = self.dragged.replace(to) else { return };
        let step = to - from;
        self.moved |= step != Point::default();
        let shown = self.fitted(window).map(|s| s * self.zoom);
        self.offset = bounded(self.offset + step, shown, window.bounds().size);
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = e.keystroke.modifiers.secondary(cx);
        match e.keystroke.key.as_str() {
            "left" => self.step(-1, cx),
            "right" => self.step(1, cx),
            "+" | "=" => self.zoom_to(self.zoom * 1.5, None, window, cx),
            "-" => self.zoom_to(self.zoom / 1.5, None, window, cx),
            "0" => self.zoom_to(1.0, None, window, cx),
            "c" if held => {
                if let Some(picture) = self.pictures.get(self.index) {
                    copy(picture.url.to_string(), cx);
                }
            }
            "s" if held => {
                if let Some(picture) = self.pictures.get(self.index).cloned() {
                    files::save_as(picture.url.to_string(), &picture.name, cx);
                }
            }
            "escape" => window.defer(cx, |window, cx| _ = overlay::close(window, cx)),
            _ => return,
        }
        cx.stop_propagation();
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
        let base = self.fitted(window);
        let shown_size = base.map(|s| s * self.zoom);
        let close = self.zoom > 1.0;
        let shown = picture.clone().map(|p| {
            let mut image = Picture::new(("viewed", self.index), p.full, shown_size).fit(Fit::Contain).radius(px(8.0));
            if close {
                // In two steps rather than at each notch of the wheel, which would
                // decode the picture again every time.
                image = image.decoded_at(base.map(|s| s * DETAIL));
            }
            div()
                .id("picture")
                .absolute()
                .left((bounds.width - shown_size.width) / 2.0 + self.offset.x)
                .top((bounds.height - shown_size.height) / 2.0 + self.offset.y)
                .when(close, |d| d.cursor(CursorStyle::ClosedHand))
                .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if !std::mem::take(&mut this.moved) && e.click_count() == 2 {
                        let to = if this.zoom > 1.0 { 1.0 } else { DETAIL };
                        this.zoom_to(to, Some(e.position()), window, cx);
                    }
                }))
                .child(image)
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
        let zoom = |id: &'static str, glyph, label, by: f32, cx: &Context<Self>| {
            let end = if by > 1.0 { self.zoom >= MAX_ZOOM } else { self.zoom <= 1.0 };
            IconBtn::new(id, glyph, cx.t(label)).tone(Tone::Tonal).disabled(end).on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.zoom_to(this.zoom * by, None, window, cx);
                },
            ))
        };
        let mut actions = vec![
            zoom("zoom-out", Glyph::ZoomOut, media::ZOOM_OUT, 1.0 / 1.5, cx),
            zoom("zoom-in", Glyph::ZoomIn, media::ZOOM_IN, 1.5, cx),
        ];
        if let Some(p) = &picture {
            let (linked, opened, saved, name) = (p.url.clone(), p.url.clone(), p.url.clone(), p.name.clone());
            actions.extend([
                IconBtn::new("link", Glyph::Link, cx.t(media::COPY_LINK)).tone(Tone::Tonal).on_click(
                    move |_, _, cx| {
                        cx.stop_propagation();
                        copy(linked.to_string(), cx);
                    },
                ),
                IconBtn::new("open", Glyph::OpenNew, cx.t(t::OPEN_ORIGINAL)).tone(Tone::Tonal).on_click(
                    move |_, _, cx| {
                        cx.stop_propagation();
                        turbocord_ui::open_link(&opened, cx);
                    },
                ),
                IconBtn::new("save", Glyph::Download, cx.t(t::SAVE)).tone(Tone::Tonal).on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    files::save_as(saved.to_string(), &name, cx);
                }),
            ]);
        }
        actions.push(IconBtn::new("close", Glyph::Close, cx.t(media::CLOSE)).tone(Tone::Tonal).on_click(
            |_, window, cx| {
                cx.stop_propagation();
                overlay::close(window, cx);
            },
        ));
        let caption = picture.map(|p| {
            let place = several.then(|| media::position(cx.lang(), self.index + 1, self.pictures.len()));
            let text = p.item.description.clone().unwrap_or(p.name);
            div()
                .absolute()
                .bottom(px(14.0))
                .left(px(80.0))
                .right(px(80.0))
                .flex()
                .justify_center()
                .gap(px(10.0))
                .text_color(white())
                .type_scale(Type::Small)
                .children(place)
                .child(div().min_w_0().truncate().child(text))
        });
        div()
            .id("viewer")
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .overflow_hidden()
            .bg(tint(ColorRole::SCRIM, 0.86))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                let turned = f32::from(e.delta.pixel_delta(px(20.0)).y);
                this.zoom_to(this.zoom * (turned / 120.0).exp(), Some(e.position), window, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, _| {
                    (this.dragged, this.moved) = (Some(e.position).filter(|_| this.zoom > 1.0), false);
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    this.drag(e.position, window, cx)
                } else {
                    this.dragged = None
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.dragged = None))
            .on_click(cx.listener(|this, _, window, cx| {
                // The end of a drag is not a click next to the picture.
                if !std::mem::take(&mut this.moved) {
                    window.defer(cx, |window, cx| _ = overlay::close(window, cx));
                }
            }))
            .children(shown)
            .child(div().absolute().left(px(12.0)).top_0().bottom_0().flex().items_center().children(left))
            .child(div().absolute().right(px(12.0)).top_0().bottom_0().flex().items_center().children(right))
            .child(div().absolute().top(px(16.0)).right(px(16.0)).flex().gap(px(8.0)).children(actions))
            .children(caption)
    }
}

#[cfg(test)]
mod tests {
    use super::{bounded, fitted, zoomed};
    use gpui_kit::{Point, point, px, size};

    #[test]
    fn what_is_under_the_pointer_stays_there() {
        let at = point(px(100.0), px(-50.0));
        let near = zoomed(Point::default(), 1.0, 2.0, at);
        assert_eq!(near, point(px(-100.0), px(50.0)));
        assert_eq!(zoomed(near, 2.0, 1.0, at), Point::default(), "and back");
    }

    #[test]
    fn a_picture_cannot_leave_the_window() {
        let window = size(px(1000.0), px(800.0));
        let far = point(px(5000.0), px(-5000.0));
        assert_eq!(bounded(far, size(px(900.0), px(700.0)), window), Point::default(), "it fits");
        assert_eq!(bounded(far, size(px(2000.0), px(1600.0)), window), point(px(560.0), px(-460.0)));
    }

    #[test]
    fn pictures_fill_the_room_without_being_stretched() {
        let room = size(px(1000.0), px(500.0));
        assert_eq!(fitted(Some((4000, 1000)), room), size(px(1000.0), px(250.0)));
        assert_eq!(fitted(Some((100, 100)), room), size(px(200.0), px(200.0)));
        assert_eq!(fitted(None, room), room);
        assert_eq!(fitted(Some((0, 5)), room), room);
    }
}
