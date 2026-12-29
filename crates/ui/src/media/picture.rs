use super::{Animate, Fit, Key, Media, Source, Ticket};
use crate::icons::{Glyph, icon};
use crate::theme::{ColorRole, color};
use gpui_kit::{prelude::*, *};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Animations advance on a common beat, so that several of them share frames.
const BEAT: Duration = Duration::from_millis(33);
/// The beat is counted from the first animation shown.
static START: OnceLock<Instant> = OnceLock::new();

/// What a picture remembers while it stays in the window.
#[derive(Default)]
pub(super) struct Player {
    showing: Option<(Key, Ticket)>,
    frame: usize,
    /// When the next frame of the animation is due.
    due: Option<Instant>,
    timer: Option<Task<()>>,
    hovered: bool,
}

impl Player {
    fn show(&mut self, key: Key, cx: &mut Context<Self>) {
        if !matches!(&self.showing, Some((k, _)) if *k == key) {
            let ticket = Media::request(&key, cx);
            *self = Self { showing: Some((key, ticket)), hovered: self.hovered, ..Self::default() };
        }
    }

    /// Moves on to the frame of this instant.
    fn advance(&mut self, image: &RenderImage, cx: &App) {
        let now = cx.background_executor().now();
        let delay = |frame| Duration::from(image.delay(frame));
        let Some(due) = self.due else {
            self.due = Some(now + delay(self.frame));
            return;
        };
        if due <= now {
            self.frame = (self.frame + 1) % image.frame_count();
            // Counted from when the frame was due, so that late ones do not add up.
            self.due = Some((due + delay(self.frame)).max(now));
        }
    }

    /// Wakes up once, for the next frame. Only called for pictures in view.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        let (Some(due), None) = (self.due, &self.timer) else { return };
        let now = cx.background_executor().now();
        let start = *START.get_or_init(|| now);
        let beats = due.saturating_duration_since(start).as_nanos().div_ceil(BEAT.as_nanos());
        let wake = start + BEAT * u32::try_from(beats).unwrap_or(0);
        let wait = wake.saturating_duration_since(now).max(Duration::from_millis(1));
        self.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                this.timer = None;
                cx.notify();
            })
            .ok();
        }));
    }

    fn pause(&mut self) {
        self.timer = None;
        self.due = None;
    }
}

/// An image of a fixed size, loaded through [`Media`].
#[derive(IntoElement)]
pub struct Picture {
    id: ElementId,
    source: Source,
    size: Size<Pixels>,
    /// What it is decoded for, when not the size it is drawn at.
    decoded: Option<Size<Pixels>>,
    fit: Fit,
    radius: Corners<Pixels>,
    /// Never wider than what holds it.
    bounded: bool,
    animate: Option<Animate>,
    placeholder: Option<AnyElement>,
    failed: Option<AnyElement>,
}

impl Picture {
    /// `id` must be unique among its siblings.
    pub fn new(id: impl Into<ElementId>, source: impl Into<Source>, size: Size<Pixels>) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            size,
            decoded: None,
            fit: Fit::Cover,
            radius: Corners::default(),
            bounded: false,
            animate: None,
            placeholder: None,
            failed: None,
        }
    }

    pub fn square(id: impl Into<ElementId>, source: impl Into<Source>, side: f32) -> Self {
        Self::new(id, source, size(px(side), px(side)))
    }

    pub fn fit(mut self, fit: Fit) -> Self {
        self.fit = fit;
        self
    }

    /// Decodes it once at this size, whatever the size it is drawn at: for
    /// pictures that are enlarged little by little.
    pub fn decoded_at(mut self, size: Size<Pixels>) -> Self {
        self.decoded = Some(size);
        self
    }

    pub fn radius(mut self, radius: impl Into<Pixels>) -> Self {
        self.radius = Corners::all(radius.into());
        self
    }

    /// For the top of a card, whose own round corners do not cut what is inside: clipping
    /// follows rectangles.
    pub fn heading(mut self, radius: impl Into<Pixels>) -> Self {
        let radius = radius.into();
        self.radius = Corners { top_left: radius, top_right: radius, ..Default::default() };
        self.bounded = true;
        self
    }

    /// Overrides the application's choice.
    pub fn animate(mut self, animate: Animate) -> Self {
        self.animate = Some(animate);
        self
    }

    /// Shown until the image is there; a plain surface by default.
    pub fn placeholder(mut self, element: impl IntoElement) -> Self {
        self.placeholder = Some(element.into_any_element());
        self
    }

    /// Shown when the image cannot be loaded; a broken image by default.
    pub fn failed(mut self, element: impl IntoElement) -> Self {
        self.failed = Some(element.into_any_element());
        self
    }
}

impl RenderOnce for Picture {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let animate = self.animate.unwrap_or(cx.global::<Media>().animate);
        let scale = window.scale_factor();
        let side = |s: Pixels| ((f32::from(s) * scale).ceil() as u32).max(1);
        let decoded = self.decoded.unwrap_or(self.size);
        let key = Key {
            source: self.source,
            size: (side(decoded.width), side(decoded.height)),
            fit: self.fit,
            animated: animate != Animate::Never,
        };
        let player = window.use_keyed_state(self.id.clone(), cx, |_, _| Player::default());
        let moves = window.is_window_active() && !cx.reduce_motion();
        let (image, failed, frame) = player.update(cx, |player, cx| {
            player.show(key, cx);
            let (image, failed) =
                player.showing.as_ref().map_or((None, false), |(_, ticket)| (ticket.image(), ticket.is_failed()));
            match &image {
                Some(image)
                    if image.frame_count() > 1
                        && moves
                        && (animate == Animate::Always || animate == Animate::OnHover && player.hovered) =>
                {
                    player.advance(image, cx);
                }
                _ => player.pause(),
            }
            (image, failed, player.frame)
        });
        let area = div()
            .id(self.id)
            .flex_none()
            .w(self.size.width)
            .when(self.bounded, |d| d.max_w_full())
            .h(self.size.height)
            .rounded_tl(self.radius.top_left)
            .rounded_tr(self.radius.top_right)
            .rounded_bl(self.radius.bottom_left)
            .rounded_br(self.radius.bottom_right);
        let Some(image) = image else {
            return if failed {
                let side = (f32::from(self.size.width.min(self.size.height)) * 0.5).min(32.0);
                area.flex().items_center().justify_center().overflow_hidden().map(|area| match self.failed {
                    Some(element) => area.child(element),
                    None => area
                        .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(icon(Glyph::BrokenImage, px(side))),
                })
            } else {
                area.overflow_hidden().map(|area| match self.placeholder {
                    Some(element) => area.child(element),
                    None => area.bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)),
                })
            };
        };
        let (fit, radius) = (self.fit, self.radius);
        let animated = image.frame_count() > 1;
        let painted = {
            let player = player.clone();
            canvas(
                move |bounds, window, cx| {
                    // Lists also draw rows just outside of the window.
                    if animated && window.content_mask().bounds.intersects(&bounds) {
                        player.update(cx, |player, cx| player.schedule(cx));
                    }
                },
                move |bounds, (), window, _| {
                    let whole = placed(bounds, image.size(frame).map(|s| px(i32::from(s) as f32)), fit);
                    // Failing to upload a texture leaves a hole, and nothing to tell anyone.
                    let _ = window.paint_image(bounds, whole, radius, image, frame, false);
                },
            )
            .size_full()
        };
        area.child(painted).when(animated && animate == Animate::OnHover, |area| {
            area.on_hover(move |hovered, _, cx| {
                player.update(cx, |player, cx| {
                    player.hovered = *hovered;
                    cx.notify();
                });
            })
        })
    }
}

/// Where the whole image goes so that it covers or fits `bounds`, centred.
fn placed(bounds: Bounds<Pixels>, image: Size<Pixels>, fit: Fit) -> Bounds<Pixels> {
    let (x, y) = (bounds.size.width / image.width, bounds.size.height / image.height);
    let scale = match fit {
        Fit::Cover => x.max(y),
        Fit::Contain => x.min(y),
    };
    let size = image.map(|s| s * scale);
    Bounds { origin: bounds.center() - point(size.width / 2.0, size.height / 2.0), size }
}
