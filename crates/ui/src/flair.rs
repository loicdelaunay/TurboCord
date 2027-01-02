//! What people show with their name: several colours, the tag of a guild, a picture around
//! their avatar or behind them. And the super reactions, which wear colours too.

use crate::base::{SharedClick, tip};
use crate::media::{Animate, Fit, Media, Picture, Source};
use crate::theme::{ColorRole, color, readable, text_px, tint};
use gpui_kit::{prelude::*, *};
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;

/// Two or three colours, from one end of a name to the other. They never move.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Gradient {
    first: u32,
    middle: Option<u32>,
    last: u32,
}

impl Gradient {
    pub fn two(first: u32, last: u32) -> Self {
        Self { first, middle: None, last }
    }

    pub fn three(first: u32, middle: u32, last: u32) -> Self {
        Self { first, middle: Some(middle), last }
    }

    /// The colour at a place of the name, from 0 to 1.
    fn at(&self, place: f32) -> u32 {
        match self.middle {
            Some(middle) if place < 0.5 => mix(self.first, middle, place * 2.0),
            Some(middle) => mix(middle, self.last, place * 2.0 - 1.0),
            None => mix(self.first, self.last, place),
        }
    }

    /// The ends of a surface that wears it, which can only have two colours.
    pub fn fill(&self, angle: f32) -> Background {
        let stop = |c: u32, at| linear_color_stop(rgb(c), at);
        linear_gradient(angle, stop(self.first, 0.0), stop(self.last, 1.0))
    }
}

fn mix(a: u32, b: u32, place: f32) -> u32 {
    let part = |shift: u32| {
        let (a, b) = ((a >> shift & 0xff) as f32, (b >> shift & 0xff) as f32);
        ((a + (b - a) * place.clamp(0.0, 1.0)).round() as u32) << shift
    };
    part(16) | part(8) | part(0)
}

/// Each letter of a text with its colour: GPUI fills text with one colour at a time, and
/// this costs no more than a line with a few words in bold.
fn letters(text: &str, gradient: Gradient) -> Vec<(std::ops::Range<usize>, u32)> {
    let count = text.graphemes(true).count();
    let last = count.saturating_sub(1).max(1) as f32;
    let all = text.grapheme_indices(true).enumerate();
    all.map(|(i, (at, letter))| (at..at + letter.len(), gradient.at(i as f32 / last))).collect()
}

/// A name in its colours. Without any, it takes that of what holds it.
pub fn name(text: &SharedString, gradient: Option<Gradient>) -> AnyElement {
    let Some(gradient) = gradient else { return text.clone().into_any_element() };
    let ink = |c| HighlightStyle { color: Some(readable(c)), ..Default::default() };
    let letters = letters(text, gradient).into_iter().map(|(range, c)| (range, ink(c)));
    StyledText::new(text.clone()).with_highlights(letters).into_any_element()
}

/// Everything someone shows with their name, for the rows that name them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Flair {
    pub gradient: Option<Gradient>,
    pub tag: Option<GuildTag>,
    pub decoration: Option<Decoration>,
    /// Only in lists.
    pub nameplate: Option<Nameplate>,
}

/// The tag of a guild, with its little picture.
#[derive(Clone, PartialEq, Debug)]
pub struct GuildTag {
    pub tag: SharedString,
    pub badge: Option<Source>,
    /// Which guild it is, as a tooltip.
    pub label: SharedString,
}

impl GuildTag {
    pub fn render(self, on_click: Option<SharedClick>) -> Stateful<Div> {
        let badge = self.badge.map(|badge| {
            let side = 12.0;
            Picture::square("badge", badge, side).fit(Fit::Contain).placeholder(div()).failed(div())
        });
        div()
            .id("guild-tag")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(3.0))
            .px(px(4.0))
            .rounded(px(4.0))
            .bg(tint(ColorRole::ON_SURFACE, 0.1))
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .text_size(text_px(10.0))
            .line_height(text_px(15.0))
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .aria_label(format!("{}, {}", self.tag, self.label))
            .tooltip(tip(self.label))
            .children(badge)
            .child(self.tag)
            .when_some(on_click, |d, f| {
                d.cursor_pointer()
                    .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.18)))
                    .on_click(move |e, window, cx| f(e, window, cx))
            })
    }
}

/// A picture around an avatar, a little larger than it.
#[derive(Clone, PartialEq, Debug)]
pub struct Decoration {
    pub still: Source,
    /// The same when it moves. Only read while it does: a hundred small pictures weigh.
    pub moving: Option<Source>,
    /// Stays still unless the pictures always move: for lists, where there are many.
    pub quiet: bool,
}

/// How much larger than the avatar, as Discord draws them.
const AROUND: f32 = 1.2;

impl Decoration {
    /// Around an avatar of that side, whose place is relative.
    pub(crate) fn around(self, side: f32) -> impl IntoElement {
        let out = side * (AROUND - 1.0) / 2.0;
        div().absolute().top(px(-out)).left(px(-out)).child(Ring { decoration: self, side: side * AROUND })
    }
}

#[derive(IntoElement)]
struct Ring {
    decoration: Decoration,
    side: f32,
}

impl RenderOnce for Ring {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hovered = window.use_keyed_state("decoration-hover", cx, |_, _| false);
        let wanted = Media::animate(cx);
        let on_hover = wanted == Animate::OnHover && !self.decoration.quiet && self.decoration.moving.is_some();
        let moves = wanted == Animate::Always || on_hover && *hovered.read(cx);
        let picture = |id: &'static str, source, animate| {
            Picture::square(id, source, self.side).fit(Fit::Contain).animate(animate).placeholder(div()).failed(div())
        };
        let still = || picture("still", self.decoration.still.clone(), Animate::Never);
        let shown = match self.decoration.moving.clone().filter(|_| moves) {
            // The still one holds the place meanwhile.
            Some(moving) => picture("moving", moving, Animate::Always).placeholder(still()).failed(still()),
            None => still(),
        };
        div().id("decoration").child(shown).when(on_hover, |d| {
            d.on_hover(move |over, _, cx| {
                hovered.update(cx, |hovered, cx| {
                    *hovered = *over;
                    cx.notify();
                });
            })
        })
    }
}

/// A picture behind someone in a list, and the colour it comes with.
#[derive(Clone, PartialEq, Debug)]
pub struct Nameplate {
    pub image: Option<Source>,
    pub rgb: u32,
}

/// Width over height of those of Discord.
const PLATE: f32 = 448.0 / 84.0;

impl Nameplate {
    /// Fills a row whose place is relative, without hiding what is written on `surface`.
    pub(crate) fn behind(self, height: f32, radius: Pixels, surface: ColorRole) -> Div {
        let side = |opacity| linear_color_stop(tint(surface, opacity), if opacity > 0.5 { 0.3 } else { 1.0 });
        let veil = linear_gradient(90.0, side(0.88), side(0.1));
        let ground = Hsla::from(rgb(self.rgb));
        let ground = linear_gradient(
            90.0,
            linear_color_stop(ground.opacity(0.04), 0.0),
            linear_color_stop(ground.opacity(0.3), 1.0),
        );
        let picture = self.image.map(|image| {
            let bounds = size(px(height * PLATE), px(height));
            div().absolute().top_0().right_0().child(
                Picture::new("nameplate", image, bounds)
                    .animate(Animate::Never)
                    .radius(radius)
                    .placeholder(div())
                    .failed(div()),
            )
        });
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .rounded(radius)
            .bg(ground)
            .children(picture)
            .child(div().absolute().inset_0().rounded(radius).bg(veil))
    }
}

// ---- Super reactions --------------------------------------------------------

/// What makes a reaction a super one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Burst {
    /// Of the emoji, as the server found them. May be empty.
    pub colors: Vec<u32>,
}

/// `#rrggbb`.
pub fn hex(text: &str) -> Option<u32> {
    let digits = text.trim().strip_prefix('#').filter(|d| d.len() == 6)?;
    u32::from_str_radix(digits, 16).ok()
}

impl Burst {
    /// The colours, or those of the theme.
    fn inks(&self) -> Vec<Hsla> {
        if self.colors.is_empty() {
            return vec![color(ColorRole::PRIMARY).into(), color(ColorRole::TERTIARY).into()];
        }
        self.colors.iter().map(|c| rgb(*c).into()).collect()
    }

    /// The ground of its chip: light enough for the count to be read.
    pub(crate) fn ground(&self) -> Background {
        let inks = self.inks();
        let stop = |ink: Option<&Hsla>, at| linear_color_stop(ink.copied().unwrap_or_default().opacity(0.34), at);
        linear_gradient(120.0, stop(inks.first(), 0.0), stop(inks.last(), 1.0))
    }

    pub(crate) fn ring(&self, mine: bool) -> Hsla {
        self.inks().first().copied().unwrap_or_default().opacity(if mine { 1.0 } else { 0.5 })
    }
}

/// How long a super reaction bursts.
const BURST: Duration = Duration::from_millis(750);
const SPARKS: usize = 10;

/// What a chip remembers, to burst when one more comes while it is on screen.
struct Seen {
    count: u32,
    /// How many times it did, which tells each burst from the one before.
    bursts: usize,
}

/// Sparks that leave a chip once, when its count has grown since it was last drawn. They
/// say nothing that the count does not: none without animations.
#[derive(IntoElement)]
pub(crate) struct Sparks {
    pub burst: Burst,
    pub count: u32,
}

impl RenderOnce for Sparks {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.count;
        let seen = window.use_keyed_state("sparks", cx, |_, _| Seen { count, bursts: 0 });
        let quiet = Media::animate(cx) == Animate::Never || cx.reduce_motion();
        let bursts = seen.update(cx, |seen, _| {
            seen.bursts += usize::from(count > seen.count);
            seen.count = count;
            seen.bursts
        });
        let area = div().absolute().top_1_2().left_1_2().size_0();
        if quiet || bursts == 0 {
            return area.into_any_element();
        }
        let inks = self.burst.inks();
        area.with_animation(
            ("burst", bursts),
            Animation::new(BURST).with_easing(ease_out_quint()),
            move |area, delta| {
                // Done: nothing is left to draw.
                if delta >= 1.0 {
                    return area;
                }
                area.children((0..SPARKS).map(|i| {
                    let turn = i as f32 / SPARKS as f32 * std::f32::consts::TAU;
                    let far = if i % 2 == 0 { 34.0 } else { 24.0 } * delta;
                    let side = 5.0 * (1.0 - delta * 0.6);
                    div()
                        .absolute()
                        .left(px(turn.cos() * far * 1.3 - side / 2.0))
                        .top(px(turn.sin() * far - side / 2.0))
                        .size(px(side))
                        .rounded_full()
                        .bg(inks[i % inks.len()].opacity(1.0 - delta))
                }))
            },
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Gradient, hex, letters};

    #[test]
    fn a_name_goes_from_one_colour_to_the_other() {
        let ink = |text, gradient| letters(text, gradient).into_iter().map(|(_, c)| c).collect::<Vec<_>>();
        assert_eq!(ink("abc", Gradient::two(0x000000, 0x0000ff)), [0, 0x80, 0xff]);
        assert_eq!(ink("abc", Gradient::three(0xff0000, 0x00ff00, 0x0000ff)), [0xff0000, 0x00ff00, 0x0000ff]);
        assert_eq!(ink("a", Gradient::two(1, 2)), [1]);
        assert!(ink("", Gradient::two(1, 2)).is_empty());
        // A letter of several characters has one colour, and nothing is cut in the middle.
        let text = "é👩‍🚀z";
        let ranges: Vec<_> = letters(text, Gradient::two(1, 2)).into_iter().map(|(r, _)| &text[r]).collect();
        assert_eq!(ranges, ["é", "👩‍🚀", "z"]);
    }

    #[test]
    fn colours_are_read_as_servers_write_them() {
        assert_eq!((hex("#f0ca59"), hex(" #000001 ")), (Some(0xf0ca59), Some(1)));
        assert_eq!((hex("f0ca59"), hex("#fff"), hex("#zzzzzz")), (None, None, None));
    }
}
