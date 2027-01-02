//! A picture as large as the window allows, and closer, with those around it.

use super::{
    album::{self, Album, Edge, Shot, Side, Step},
    reverse,
};
use crate::{
    chat::{Medium, Origin, save},
    clipboard, errors, format,
    i18n::{Translate, media, popups as t},
    keys::{self, SavePicture, ZoomIn, ZoomOut, ZoomReset},
    menus,
    overlay::{self, toast},
    shared::{AppExt, copy, with_window},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, Snowflake};
use turbocord_ui::{
    Media, UiExt,
    base::{IconBtn, Tone, focus_ring},
    icons::{Glyph, icon},
    media::{Fit, Picture, Source},
    overlay::MenuEntry,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// `origin` is the message of the pictures, from which the whole conversation can be gone
/// through.
pub fn open(pictures: Vec<Medium>, index: usize, origin: Option<Origin>, window: &mut Window, cx: &mut App) {
    let gallery = origin.is_some() && cx.core().read(|s| s.settings.features.gallery);
    let album = match &origin {
        Some(origin) if gallery => cx.core().read(|s| Album::around(s, origin, pictures, index)),
        _ => Album::alone(pictures, index),
    };
    let view = cx.new(|cx| {
        // However it is closed.
        cx.on_release(|this: &mut Viewer, cx| {
            let pictures = this.decoded();
            with_window(cx, |window, _| forget(pictures, window));
        })
        .detach();
        Viewer {
            album,
            origin,
            gallery,
            zoom: 1.0,
            offset: Point::default(),
            dragged: None,
            moved: false,
            asking: None,
            waiting: None,
            focus: cx.focus_handle(),
        }
    });
    overlay::cover(view.clone(), window, cx);
    view.read(cx).focus.clone().focus(window, cx);
}

struct Viewer {
    album: Album,
    /// The message from which it was opened.
    origin: Option<Origin>,
    /// Goes through the whole conversation, and not only the pictures given.
    gallery: bool,
    /// 1 when the whole picture fits.
    zoom: f32,
    /// Of the centre of the picture from the one of the stage.
    offset: Point<Pixels>,
    /// Where the pointer was, while it holds the picture.
    dragged: Option<Point<Pixels>>,
    /// The press became a drag: its end is not a click.
    moved: bool,
    asking: Option<Task<()>>,
    /// The side to go to once it is known.
    waiting: Option<Side>,
    focus: FocusHandle,
}

/// Around the picture that fits: the buttons above, what is said of it below.
const TOP: f32 = 68.0;
const CAPTION: f32 = 64.0;
const STRIP: f32 = 68.0;
const THUMBNAIL: f32 = 56.0;
/// Narrower windows only have the main buttons, the others are in the menu.
const ROOMY: Pixels = px(640.0);
/// Times the real size, or the size that fits for a small picture.
const MAX_ZOOM: f32 = 8.0;
/// Of the decoded original, that every graphics card accepts.
const MAX_SIDE: f32 = 8192.0;
/// The copy that servers make for the viewer is not larger.
const COPY_SIDE: f32 = 2000.0;
/// Pages without any picture to show that are read in a row.
const PAGES: usize = 3;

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

/// A step of zoom, which stops at the real size on its way. `real` is the zoom that shows it.
fn next_zoom(zoom: f32, by: f32, real: f32) -> f32 {
    let to = zoom * by;
    if (zoom < real * 0.99 && to > real) || (zoom > real * 1.01 && to < real) { real } else { to }
}

/// The size in device pixels at which to decode the original, when what is drawn is
/// larger than the copy decoded to fit. `budget` is in bytes.
fn detail(real: (u32, u32), fitted: f32, drawn: f32, copy: f32, budget: usize) -> Option<(f32, f32)> {
    let (w, h) = (real.0 as f32, real.1 as f32);
    // Both widths of what is already there: a copy is never enlarged.
    let known = fitted.min(copy / w.max(h).max(1.0) * w).min(w);
    if drawn <= known * 1.05 || w <= known * 1.05 {
        return None;
    }
    let most = (budget as f32 / 4.0 / (w * h)).sqrt().min(MAX_SIDE / w.max(h)).min(1.0);
    Some(((w * most).floor(), (h * most).floor())).filter(|(w, _)| *w > known)
}

impl Viewer {
    fn step(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.decoded();
        let mut step = self.album.step(side);
        if step == Step::Nothing {
            match &self.origin {
                Some(origin) if self.gallery && side == Side::Newer => {
                    let channel = origin.channel;
                    cx.core().read(|s| self.album.catch_up(s, channel));
                    step = self.album.step(side);
                }
                _ if self.gallery => {}
                _ => {
                    // The few pictures of a message go round.
                    self.album.go(if side == Side::Older { self.album.len() } else { 0 });
                    step = Step::Done;
                }
            }
        }
        self.waiting = (step == Step::Ask(side)).then_some(side);
        if step == Step::Done {
            self.shown(before, window, cx);
        }
        if self.waiting.is_some() || step == Step::Done && self.album.nears(side) {
            self.ask(side, window, cx);
        }
        cx.notify();
    }

    fn go(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.decoded();
        let side = if index < self.album.index() { Side::Older } else { Side::Newer };
        self.album.go(index);
        self.waiting = None;
        self.shown(before, window, cx);
        if self.album.nears(side) {
            self.ask(side, window, cx);
        }
    }

    /// Another picture is there.
    fn shown(&mut self, before: Vec<Source>, window: &mut Window, cx: &mut Context<Self>) {
        (self.zoom, self.offset, self.dragged) = (1.0, Point::default(), None);
        forget(before, window);
        cx.notify();
    }

    /// Where the large pictures that are in memory come from: the current one and its neighbours.
    fn decoded(&self) -> Vec<Source> {
        let all = self.album.current().into_iter().chain(self.album.neighbours().map(|(_, s)| s));
        all.flat_map(|s| [s.medium.full.clone(), s.medium.sharp.clone()]).collect()
    }

    /// Looks for the pictures that follow. One question at a time, and only when one moves.
    fn ask(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(origin), Edge::After(mut last), None) = (&self.origin, self.album.edge(side), &self.asking) else {
            return;
        };
        let channel = origin.channel;
        let core = cx.core().clone();
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let place = core.read(|s| s.guild_of(channel).unwrap_or(channel));
            let (mut found, mut edge) = (Vec::new(), Edge::After(last));
            let mut failure = None;
            for _ in 0..PAGES {
                let query = core.read(|s| album::query(s, channel, side, last));
                match core.search(place, query).await {
                    Ok(answer) => (found, edge) = core.read(|s| album::page(s, channel, side, last, answer)),
                    Err(e) => failure = Some(e),
                }
                match edge {
                    Edge::After(next) if found.is_empty() && failure.is_none() => last = next,
                    _ => break,
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.asking = None;
                this.album.add(side, found, edge);
                match this.waiting.take() {
                    Some(wanted) if wanted != side => this.step(wanted, window, cx),
                    Some(_) => match failure {
                        Some(e) => toast(errors::describe(&e, cx.lang()), cx),
                        None if this.album.step(side) == Step::Done => this.shown(Vec::new(), window, cx),
                        None => {}
                    },
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    /// Where the picture that fits goes.
    fn stage(&self, window: &Window) -> Bounds<Pixels> {
        let bounds = window.bounds().size;
        let side = if bounds.width < ROOMY { px(12.0) } else { px(68.0) };
        let bottom = CAPTION + if self.album.len() > 1 { STRIP } else { 0.0 };
        let room = size(bounds.width - side * 2.0, bounds.height - px(TOP + bottom));
        Bounds::new(point(side, px(TOP)), room.map(|s| s.max(px(80.0))))
    }

    /// Of the picture itself, in its own pixels.
    fn real(shot: &Shot, cx: &App) -> Option<(u32, u32)> {
        let known = shot.medium.item.dimensions.filter(|(w, h)| *w > 0 && *h > 0);
        known.or_else(|| Media::dimensions(&shot.medium.full, cx))
    }

    fn fitted(&self, window: &Window, cx: &App) -> Size<Pixels> {
        fitted(self.album.current().and_then(|s| Self::real(s, cx)), self.stage(window).size)
    }

    /// The zoom that gives a pixel of the screen to each pixel of the picture.
    fn real_zoom(&self, window: &Window, cx: &App) -> Option<f32> {
        let (width, _) = Self::real(self.album.current()?, cx)?;
        Some(width as f32 / (f32::from(self.fitted(window, cx).width) * window.scale_factor()))
    }

    fn max_zoom(&self, window: &Window, cx: &App) -> f32 {
        MAX_ZOOM * self.real_zoom(window, cx).unwrap_or(1.0).max(1.0)
    }

    /// `at` is a position in the window, the centre of the picture by default.
    fn zoom_to(&mut self, zoom: f32, at: Option<Point<Pixels>>, window: &Window, cx: &mut Context<Self>) {
        if self.album.current().is_none_or(|s| s.hidden) {
            return;
        }
        let at = at.map_or_else(Point::default, |at| at - self.stage(window).center());
        let zoom = zoom.clamp(1.0, self.max_zoom(window, cx));
        if zoom == self.zoom {
            return;
        }
        let offset = zoomed(self.offset, self.zoom, zoom, at);
        self.zoom = zoom;
        self.offset = bounded(offset, self.fitted(window, cx).map(|s| s * zoom), window.bounds().size);
        cx.notify();
    }

    fn zoom_by(&mut self, by: f32, window: &Window, cx: &mut Context<Self>) {
        let real = self.real_zoom(window, cx).unwrap_or(1.0);
        self.zoom_to(next_zoom(self.zoom, by, real), None, window, cx);
    }

    /// Between the whole picture and its real size, or closer when it is already there.
    fn toggle_zoom(&mut self, at: Option<Point<Pixels>>, window: &Window, cx: &mut Context<Self>) {
        let real = self.real_zoom(window, cx).filter(|z| *z > 1.2).unwrap_or(2.5);
        self.zoom_to(if self.zoom > 1.0 { 1.0 } else { real }, at, window, cx);
    }

    fn drag(&mut self, to: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(from) = self.dragged.replace(to) else { return };
        let step = to - from;
        self.moved |= step != Point::default();
        let shown = self.fitted(window, cx).map(|s| s * self.zoom);
        self.offset = bounded(self.offset + step, shown, window.bounds().size);
        cx.notify();
    }

    fn menu(&self, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let Some(shot) = self.album.current().filter(|s| !s.hidden) else { return };
        let channel = self.origin.as_ref().map(|o| o.channel);
        let place = channel.zip(shot.sent.as_ref().map(|s| s.message));
        menus::picture::open_in_viewer(shot.medium.clone(), channel, at, window, cx, move |cx| {
            let jump = place.map(|(channel, message)| {
                MenuEntry::new(cx.t(media::JUMP), move |window, cx| jump(channel, message, window, cx))
                    .icon(Glyph::Direct)
            });
            jump.into_iter().collect()
        });
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = e.keystroke.modifiers.secondary(cx);
        let hidden = self.album.current().is_some_and(|s| s.hidden);
        let medium = self.album.current().filter(|s| !s.hidden).map(|s| s.medium.clone());
        match (e.keystroke.key.as_str(), medium) {
            ("left", _) => self.step(Side::Older, window, cx),
            ("right", _) => self.step(Side::Newer, window, cx),
            ("+" | "=", _) => self.zoom_by(1.5, window, cx),
            ("-", _) => self.zoom_by(1.0 / 1.5, window, cx),
            ("0", _) => self.zoom_to(1.0, None, window, cx),
            ("1", _) => self.zoom_to(self.real_zoom(window, cx).unwrap_or(1.0), None, window, cx),
            ("c", Some(medium)) if held => clipboard::copy_picture(&medium, cx),
            ("enter" | "space", _) if hidden => self.reveal(cx),
            ("menu", _) => self.menu(self.stage(window).center(), window, cx),
            ("escape", _) => close(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn reveal(&mut self, cx: &mut Context<Self>) {
        self.album.reveal();
        cx.notify();
    }

    /// The current picture, where it is and as large as it is.
    fn picture(&self, shot: &Shot, window: &Window, cx: &Context<Self>) -> AnyElement {
        let stage = self.stage(window);
        let base = self.fitted(window, cx);
        let shown = base.map(|s| s * self.zoom);
        let close = self.zoom > 1.0;
        let place = |d: Stateful<Div>| {
            d.absolute()
                .left(stage.center().x - shown.width / 2.0 + self.offset.x)
                .top(stage.center().y - shown.height / 2.0 + self.offset.y)
        };
        if shot.hidden {
            return place(div().id("spoiler"))
                .role(Role::Button)
                .aria_label(cx.t(media::SHOW_SPOILER))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .w(shown.width)
                .h(shown.height)
                .rounded(px(8.0))
                .cursor_pointer()
                .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                .text_color(color(ColorRole::ON_SURFACE))
                .child(icon(Glyph::VisibilityOff, px(32.0)))
                .child(cx.t(media::SHOW_SPOILER))
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.reveal(cx);
                }))
                .into_any_element();
        }
        let scale = window.scale_factor();
        let medium = &shot.medium;
        // Drawn from what is decoded: only one more when it gets larger than that, and
        // the first stays there until it is ready.
        let drawn = |id: &'static str, source: &Source, decoded| {
            Picture::new(id, source.clone(), shown).fit(Fit::Contain).radius(px(8.0)).decoded_at(decoded)
        };
        let copy = || drawn("whole", &medium.full, base);
        let real = Self::real(shot, cx).filter(|_| !medium.name.to_ascii_lowercase().ends_with(".gif"));
        let side = if medium.full == medium.sharp { f32::MAX } else { COPY_SIDE };
        let sharp = real.and_then(|real| {
            let [fits, wanted] = [base, shown].map(|s| f32::from(s.width) * scale);
            detail(real, fits, wanted, side, Media::max_bytes(cx))
        });
        let image = match sharp {
            Some((w, h)) => {
                drawn("sharp", &medium.sharp, size(px(w / scale), px(h / scale))).placeholder(copy()).failed(copy())
            }
            None => copy(),
        };
        place(div().id("picture"))
            .role(Role::Image)
            .aria_label(medium.item.description.clone().unwrap_or_else(|| medium.name.clone()))
            .when(close, |d| {
                d.cursor(if self.dragged.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            })
            .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                cx.stop_propagation();
                if !std::mem::take(&mut this.moved) && e.click_count() == 2 {
                    this.toggle_zoom(Some(e.position()), window, cx);
                }
            }))
            .child(image)
            .into_any_element()
    }

    fn arrow(&self, side: Side, cx: &Context<Self>) -> Option<AnyElement> {
        let turns = !self.gallery;
        if self.album.len() < 2 && [Side::Older, Side::Newer].iter().all(|s| !self.album.has(*s)) {
            return None;
        }
        let (id, glyph, label) = match side {
            Side::Older => ("previous", Glyph::ChevronLeft, t::PREVIOUS),
            Side::Newer => ("next", Glyph::ChevronRight, t::NEXT),
        };
        let glyph = if self.waiting == Some(side) { Glyph::Progress } else { glyph };
        let arrow = IconBtn::new(id, glyph, cx.t(label))
            .size(44.0)
            .tone(Tone::Tonal)
            .disabled(!turns && !self.album.has(side))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.step(side, window, cx);
            }));
        let arrow = seen(arrow, !turns && !self.album.has(side));
        let holder = div().absolute().top_0().bottom_0().flex().items_center();
        let holder = if side == Side::Older { holder.left(px(12.0)) } else { holder.right(px(12.0)) };
        Some(holder.child(arrow).into_any_element())
    }

    fn buttons(&self, window: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
        let roomy = window.bounds().size.width >= ROOMY;
        let shot = self.album.current().filter(|s| !s.hidden);
        let button = |id: &'static str, glyph, label: SharedString| IconBtn::new(id, glyph, label).tone(Tone::Tonal);
        let mut buttons = Vec::new();
        if let Some(shot) = shot {
            let zoom = |id, glyph, label, by: f32| {
                let end = if by > 1.0 { self.zoom >= self.max_zoom(window, cx) } else { self.zoom <= 1.0 };
                let listener = cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.zoom_by(by, window, cx);
                });
                seen(button(id, glyph, cx.t(label)).disabled(end).on_click(listener), end).into_any_element()
            };
            buttons.extend(roomy.then(|| zoom("zoom-out", Glyph::ZoomOut, media::ZOOM_OUT, 1.0 / 1.5)));
            buttons.extend(self.real_zoom(window, cx).map(|real| self.level(real, cx)));
            buttons.extend(roomy.then(|| zoom("zoom-in", Glyph::ZoomIn, media::ZOOM_IN, 1.5)));
            let channel = self.origin.as_ref().map(|o| o.channel);
            let place = channel.zip(shot.sent.as_ref().map(|s| s.message));
            if let Some((channel, message)) = place.filter(|_| roomy) {
                let jump = button("jump", Glyph::Direct, cx.t(media::JUMP)).on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    jump(channel, message, window, cx);
                });
                buttons.push(jump.into_any_element());
            }
            if let Some(url) = reverse::address(&shot.medium, cx).filter(|_| roomy) {
                let search = button("search", Glyph::ImageSearch, cx.t(media::REVERSE_SEARCH));
                let search = search.on_click(move |e, window, cx| {
                    cx.stop_propagation();
                    let url = url.clone();
                    overlay::menu(e.position(), window, cx, move |_, cx| menus::picture::services(&url, channel, cx));
                });
                buttons.push(search.into_any_element());
            }
            if roomy {
                let copied = shot.medium.clone();
                let picture = button("copy", Glyph::Copy, cx.t(media::COPY_PICTURE)).on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    clipboard::copy_picture(&copied, cx);
                });
                let (linked, opened) = (shot.medium.url.clone(), shot.medium.url.clone());
                let link = button("link", Glyph::Link, cx.t(media::COPY_LINK)).on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    copy(linked.to_string(), cx);
                });
                let open = button("open", Glyph::OpenNew, cx.t(t::OPEN_ORIGINAL)).on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    turbocord_ui::open_link(&opened, cx);
                });
                buttons.extend([picture, link, open].map(IntoElement::into_any_element));
            } else {
                let more = cx.listener(|this, e: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.menu(e.position(), window, cx);
                });
                let more = button("more", Glyph::More, cx.t(crate::i18n::menus::MORE)).on_click(more);
                buttons.push(more.into_any_element());
            }
            let saved = shot.medium.clone();
            let save = button("save", Glyph::Download, cx.t(t::SAVE)).on_click(move |_, _, cx| {
                cx.stop_propagation();
                save(&saved, cx);
            });
            buttons.push(save.into_any_element());
        }
        let close = |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            close(window, cx);
        };
        buttons.push(button("close", Glyph::Close, cx.t(media::CLOSE)).on_click(close).into_any_element());
        buttons
    }

    /// How large the picture is drawn, and the way to its real size and back.
    fn level(&self, real: f32, cx: &Context<Self>) -> AnyElement {
        let percent = (self.zoom / real * 100.0).round() as u32;
        let action = cx.t(if self.zoom > 1.0 { media::WHOLE_PICTURE } else { media::ACTUAL_SIZE });
        let side = px(cx.ui().metrics().touch_target);
        div()
            .id("level")
            .role(Role::Button)
            .aria_label(media::zoom_level(cx.lang(), percent, &action))
            .tab_index(0)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(side)
            .w(px(58.0))
            .rounded(side / 2.0)
            .bg(color(ColorRole::SECONDARY_CONTAINER))
            .text_color(color(ColorRole::ON_SECONDARY_CONTAINER))
            .type_scale(Type::Label)
            .cursor_pointer()
            .focus_visible(|s| s.shadow(focus_ring()))
            .tooltip(turbocord_ui::base::tip(action))
            .child(format!("{percent} %"))
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.toggle_zoom(None, window, cx);
            }))
            .into_any_element()
    }

    /// What it is, who sent it and when, and its place among the others.
    fn caption(&self, shot: &Shot, cx: &App) -> AnyElement {
        let lang = cx.lang();
        let text = shot.medium.item.description.clone().unwrap_or_else(|| shot.medium.name.clone());
        let mut details = Vec::new();
        if let Some(sent) = &shot.sent {
            details.push(sent.author.to_string());
            details.push(format::message_time(lang, &format::local(sent.at), format::now().date()));
        }
        let (place, count, more) = self.album.place();
        details.extend(match () {
            _ if more => Some(media::position_or_more(lang, place, count)),
            _ if count < 2 => None,
            _ if self.gallery => Some(media::position(lang, place, count)),
            _ => Some(media::position(lang, self.album.index() + 1, count)),
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .max_w_full()
            .px(px(14.0))
            .py(px(4.0))
            .rounded(px(12.0))
            .bg(tint(ColorRole::SCRIM, 0.5))
            .text_color(white())
            .child(div().max_w_full().truncate().type_scale(Type::Body).child(text))
            .when(!details.is_empty(), |d| {
                let line = div().id("details").role(Role::Status).max_w_full().truncate().type_scale(Type::Small);
                d.child(line.child(details.join(" · ")))
            })
            .into_any_element()
    }

    /// The pictures around the current one.
    fn strip(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        const GAP: f32 = 6.0;
        let room = f32::from(window.bounds().size.width) - 32.0;
        let fit = ((room / (THUMBNAIL + GAP)) as usize).clamp(1, 15);
        let (len, index) = (self.album.len(), self.album.index());
        let start = index.saturating_sub(fit / 2).min(len.saturating_sub(fit));
        let radius = cx.ui().radius(8.0);
        let thumbnails = (start..len.min(start + fit)).filter_map(|i| {
            let shot = self.album.get(i)?;
            let when = shot.sent.as_ref().map(|s| {
                let time = format::message_time(cx.lang(), &format::local(s.at), format::now().date());
                SharedString::from(media::picture_by(cx.lang(), &s.author, time))
            });
            let current = i == index;
            // Counted from the end, which does not move when older ones arrive.
            let thumbnail = div()
                .id(("thumbnail", len - i))
                .role(Role::Button)
                .aria_label(when.unwrap_or_else(|| shot.medium.name.clone()))
                .aria_selected(current)
                .tab_index(0)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(THUMBNAIL))
                .rounded(radius)
                .border_2()
                .border_color(if current { color(ColorRole::PRIMARY).into() } else { transparent_black() })
                .when(!current, |d| d.opacity(0.65).hover(|s| s.opacity(1.0)))
                .cursor_pointer()
                .focus_visible(|s| s.shadow(focus_ring()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.go(i, window, cx);
                }));
            Some(if shot.hidden {
                let quiet = thumbnail.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST));
                quiet.text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(icon(Glyph::VisibilityOff, px(20.0)))
            } else {
                let source = shot.medium.item.source.clone();
                let still = turbocord_ui::media::Animate::Never;
                thumbnail
                    .child(Picture::square("still", source, THUMBNAIL - 4.0).radius(radius - px(2.0)).animate(still))
            })
        });
        div()
            .id("strip")
            .role(Role::Group)
            .aria_label(cx.t(media::PICTURES))
            .flex()
            .h(px(STRIP - 8.0))
            .items_end()
            .gap(px(GAP))
            .children(thumbnails.collect::<Vec<_>>())
            .into_any_element()
    }

    /// Loads the pictures on both sides, out of sight. Nothing is drawn nor moves there.
    fn ready(&self, window: &Window, cx: &App) -> Vec<AnyElement> {
        let room = self.stage(window).size;
        let near = self.album.neighbours().filter(|(_, s)| !s.hidden).map(|(i, shot)| {
            let area = fitted(Self::real(shot, cx), room);
            let picture = Picture::new("whole", shot.medium.full.clone(), area).fit(Fit::Contain);
            div().id(("near", self.album.len() - i)).absolute().left(px(-1e5)).invisible().child(picture)
        });
        near.map(IntoElement::into_any_element).collect()
    }
}

/// A button that is disabled loses its surface, and light themes write dark on what is
/// always dark here.
fn seen(button: IconBtn, disabled: bool) -> Div {
    div().flex_none().rounded_full().when(disabled, |d| d.bg(tint(ColorRole::SECONDARY_CONTAINER, 0.5))).child(button)
}

fn close(window: &mut Window, cx: &mut App) {
    window.defer(cx, |window, cx| _ = overlay::close(window, cx));
}

/// Goes to the message, away from all that is over it.
fn jump(channel: Key, message: Snowflake, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| {
        while overlay::close(window, cx) {}
        crate::shell::jump(channel, message, cx);
    });
}

/// Frees at once those of these pictures that are no longer shown, which is only known
/// two drawings later.
fn forget(pictures: Vec<Source>, window: &mut Window) {
    window.on_next_frame(move |window, _| {
        window.refresh();
        window.on_next_frame(move |window, _| {
            window.refresh();
            window.on_next_frame(move |_, cx| Media::forget(cx, |source, _| pictures.contains(source)));
        });
    });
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
        let shot = self.album.current();
        let buttons = self.buttons(window, cx);
        // Zoomed in, the picture has the whole window.
        let strip = (self.album.len() > 1 && self.zoom <= 1.0).then(|| self.strip(window, cx));
        let below = div()
            .absolute()
            .bottom(px(8.0))
            .left(px(16.0))
            .right(px(16.0))
            .flex()
            .flex_col()
            .items_center()
            .children(shot.map(|s| self.caption(s, cx)))
            .children(strip);
        div()
            .id("viewer")
            .role(Role::Dialog)
            .occlude()
            .track_focus(&self.focus)
            .key_context(keys::VIEWER)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &SavePicture, _, cx| {
                if let Some(shot) = this.album.current().filter(|s| !s.hidden) {
                    save(&shot.medium, cx);
                }
            }))
            // Those of the whole window are about the picture here.
            .on_action(cx.listener(|this, _: &ZoomIn, window, cx| this.zoom_by(1.5, window, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, window, cx| this.zoom_by(1.0 / 1.5, window, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, window, cx| this.zoom_to(1.0, None, window, cx)))
            .size_full()
            .overflow_hidden()
            .bg(tint(ColorRole::SCRIM, 0.86))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                let turned = f32::from(e.delta.pixel_delta(px(20.0)).y);
                this.zoom_to(this.zoom * (turned / 120.0).exp(), Some(e.position), window, cx);
                cx.stop_propagation();
            }))
            .on_pinch(cx.listener(|this, e: &PinchEvent, window, cx| {
                this.zoom_to(this.zoom * (1.0 + e.delta).max(0.1), Some(e.position), window, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    (this.dragged, this.moved) = ((this.zoom > 1.0).then_some(e.position), false);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, window, cx| this.menu(e.position, window, cx)),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    this.drag(e.position, window, cx)
                } else {
                    this.dragged = None
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.dragged = None;
                    cx.notify();
                }),
            )
            .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                // Neither the end of a drag nor a key is a click next to the picture.
                if !std::mem::take(&mut this.moved) && !matches!(e, ClickEvent::Keyboard(_)) {
                    close(window, cx);
                }
            }))
            .children(self.ready(window, cx))
            .children(shot.map(|s| self.picture(s, window, cx)))
            .children(self.arrow(Side::Older, cx))
            .children(self.arrow(Side::Newer, cx))
            .child(div().absolute().top(px(12.0)).right(px(12.0)).flex().gap(px(6.0)).children(buttons))
            .child(below)
    }
}

#[cfg(test)]
mod tests {
    use super::{bounded, detail, fitted, next_zoom, zoomed};
    use gpui_kit::{Point, point, px, size};

    #[test]
    fn zooming_stops_at_the_real_size() {
        assert_eq!(next_zoom(1.0, 1.5, 4.0), 1.5);
        assert_eq!(next_zoom(3.0, 1.5, 4.0), 4.0);
        assert_eq!(next_zoom(4.0, 1.5, 4.0), 6.0);
        assert_eq!(next_zoom(5.0, 1.0 / 1.5, 4.0), 4.0);
    }

    #[test]
    fn the_original_is_only_decoded_when_it_shows_more() {
        const BUDGET: usize = 48 << 20;
        let photo = (4032, 3024);
        assert_eq!(detail(photo, 1000.0, 1000.0, 2000.0, BUDGET), None, "it fits");
        assert_eq!(detail(photo, 1000.0, 1500.0, 2000.0, BUDGET), Some((4032.0, 3024.0)), "whole");
        assert_eq!(detail((900, 600), 1000.0, 4000.0, f32::MAX, BUDGET), None, "there is no more to see");
        // A larger window than the copy of the server.
        assert!(detail(photo, 3000.0, 3000.0, 2000.0, BUDGET).is_some());
        assert_eq!(detail(photo, 3000.0, 3000.0, f32::MAX, BUDGET), None);
        // Within the budget and what graphics cards take, still in proportion.
        let (w, h) = detail((16000, 12000), 1000.0, 9000.0, 2000.0, BUDGET).unwrap();
        assert!((w * h * 4.0) as usize <= BUDGET && (w / h - 4.0 / 3.0).abs() < 0.01, "{w} x {h}");
        assert_eq!(detail((1000, 16000), 60.0, 900.0, 2000.0, BUDGET), Some((512.0, 8192.0)));
    }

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
