use super::{Block, Document, Inline, Kind, Run, Style, TimeStyle};
use crate::base::{tip, tip_with};
use crate::code::CodeBlock;
use crate::media::{Picture, Source};
use crate::strings::Label;
use crate::theme::{ColorRole, UiExt, color, readable, text_px, tint};
use gpui_kit::base::{TextSelectionHandle, TextSelectionRegistration, TextSelectionRun};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::tokens::state;
use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

/// What a mention shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mention {
    /// With its `@` or `#`.
    pub label: SharedString,
    /// Colour of the role, if any.
    pub color: Option<u32>,
}

/// A formatted timestamp.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Time {
    pub text: SharedString,
    /// Shown as a tooltip.
    pub full: SharedString,
}

/// What was clicked in a text.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// The address is http or https. When `masked`, the text did not show it, so
    /// the application should ask before opening it.
    Link {
        url: SharedString,
        masked: bool,
    },
    User(u64),
    Role(u64),
    Channel(u64),
    Command(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Activation {
    pub target: Target,
    /// In the window, to open a card next to it.
    pub position: Point<Pixels>,
}

/// Gives their meaning to the identifiers found in a text. `None` leaves the
/// source as it is.
pub trait TextResolver: 'static {
    fn user(&self, id: u64, cx: &App) -> Option<Mention>;
    fn role(&self, id: u64, cx: &App) -> Option<Mention>;
    fn channel(&self, id: u64, cx: &App) -> Option<Mention>;
    fn emoji(&self, id: u64, animated: bool, cx: &App) -> Source;
    fn time(&self, seconds: i64, style: TimeStyle, cx: &App) -> Time;
    fn activate(&self, activation: Activation, window: &mut Window, cx: &mut App);
}

/// Shows a whole document. `suffix` follows the text in a muted colour, for
/// marks such as "(edited)".
pub fn render(
    id: impl Into<ElementId>,
    document: &Document,
    resolver: &Rc<dyn TextResolver>,
    suffix: Option<SharedString>,
) -> Stateful<Div> {
    blocks(id.into(), &document.blocks, resolver, suffix, document.jumbo)
}

fn blocks(
    id: ElementId,
    source: &[Block],
    resolver: &Rc<dyn TextResolver>,
    mut suffix: Option<SharedString>,
    jumbo: bool,
) -> Stateful<Div> {
    let mut column = div().id(id).flex().flex_col().w_full().min_w_0().gap(px(4.0));
    let text = |i: usize, inline: &Inline| RichText::new(("text", i), inline.clone(), resolver.clone());
    for (i, block) in source.iter().enumerate() {
        let is_last = i + 1 == source.len();
        column = match block {
            Block::Paragraph(inline) => {
                let suffix = if is_last { suffix.take() } else { None };
                let text = text(i, inline).suffix(suffix);
                column.child(if jumbo {
                    div().text_size(text_px(44.0)).line_height(text_px(54.0)).child(text)
                } else {
                    div().child(text)
                })
            }
            Block::Heading(level, inline) => {
                let (size, line) = [(24.0, 32.0), (20.0, 28.0), (17.0, 24.0)][usize::from(level.clamp(&1, &3) - 1)];
                column.child(
                    div()
                        .pt(px(4.0))
                        .text_size(text_px(size))
                        .line_height(text_px(line))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text(i, inline)),
                )
            }
            Block::Subtext(inline) => column.child(
                div()
                    .text_size(text_px(12.0))
                    .line_height(text_px(16.0))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(text(i, inline)),
            ),
            Block::Quote(inner) => column.child(
                div()
                    .flex()
                    .w_full()
                    .gap(px(10.0))
                    .child(div().flex_none().w(px(4.0)).rounded_full().bg(color(ColorRole::OUTLINE_VARIANT)))
                    .child(blocks(("quote", i).into(), inner, resolver, None, false).flex_1()),
            ),
            Block::Code { lang, text } => column.child(CodeBlock::new(("code", i), lang.clone(), text.clone())),
            Block::List(items) => {
                let rows = items.iter().enumerate().map(|(j, item)| {
                    let marker = match item.number {
                        Some(n) => format!("{n}."),
                        None => if item.depth % 2 == 0 { "•" } else { "◦" }.to_owned(),
                    };
                    div()
                        .flex()
                        .w_full()
                        .gap(px(6.0))
                        .pl(px(4.0 + 20.0 * f32::from(item.depth)))
                        .child(div().flex_none().min_w(px(12.0)).text_right().child(marker))
                        .child(div().flex_1().min_w_0().child(RichText::new(
                            ("item", j),
                            item.content.clone(),
                            resolver.clone(),
                        )))
                });
                column.child(div().id(("list", i)).flex().flex_col().w_full().children(rows))
            }
        };
    }
    column.children(suffix.map(|suffix| div().text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(suffix)))
}

/// One flow of selectable text with links, mentions, emoji images and spoilers.
pub struct RichText {
    id: ElementId,
    inline: Inline,
    resolver: Rc<dyn TextResolver>,
    suffix: Option<SharedString>,
}

impl RichText {
    pub fn new(id: impl Into<ElementId>, inline: Inline, resolver: Rc<dyn TextResolver>) -> Self {
        Self { id: id.into(), inline, resolver, suffix: None }
    }

    /// Muted text after the content, left out of copies.
    pub fn suffix(mut self, suffix: Option<SharedString>) -> Self {
        self.suffix = suffix;
        self
    }
}

/// Something in the text that is more than text.
enum Part {
    Target(Target, Option<SharedString>),
    /// Only a tooltip.
    Hint(SharedString),
    Emoji(Source, SharedString),
    HiddenSpoiler(u16),
}

/// The text as displayed, computed at each layout from the inline content.
pub struct Prepared {
    styled: StyledText,
    text: SharedString,
    parts: Vec<(Range<usize>, Part)>,
    /// Rounded backgrounds.
    pills: Vec<(Range<usize>, Hsla)>,
    handle: TextSelectionHandle,
    revealed: Rc<RefCell<HashSet<u16>>>,
    copied: Rc<RefCell<Copied>>,
}

/// Lives as long as the element stays in the window.
struct Kept {
    handle: TextSelectionHandle,
    revealed: Rc<RefCell<HashSet<u16>>>,
    copied: Rc<RefCell<Copied>>,
    _refresh: Subscription,
}

/// What copying gives, where it differs from the text displayed.
#[derive(Default)]
struct Copied {
    text: SharedString,
    selected: Option<Range<usize>>,
    replaced: Vec<(Range<usize>, SharedString)>,
}

impl Copied {
    fn selection(&self) -> String {
        let Some(selected) = &self.selected else { return String::new() };
        let mut out = String::new();
        let mut at = selected.start;
        for (range, source) in &self.replaced {
            if range.end <= selected.start || range.start >= selected.end {
                continue;
            }
            out.push_str(self.text.get(at..range.start).unwrap_or_default());
            out.push_str(source);
            at = range.end;
        }
        out.push_str(self.text.get(at..selected.end).unwrap_or_default());
        out
    }
}

pub struct Painted {
    hitbox: Hitbox,
    overlays: Vec<AnyElement>,
}

/// Collects the displayed text and what goes with it.
struct Builder {
    text: String,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    fonts: Vec<(Range<usize>, SharedString)>,
    parts: Vec<(Range<usize>, Part)>,
    pills: Vec<(Range<usize>, Hsla)>,
    replaced: Vec<(Range<usize>, SharedString)>,
}

impl RichText {
    fn prepare(&self, kept: &Kept, window: &mut Window, cx: &mut App) -> Prepared {
        let mut b = Builder {
            text: String::with_capacity(self.inline.text.len()),
            highlights: Vec::with_capacity(self.inline.runs.len()),
            fonts: Vec::new(),
            parts: Vec::new(),
            pills: Vec::new(),
            replaced: Vec::new(),
        };
        let revealed = kept.revealed.borrow();
        for (range, run) in self.inline.iter() {
            let source = SharedString::from(self.inline.text[range].to_owned());
            let hidden = run.spoiler > 0 && !revealed.contains(&run.spoiler);
            self.add(&mut b, run, source, hidden, window, cx);
        }
        drop(revealed);
        if let Some(suffix) = &self.suffix {
            let start = b.text.len();
            b.text.push(' ');
            b.text.push_str(suffix);
            let range = start..b.text.len();
            let style = HighlightStyle { color: Some(tint(ColorRole::ON_SURFACE_VARIANT, 0.8)), ..Default::default() };
            b.highlights.push((range.clone(), style));
            b.replaced.push((range, SharedString::default()));
        }
        let text = SharedString::from(b.text);
        *kept.copied.borrow_mut() = Copied { text: text.clone(), selected: None, replaced: b.replaced };
        let mut styled = StyledText::new(text.clone()).with_highlights(b.highlights);
        if !b.fonts.is_empty() {
            styled = styled.with_font_family_overrides(b.fonts);
        }
        Prepared {
            styled,
            text,
            parts: b.parts,
            pills: b.pills,
            handle: kept.handle.clone(),
            revealed: kept.revealed.clone(),
            copied: kept.copied.clone(),
        }
    }

    fn add(&self, b: &mut Builder, run: &Run, source: SharedString, hidden: bool, window: &mut Window, cx: &App) {
        let mut style = HighlightStyle {
            font_weight: run.style.contains(Style::BOLD).then_some(FontWeight::BOLD),
            font_style: run.style.contains(Style::ITALIC).then_some(FontStyle::Italic),
            underline: run
                .style
                .contains(Style::UNDERLINE)
                .then(|| UnderlineStyle { thickness: px(1.0), ..Default::default() }),
            strikethrough: run
                .style
                .contains(Style::STRIKE)
                .then(|| StrikethroughStyle { thickness: px(1.0), ..Default::default() }),
            ..Default::default()
        };
        let start = b.text.len();
        let mention = |m: Option<Mention>, target: Target| {
            let Mention { label, color: rgb } = m?;
            Some((label, rgb.map(readable), target))
        };
        let resolver = &self.resolver;
        let everyone = Mention { label: source.clone(), color: None };
        let mut pill = None;
        let mut part = None;
        let shown = match &run.kind {
            Kind::Unicode if cx.ui().emoji_images() => {
                let name =
                    crate::emoji::by_glyph(&source).map_or(source.clone(), |e| format!(":{}:", e.shortcode()).into());
                b.picture(Source::Emoji(source.clone()), source, name, window);
                style = INVISIBLE;
                SharedString::default()
            }
            Kind::Text | Kind::Unicode => source,
            Kind::Code => {
                pill = Some(tint(ColorRole::ON_SURFACE, 0.1));
                source
            }
            Kind::Link { url, masked } => {
                style.color = Some(color(ColorRole::PRIMARY).into());
                part =
                    Some(Part::Target(Target::Link { url: url.clone(), masked: *masked }, masked.then(|| url.clone())));
                source
            }
            Kind::Emoji { id, animated } => {
                b.picture(resolver.emoji(*id, *animated, cx), source.clone(), source, window);
                style = INVISIBLE;
                SharedString::default()
            }
            Kind::Timestamp(seconds, time_style) => {
                let time = resolver.time(*seconds, *time_style, cx);
                if time.text.is_empty() {
                    // A date that does not exist: what was written.
                    source
                } else {
                    pill = Some(tint(ColorRole::ON_SURFACE, 0.08));
                    part = Some(Part::Hint(time.full));
                    time.text
                }
            }
            kind => {
                let found = match kind {
                    Kind::User(id) => mention(resolver.user(*id, cx), Target::User(*id)),
                    Kind::Role(id) => mention(resolver.role(*id, cx), Target::Role(*id)),
                    Kind::Channel(id) => mention(resolver.channel(*id, cx), Target::Channel(*id)),
                    Kind::Command(id) => mention(Some(everyone), Target::Command(*id)),
                    // `@everyone` leads nowhere.
                    _ => {
                        style.color = Some(color(ColorRole::PRIMARY).into());
                        style.font_weight = Some(FontWeight::MEDIUM);
                        pill = Some(tint(ColorRole::PRIMARY, 0.16));
                        None
                    }
                };
                match found {
                    Some((label, rgb, target)) => {
                        let ink = rgb.unwrap_or_else(|| color(ColorRole::PRIMARY).into());
                        style.color = Some(ink);
                        style.font_weight = Some(FontWeight::MEDIUM);
                        pill = Some(ink.opacity(0.16));
                        part = Some(Part::Target(target, None));
                        label
                    }
                    None => source,
                }
            }
        };
        b.text.push_str(&shown);
        let range = start..b.text.len();
        if range.is_empty() {
            return;
        }
        if hidden {
            style = HighlightStyle { font_weight: style.font_weight, font_style: style.font_style, ..INVISIBLE };
            // Contiguous runs of a spoiler are covered and revealed together.
            match b.parts.last_mut() {
                Some((covered, Part::HiddenSpoiler(n))) if *n == run.spoiler && covered.end == start => {
                    covered.end = range.end;
                }
                Some((picture, Part::Emoji(..))) if *picture == range => {
                    b.parts.pop();
                    match b.parts.last_mut() {
                        Some((covered, Part::HiddenSpoiler(n))) if *n == run.spoiler && covered.end == start => {
                            covered.end = range.end;
                        }
                        _ => b.parts.push((range.clone(), Part::HiddenSpoiler(run.spoiler))),
                    }
                }
                _ => b.parts.push((range.clone(), Part::HiddenSpoiler(run.spoiler))),
            }
        } else {
            if run.spoiler > 0 && pill.is_none() {
                pill = Some(tint(ColorRole::ON_SURFACE, 0.1));
            }
            if let Some(background) = pill {
                match b.pills.last_mut() {
                    // One background for a spoiler made of several styles.
                    Some((covered, same)) if run.spoiler > 0 && covered.end == start && *same == background => {
                        covered.end = range.end;
                    }
                    _ => b.pills.push((range.clone(), background)),
                }
            }
            if let Some(part) = part {
                b.parts.push((range.clone(), part));
            }
        }
        match run.kind {
            Kind::Code => b.fonts.push((range.clone(), cx.ui().mono_family())),
            Kind::Unicode if !cx.ui().emoji_images() => b.fonts.push((range.clone(), cx.ui().emoji_family())),
            _ => {}
        }
        b.highlights.push((range, style));
    }
}

impl Builder {
    /// Leaves room for an image which is copied as `source`.
    fn picture(&mut self, image: Source, source: SharedString, name: SharedString, window: &Window) {
        let start = self.text.len();
        let range = start..start + placeholder(&mut self.text, window);
        self.replaced.push((range.clone(), source));
        self.parts.push((range, Part::Emoji(image, name)));
    }
}

/// Takes its place without being seen. A transparent colour would not do: it is
/// blended over the text's own.
const INVISIBLE: HighlightStyle = HighlightStyle {
    color: None,
    font_weight: None,
    font_style: None,
    background_color: None,
    underline: None,
    strikethrough: None,
    fade_out: Some(1.0),
};

/// Side of an emoji image in text of this size.
fn emoji_side(font_size: Pixels) -> Pixels {
    if font_size > px(30.0) { font_size } else { (font_size * 1.4).round() }
}

/// Reserves the width of an emoji image with invisible letters, which wrap as
/// one word. Text layout has no notion of an inline box.
fn placeholder(text: &mut String, window: &Window) -> usize {
    let style = window.text_style();
    let font_size = style.font_size.to_pixels(window.rem_size());
    let font = window.text_system().resolve_font(&style.font());
    let start = text.len();
    // Lets two emoji in a row go on different lines.
    text.push('\u{200B}');
    let mut left = emoji_side(font_size) + px(2.0);
    for letter in ['m', 'n', 'i'] {
        let width = window.text_system().layout_width(font, font_size, letter);
        while width > px(0.5) && left >= width {
            text.push(letter);
            left -= width;
        }
    }
    text.len() - start
}

/// Rectangles covered by a range of the text, one per line it is on.
fn fragments(layout: &TextLayout, range: &Range<usize>) -> Vec<Bounds<Pixels>> {
    let (bounds, line_height) = (layout.bounds(), layout.line_height());
    let mut out = Vec::new();
    let (mut start, mut top) = (0, bounds.top());
    for line in layout.line_layouts() {
        let unwrapped = &line.unwrapped_layout;
        let ends = line
            .wrap_boundaries()
            .iter()
            .filter_map(|b| Some(unwrapped.runs.get(b.run_ix)?.glyphs.get(b.glyph_ix)?.index))
            .chain([line.len()]);
        let mut from = 0;
        for end in ends {
            let (a, b) = (range.start.max(start + from), range.end.min(start + end));
            if a < b {
                let x = |index: usize| unwrapped.x_for_index(index - start) - unwrapped.x_for_index(from);
                out.push(Bounds::from_corners(
                    point(bounds.left() + x(a), top),
                    point(bounds.left() + x(b), top + line_height),
                ));
            }
            from = end;
            top += line_height;
        }
        start += line.len() + 1;
    }
    out
}

impl RichText {
    /// The elements laid over parts of the text: they bring hover, focus,
    /// tooltips and clicks, which text itself does not have.
    fn overlays(&self, prepared: &Prepared, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let layout = prepared.styled.layout();
        let mut out = Vec::new();
        for (i, (range, part)) in prepared.parts.iter().enumerate() {
            for (j, area) in fragments(layout, range).into_iter().enumerate() {
                let id = ElementId::from((ElementId::from(("part", i)), j.to_string()));
                let mut origin = area.origin;
                let zone = div().id(id.clone()).w(area.size.width).h(area.size.height);
                let mut element = match part {
                    Part::Target(target, hint) => {
                        let is_link = matches!(target, Target::Link { .. });
                        let role = if is_link { Role::Link } else { Role::Button };
                        let (resolver, target) = (self.resolver.clone(), target.clone());
                        zone.role(role)
                            .aria_label(prepared.text[range.clone()].to_owned())
                            // One stop for the keyboard, however many lines it is on.
                            .when(j == 0, |d| d.tab_index(0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .map(|d| {
                                if is_link {
                                    d.hover(|s| s.border_b_1().border_color(color(ColorRole::PRIMARY)))
                                } else {
                                    d.hover(|s| s.bg(tint(ColorRole::PRIMARY, state::PRESS)))
                                }
                            })
                            .focus_visible(|s| s.shadow(crate::base::focus_ring()))
                            .when_some(hint.clone(), |d, hint| d.tooltip(tip(hint)))
                            .on_click(move |event, window, cx| {
                                // Releasing the button after selecting text is not a click.
                                if !gpui_kit::base::TextSelection::has_selection(window, cx) {
                                    let activation = Activation { target: target.clone(), position: event.position() };
                                    resolver.activate(activation, window, cx);
                                }
                            })
                            .into_any_element()
                    }
                    Part::Hint(hint) => zone.tooltip(tip(hint.clone())).into_any_element(),
                    Part::Emoji(source, name) => {
                        let side = emoji_side(window.text_style().font_size.to_pixels(window.rem_size()));
                        origin = area.center() - point(side / 2.0, side / 2.0);
                        div()
                            .id(id)
                            .size(side)
                            .tooltip(tip_with(name.clone(), None))
                            .child(
                                Picture::square("emoji", source.clone(), f32::from(side))
                                    .fit(crate::media::Fit::Contain)
                                    .placeholder(div()),
                            )
                            .into_any_element()
                    }
                    Part::HiddenSpoiler(number) => {
                        let (revealed, number) = (prepared.revealed.clone(), *number);
                        let view = window.current_view();
                        zone.role(Role::Button)
                            .aria_label(cx.tr(Label::ShowSpoiler))
                            .when(j == 0, |d| d.tab_index(0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .bg(color(ColorRole::OUTLINE_VARIANT))
                            .hover(|s| s.bg(color(ColorRole::OUTLINE)))
                            .focus_visible(|s| s.shadow(crate::base::focus_ring()))
                            .tooltip(tip(cx.tr(Label::ShowSpoiler)))
                            .on_click(move |_, _, cx| {
                                revealed.borrow_mut().insert(number);
                                cx.notify(view);
                            })
                            .into_any_element()
                    }
                };
                element.prepaint_as_root(origin, AvailableSpace::min_size(), window, cx);
                out.push(element);
            }
        }
        out
    }
}

impl Element for RichText {
    type RequestLayoutState = Prepared;
    type PrepaintState = Painted;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Label)
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        node.set_value(self.inline.text.to_string());
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Prepared) {
        let id = id.expect("RichText always has an identifier");
        let mut prepared = window.with_element_state(id, |kept: Option<Kept>, window| {
            let kept = kept.unwrap_or_else(|| {
                let handle = TextSelectionHandle::new(self.inline.text.to_string(), cx);
                let copied = Rc::new(RefCell::new(Copied::default()));
                handle.copy_with(
                    {
                        let copied = copied.clone();
                        move |_| copied.borrow().selection()
                    },
                    cx,
                );
                let refresh = handle.refresh_window_on_change(window, cx);
                Kept { handle, revealed: Rc::default(), copied, _refresh: refresh }
            });
            (self.prepare(&kept, window, cx), kept)
        });
        let (layout, ()) = prepared.styled.request_layout(None, inspector, window, cx);
        (layout, prepared)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        prepared: &mut Prepared,
        window: &mut Window,
        cx: &mut App,
    ) -> Painted {
        prepared.styled.prepaint(None, inspector, bounds, &mut (), window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        Painted { hitbox, overlays: self.overlays(prepared, window, cx) }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        prepared: &mut Prepared,
        painted: &mut Painted,
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = prepared.styled.layout().clone();
        let registration = TextSelectionRegistration::new(painted.hitbox.clone(), bounds)
            .with_text_bounds(vec![bounds])
            .with_rendered_element(&prepared.handle, window, cx)
            .in_paint_order();
        prepared.handle.register(registration, window, cx);
        let run = TextSelectionRun::new(prepared.text.clone(), layout.clone(), bounds);
        let selected = prepared.handle.update_runs(&[run], cx).ranges().first().cloned().flatten();
        for (range, background) in &prepared.pills {
            for area in fragments(&layout, range) {
                let area = area.dilate(px(1.5));
                let area = Bounds::from_corners(
                    area.origin + point(px(0.0), px(2.5)),
                    area.bottom_right() - point(px(0.0), px(2.5)),
                );
                window.paint_quad(fill(area, *background).corner_radii(px(4.0)));
            }
        }
        if let Some(range) = &selected {
            let highlight = tint(ColorRole::PRIMARY, state::TEXT_SELECTION);
            for area in fragments(&layout, range) {
                window.paint_quad(fill(area, highlight));
            }
        }
        prepared.copied.borrow_mut().selected = selected;
        prepared.styled.paint(None, inspector, bounds, &mut (), &mut (), window, cx);
        for overlay in &mut painted.overlays {
            overlay.paint(window, cx);
        }
    }
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
