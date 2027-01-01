//! The guild rail.

use crate::avatar::Avatar;
use crate::base::{InputExt, OnClick, OnMenu, StatesExt, count_badge, ripple, tip, tip_rich};
use crate::icons::{Glyph, icon};
use crate::media::{Picture, Source};
use crate::ornament::Ornament;
use crate::strings::Label;
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, readable, tint};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;

/// What a rail item shows.
#[derive(Clone)]
enum Face {
    /// A guild: its icon, or its initials.
    Guild(Option<Source>),
    /// A button of the application.
    Action(Glyph),
    /// A group of guilds: a preview of the first ones, or an icon when it is open.
    Folder { color: Option<u32>, open: bool, guilds: Vec<(SharedString, Option<Source>)> },
}

/// Payload of a dragged guild: its key among the items of the rail.
#[derive(Clone)]
struct DraggedGuild {
    key: u64,
    name: SharedString,
    image: Option<Source>,
}

type OnDrop = Rc<dyn Fn(u64, bool, &mut Window, &mut App)>;

/// People talk in the guild.
#[derive(Clone, PartialEq, Debug)]
pub struct Voice {
    /// We are one of them.
    pub ours: bool,
    /// The channels with someone in them, among those we can see.
    pub places: Vec<VoicePlace>,
}

/// A voice channel, and who is there.
#[derive(Clone, PartialEq, Debug)]
pub struct VoicePlace {
    pub name: SharedString,
    pub people: Vec<Talker>,
    /// How many others there are.
    pub more: usize,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Talker {
    pub name: SharedString,
    pub avatar: Option<Source>,
    /// What they turned off or show, in a few signs.
    pub marks: Vec<(Glyph, ColorRole)>,
}

/// The name of a guild, then who talks in which of its channels.
fn voice_bubble(name: &SharedString, detail: Option<&SharedString>, places: &[VoicePlace], cx: &App) -> AnyElement {
    let muted = color(ColorRole::ON_SURFACE_VARIANT);
    let channels =
        places.iter().enumerate().map(|(i, place)| {
            let title = div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .type_scale(Type::Small)
                .text_color(muted)
                .child(icon(Glyph::Voice, px(14.0)))
                .child(div().truncate().child(place.name.clone()));
            let people = place.people.iter().enumerate().map(|(j, person)| {
                let marks = person.marks.iter().map(|(glyph, role)| icon(*glyph, px(14.0)).text_color(color(*role)));
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .type_scale(Type::Body)
                    .child(
                        Avatar::new(ElementId::Name(format!("talker-{i}-{j}").into()), person.name.clone(), 24.0)
                            .image(person.avatar.clone())
                            .on(ColorRole::SURFACE_CONTAINER_HIGHEST),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(person.name.clone()))
                    .children(marks.collect::<Vec<_>>())
            });
            let more = (place.more > 0).then(|| {
                div().pl(px(32.0)).type_scale(Type::Small).text_color(muted).child(format!("+{}", place.more))
            });
            div().flex().flex_col().gap(px(6.0)).child(title).child(
                div().flex().flex_col().gap(px(6.0)).pl(px(4.0)).children(people.collect::<Vec<_>>()).children(more),
            )
        });
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .w(px(216.0 * cx.ui().metrics().text_scale))
        .child(
            div()
                .child(div().truncate().type_scale(Type::Title).child(name.clone()))
                .children(detail.cloned().map(|d| div().type_scale(Type::Small).text_color(muted).child(d))),
        )
        .children(channels.collect::<Vec<_>>())
        .into_any_element()
}

/// A guild, or a button, of the rail.
#[derive(IntoElement)]
pub struct RailItem {
    key: u64,
    name: SharedString,
    face: Face,
    selected: bool,
    unread: bool,
    mentions: u32,
    muted: bool,
    instance: Option<(SharedString, Option<Source>)>,
    typing: bool,
    voice: Option<Voice>,
    ornaments: Vec<Ornament>,
    accent: bool,
    on_click: Option<OnClick>,
    on_middle_click: Option<OnClick>,
    on_menu: Option<OnMenu>,
    on_drop: Option<OnDrop>,
}

impl RailItem {
    fn new(key: u64, name: impl Into<SharedString>, face: Face) -> Self {
        Self {
            key,
            name: name.into(),
            face,
            selected: false,
            unread: false,
            mentions: 0,
            muted: false,
            instance: None,
            typing: false,
            voice: None,
            ornaments: Vec::new(),
            accent: false,
            on_click: None,
            on_middle_click: None,
            on_menu: None,
            on_drop: None,
        }
    }

    /// `key` identifies the item in the rail, across instances.
    pub fn guild(key: u64, name: impl Into<SharedString>, icon: Option<Source>) -> Self {
        Self::new(key, name, Face::Guild(icon))
    }

    pub fn action(key: u64, name: impl Into<SharedString>, glyph: Glyph) -> Self {
        Self::new(key, name, Face::Action(glyph))
    }

    /// `guilds` are the names and icons of its content, whose first four are drawn.
    pub fn folder(
        key: u64,
        name: impl Into<SharedString>,
        color: Option<u32>,
        open: bool,
        guilds: Vec<(SharedString, Option<Source>)>,
    ) -> Self {
        Self::new(key, name, Face::Folder { color, open, guilds })
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn unread(mut self, unread: bool) -> Self {
        self.unread = unread;
        self
    }

    pub fn mentions(mut self, mentions: u32) -> Self {
        self.mentions = mentions;
        self
    }

    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    /// Marks a guild of a self-hosted instance with the instance's name and icon.
    pub fn instance(mut self, name: impl Into<SharedString>, icon: Option<Source>) -> Self {
        self.instance = Some((name.into(), icon));
        self
    }

    /// Someone is typing somewhere in the guild.
    pub fn typing(mut self, typing: bool) -> Self {
        self.typing = typing;
        self
    }

    /// Shows that people talk there, and who when the pointer is over it.
    pub fn voice(mut self, voice: Option<Voice>) -> Self {
        self.voice = voice;
        self
    }

    /// What plugins add to the guild, over its top right corner.
    pub fn ornaments(mut self, ornaments: Vec<Ornament>) -> Self {
        self.ornaments = ornaments;
        self
    }

    /// Paints an action in the accent colour, like Discord's green buttons.
    pub fn accent(mut self, accent: bool) -> Self {
        self.accent = accent;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    pub fn on_middle_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_middle_click = Some(Box::new(f));
        self
    }

    /// A right click, with its position in the window.
    pub fn on_menu(mut self, f: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.on_menu = Some(Box::new(f));
        self
    }

    /// Lets guilds be reordered. Called with the key of the guild dropped on this
    /// item, and whether it goes after it rather than before.
    pub fn on_drop(mut self, f: impl Fn(u64, bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_drop = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for RailItem {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let metrics = *cx.ui().metrics();
        let size = metrics.rail_item;
        let hovered = window.use_keyed_state(("rail-hover", self.key), cx, |_, _| false);
        let group = SharedString::from(format!("rail-{}", self.key));
        let is_folder = matches!(self.face, Face::Folder { .. });
        let square = self.selected || is_folder || *hovered.read(cx);
        let radius = if square { cx.ui().radius(size * 0.4) } else { cx.ui().round(size) };
        let (container, content) = match (&self.face, self.selected, self.accent) {
            (Face::Guild(_) | Face::Folder { open: true, .. }, ..) => (None, ColorRole::ON_SURFACE),
            (Face::Folder { .. }, ..) => (Some(ColorRole::SURFACE_CONTAINER_HIGH), ColorRole::ON_SURFACE),
            (_, true, _) => (Some(ColorRole::PRIMARY_CONTAINER), ColorRole::ON_PRIMARY_CONTAINER),
            (_, _, true) => (Some(ColorRole::SURFACE_CONTAINER_HIGH), ColorRole::TERTIARY),
            _ => (Some(ColorRole::SURFACE_CONTAINER_HIGH), ColorRole::ON_SURFACE_VARIANT),
        };
        let face = match &self.face {
            Face::Guild(image) => Avatar::new(("face", self.key), self.name.clone(), size)
                .image(image.clone())
                .letters(3)
                .radius(radius)
                .into_any_element(),
            Face::Action(glyph) => icon(*glyph, px(metrics.icon * 1.2)).into_any_element(),
            Face::Folder { color: ink, open: true, .. } => icon(Glyph::Folder, px(metrics.icon * 1.2))
                .text_color(ink.map_or_else(|| color(ColorRole::PRIMARY).into(), readable))
                .into_any_element(),
            Face::Folder { guilds, .. } => {
                let side = (size * 0.36).round();
                div()
                    .flex()
                    .flex_wrap()
                    .content_center()
                    .justify_center()
                    .size(px(size))
                    .p(px(size * 0.08))
                    .gap(px(size * 0.06))
                    .children(guilds.iter().take(4).enumerate().map(|(i, (name, image))| {
                        Avatar::new(("folder", i), name.clone(), side).image(image.clone()).letters(1)
                    }))
                    .into_any_element()
            }
        };

        // Small when unread, medium on hover, tall when selected.
        let pill_height = if self.selected { size * 0.8 } else { 8.0 };
        let shows_pill = self.selected || self.unread;
        let pill = div()
            .absolute()
            .left_0()
            .top(px((size - pill_height) / 2.0))
            .w(px(if metrics.rail_width < 48.0 { 3.0 } else { 4.0 }))
            .h(px(pill_height))
            .rounded_r_full()
            .when(shows_pill, |p| p.bg(color(ColorRole::ON_SURFACE)))
            .when(!self.selected, |p| {
                p.group_hover(group.clone(), move |p| {
                    let height = size * 0.42;
                    p.h(px(height)).top(px((size - height) / 2.0)).bg(color(ColorRole::ON_SURFACE))
                })
            });

        let surface = ColorRole::SURFACE_CONTAINER_LOWEST;
        let ring = |child: AnyElement| div().absolute().p(px(2.0)).rounded_full().bg(color(surface)).child(child);
        let badge = (self.mentions > 0)
            .then(|| ring(count_badge(self.mentions, cx).into_any_element()).right(px(-5.0)).bottom(px(-5.0)));
        let origin_size = (size * 0.36).max(12.0);
        let origin = self.instance.as_ref().map(|(name, image)| {
            ring(
                Avatar::new(("instance", self.key), name.clone(), origin_size)
                    .image(image.clone())
                    .letters(1)
                    .into_any_element(),
            )
            .left(px(-5.0))
            .bottom(px(-5.0))
        });
        let typing = (self.typing && self.mentions == 0).then(|| {
            ring(crate::channels::typing_dots(4.0, ColorRole::ON_PRIMARY).into_any_element())
                .bg(color(ColorRole::PRIMARY))
                .px(px(4.0))
                .right(px(-5.0))
                .bottom(px(-3.0))
        });

        let voice = self.voice.as_ref().map(|voice| {
            let (container, content) = match voice.ours {
                true => (ColorRole::TERTIARY, ColorRole::ON_TERTIARY),
                false => (ColorRole::SURFACE_CONTAINER_HIGHEST, ColorRole::ON_SURFACE_VARIANT),
            };
            let side = (size * 0.34).max(12.0);
            let sign = div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(side))
                .rounded_full()
                .bg(color(container))
                .text_color(color(content))
                .child(icon(Glyph::Voice, px(side * 0.72)));
            ring(sign.into_any_element()).right(px(-6.0)).top(px(-5.0))
        });

        let side = (size * 0.36).max(12.0);
        // Under the sign of the voice, which has the corner.
        let first = if voice.is_some() { 1.0 } else { 0.0 };
        let ornaments = self.ornaments.iter().enumerate().map(|(i, ornament)| {
            let drawn = ornament.render(("ornament", i), side, surface, cx);
            div().absolute().top(px(-4.0 + side * (first + i as f32))).right(px(-6.0)).child(drawn)
        });
        let ornaments: Vec<_> = ornaments.collect();

        let mut name = self.name.clone();
        if let Some((instance, _)) = &self.instance {
            name = format!("{name} · {instance}").into();
        }
        let state = match (self.mentions, self.unread, self.muted) {
            (n @ 1.., ..) => Some(cx.tr(Label::Mentions(n))),
            (_, true, _) => Some(cx.tr(Label::Unread)),
            (_, _, true) => Some(cx.tr(Label::Muted)),
            _ => None,
        };
        let button = div()
            .id(("rail", self.key))
            .role(Role::Button)
            .aria_label(name.clone())
            .aria_selected(self.selected)
            .when_some(state, |b, state| b.aria_description(state))
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .size(px(size))
            .rounded(radius)
            .when_some(container, |b, c| b.bg(color(c)))
            .text_color(color(content))
            .states(container, content)
            .on_hover(move |over, _, cx| {
                hovered.update(cx, |hovered, cx| {
                    *hovered = *over;
                    cx.notify();
                });
            })
            .when(self.muted && !self.selected, |b| b.opacity(0.55))
            .map(|b| {
                let places = self.voice.map(|voice| voice.places).unwrap_or_default();
                if places.is_empty() {
                    return b.tooltip(tip(name));
                }
                let (title, origin) = (self.name.clone(), self.instance.as_ref().map(|(origin, _)| origin.clone()));
                b.tooltip(tip_rich(move |cx| voice_bubble(&title, origin.as_ref(), &places, cx)))
            })
            .child(face)
            .when_some(self.on_click, |b, f| b.on_click(f))
            .middle_click(self.on_middle_click)
            .context_menu(self.on_menu);

        let image = match self.face {
            Face::Guild(image) => image,
            Face::Action(_) | Face::Folder { .. } => None,
        };
        let drag = DraggedGuild { key: self.key, name: self.name, image };
        div()
            .id(("rail-slot", self.key))
            .group(group)
            .relative()
            .flex()
            .flex_none()
            .justify_center()
            .w(px(metrics.rail_width))
            .child(pill)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .size(px(size))
                    .child(ripple(("rail-ripple", self.key), radius, content, button))
                    .children(origin)
                    .children(badge)
                    .children(typing)
                    .children(voice)
                    .children(ornaments),
            )
            .when_some(self.on_drop, |slot, on_drop| {
                let half = |after: bool, on_drop: OnDrop| {
                    div()
                        .absolute()
                        .left_0()
                        .w_full()
                        .h(px(size / 2.0))
                        .map(|d| if after { d.bottom(px(-metrics.gap / 2.0)) } else { d.top(px(-metrics.gap / 2.0)) })
                        .drag_over::<DraggedGuild>(move |style, _, _, _| {
                            let style = style.border_color(color(ColorRole::PRIMARY));
                            if after { style.border_b_2() } else { style.border_t_2() }
                        })
                        .on_drop(move |dragged: &DraggedGuild, window, cx| on_drop(dragged.key, after, window, cx))
                };
                slot.on_drag(drag, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                    .child(half(false, on_drop.clone()))
                    .child(half(true, on_drop))
            })
    }
}

impl Render for DraggedGuild {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = cx.ui().metrics().rail_item;
        let radius = cx.ui().radius(size * 0.4);
        div().opacity(0.85).child(match &self.image {
            Some(image) => Picture::square("dragged", image.clone(), size).radius(radius).into_any_element(),
            None => Avatar::new("dragged", self.name.clone(), size).letters(3).radius(radius).into_any_element(),
        })
    }
}

/// Between two groups of the rail, with the name of the instance below, if any.
pub fn rail_separator(label: Option<SharedString>, cx: &App) -> Div {
    let metrics = cx.ui().metrics();
    let line = div().h(px(1.0)).w(px(metrics.rail_item * 0.66)).bg(color(ColorRole::OUTLINE_VARIANT));
    div().flex().flex_col().flex_none().items_center().gap_1().w(px(metrics.rail_width)).child(line).children(
        label.filter(|_| metrics.rail_width >= 56.0).map(|label| {
            div()
                .w_full()
                .px_1()
                .text_center()
                .truncate()
                .type_scale(Type::Tiny)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(label)
        }),
    )
}

/// The background tying an open folder to the guilds below it, which are its children.
pub fn rail_folder(color_value: Option<u32>, cx: &App) -> Div {
    let m = cx.ui().metrics();
    let side = m.rail_item + m.gap;
    let shade = color_value.map_or_else(|| tint(ColorRole::ON_SURFACE, 0.08), |c| readable(c).opacity(0.18));
    div().relative().flex().flex_col().flex_none().w(px(m.rail_width)).gap(px(m.gap)).child(
        div()
            .absolute()
            .top(px(-m.gap / 2.0))
            .bottom(px(-m.gap / 2.0))
            .left(px((m.rail_width - side) / 2.0))
            .w(px(side))
            .rounded(cx.ui().radius(side * 0.32))
            .bg(shade),
    )
}
