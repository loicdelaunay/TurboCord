//! Rows of the sidebar and of the member list.

use crate::avatar::{Avatar, Presence, RoleBadge};
use crate::base::{
    Buttons, IconBtn, InputExt, OnClick, OnMenu, StatesExt, count_badge, focus_ring, ripple, tag, tip, tip_with,
};
use crate::flair::{self, Decoration, Flair};
use crate::icons::{Glyph, icon};
use crate::media::Source;
use crate::ornament::Ornament;
use crate::strings::Label;
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, danger, tint};
use crate::video::corners;
use gpui_kit::{prelude::*, *};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ChannelIcon {
    #[default]
    Text,
    Voice,
    Announcement,
    Forum,
    Media,
    Stage,
    Thread,
    /// The entry above the private conversations.
    Friends,
    /// What is planned, above the channels.
    Events,
    /// Strangers who wrote, below the friends.
    Requests,
    /// Our answers to the questions of a guild, there too.
    Answers,
}

impl ChannelIcon {
    pub fn glyph(self) -> Glyph {
        match self {
            Self::Text => Glyph::Text,
            Self::Voice => Glyph::Voice,
            Self::Announcement => Glyph::Announcement,
            Self::Forum => Glyph::Forum,
            Self::Media => Glyph::Media,
            Self::Stage => Glyph::Stage,
            Self::Thread => Glyph::Thread,
            Self::Friends => Glyph::Friends,
            Self::Events => Glyph::Event,
            Self::Requests => Glyph::Mail,
            Self::Answers => Glyph::Tune,
        }
    }
}

/// Someone typing, for the avatars next to a channel.
#[derive(Clone, PartialEq, Debug)]
pub struct Typist {
    pub name: SharedString,
    pub avatar: Option<Source>,
}

/// Three dots. They do not move: something typing somewhere must cost nothing.
pub fn typing_dots(size: f32, role: ColorRole) -> Div {
    let dot = |opacity| div().size(px(size)).rounded_full().bg(color(role)).opacity(opacity);
    div().flex().flex_none().items_center().gap(px(size * 0.5)).children([dot(0.5), dot(0.75), dot(1.0)])
}

/// Overlapping avatars of the people typing, with their names as a tooltip.
pub fn typing_avatars(id: impl Into<ElementId>, typists: &[Typist], size: f32, cx: &App) -> Stateful<Div> {
    const SHOWN: usize = 3;
    let names: Vec<&str> = typists.iter().map(|t| t.name.as_ref()).collect();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(3.0))
        .child(div().flex().children(typists.iter().take(SHOWN).enumerate().map(|(i, t)| {
            div()
                .when(i > 0, |d| d.ml(px(-size * 0.3)))
                .child(Avatar::new(("typist", i), t.name.clone(), size).image(t.avatar.clone()))
        })))
        .child(typing_dots(3.0, ColorRole::PRIMARY))
        .tooltip(tip_with(names.join(", "), Some(cx.tr(Label::TypingCount(typists.len() as u32)))))
}

/// A channel, a thread or a conversation.
#[derive(IntoElement)]
pub struct ChannelRow {
    id: ElementId,
    name: SharedString,
    subtitle: Option<SharedString>,
    icon: ChannelIcon,
    private: bool,
    person: Option<(Option<Source>, Option<Presence>)>,
    decoration: Option<Decoration>,
    /// Who the initials are of, when the name says more than that.
    called: Option<SharedString>,
    depth: u8,
    detail: Option<SharedString>,
    mark: Option<VoiceMark>,
    selected: bool,
    unread: bool,
    mentions: u32,
    muted: bool,
    typing: Vec<Typist>,
    ornaments: Vec<Ornament>,
    actions: Option<Buttons>,
    on_click: Option<OnClick>,
    on_middle_click: Option<OnClick>,
    on_menu: Option<OnMenu>,
}

impl ChannelRow {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, icon: ChannelIcon) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            subtitle: None,
            icon,
            private: false,
            person: None,
            decoration: None,
            called: None,
            depth: 0,
            detail: None,
            mark: None,
            selected: false,
            unread: false,
            mentions: 0,
            muted: false,
            typing: Vec::new(),
            ornaments: Vec::new(),
            actions: None,
            on_click: None,
            on_middle_click: None,
            on_menu: None,
        }
    }

    /// A direct conversation: an avatar takes the place of the icon.
    pub fn conversation(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        avatar: Option<Source>,
        presence: Option<Presence>,
    ) -> Self {
        Self { person: Some((avatar, presence)), ..Self::new(id, name, ChannelIcon::Text) }
    }

    /// Takes the initials that stand for a missing picture from another name.
    pub fn called(mut self, name: impl Into<SharedString>) -> Self {
        self.called = Some(name.into());
        self
    }

    /// Around the avatar of a conversation.
    pub fn decoration(mut self, decoration: Option<Decoration>) -> Self {
        self.decoration = decoration;
        self
    }

    /// Second line, where the density leaves room for it.
    pub fn subtitle(mut self, subtitle: Option<SharedString>) -> Self {
        self.subtitle = subtitle;
        self
    }

    /// Adds a small lock.
    pub fn private(mut self, private: bool) -> Self {
        self.private = private;
        self
    }

    /// 1 for a thread below its channel.
    pub fn depth(mut self, depth: u8) -> Self {
        self.depth = depth;
        self
    }

    /// A few characters on the right, such as how many people there are: `3/10`.
    pub fn detail(mut self, detail: Option<SharedString>) -> Self {
        self.detail = detail;
        self
    }

    /// A call in the conversation, or calling us.
    pub fn mark(mut self, mark: Option<VoiceMark>) -> Self {
        self.mark = mark;
        self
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

    pub fn typing(mut self, typing: Vec<Typist>) -> Self {
        self.typing = typing;
        self
    }

    /// What plugins add to the row.
    pub fn ornaments(mut self, ornaments: Vec<Ornament>) -> Self {
        self.ornaments = ornaments;
        self
    }

    /// Buttons of the selected row and of the one under the pointer; not built
    /// for the others.
    pub fn actions(mut self, buttons: impl FnOnce(&mut App) -> Vec<IconBtn> + 'static) -> Self {
        self.actions = Some(Box::new(buttons));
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
}

impl RenderOnce for ChannelRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let hovered = window.use_keyed_state(ElementId::from((self.id.clone(), "hover")), cx, |_, _| false);
        let shows_actions = self.selected || *hovered.read(cx);
        let height = if self.person.is_some() { m.member_row } else { m.channel_row };
        let radius = cx.ui().radius(height / 2.0);
        let surface = ColorRole::SURFACE_CONTAINER_LOW;
        let strong = self.unread && !self.muted;
        let (container, content) = if self.selected {
            (Some(ColorRole::SECONDARY_CONTAINER), ColorRole::ON_SECONDARY_CONTAINER)
        } else {
            (None, if strong { ColorRole::ON_SURFACE } else { ColorRole::ON_SURFACE_VARIANT })
        };
        let mut description = Vec::new();
        if self.mentions > 0 {
            description.push(cx.tr(Label::Mentions(self.mentions)).to_string());
        } else if self.unread {
            description.push(cx.tr(Label::Unread).to_string());
        }
        if self.muted {
            description.push(cx.tr(Label::Muted).to_string());
        }
        description.extend(self.detail.as_ref().map(|d| d.to_string()));
        description.extend(self.mark.as_ref().map(|m| m.label.to_string()));

        let leading = match self.person {
            Some((avatar, presence)) => Avatar::new("avatar", self.called.unwrap_or(self.name.clone()), m.avatar_list)
                .image(avatar)
                .decoration(self.decoration)
                .presence(presence)
                .on(container.unwrap_or(surface))
                .into_any_element(),
            None => {
                let size = if self.depth > 0 { m.icon_small } else { m.icon };
                let lock = self.private.then(|| {
                    div()
                        .absolute()
                        .top(px(-2.0))
                        .right(px(-3.0))
                        .rounded_full()
                        .bg(color(container.unwrap_or(surface)))
                        .child(icon(Glyph::LockFill, px(size * 0.5)))
                });
                div().relative().flex_none().child(icon(self.icon.glyph(), px(size))).children(lock).into_any_element()
            }
        };
        let text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .type_scale(Type::Body)
                    .line_height(relative(1.25))
                    .when(strong || self.selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(self.name.clone()),
            )
            .children(self.subtitle.filter(|_| height >= 32.0).map(|subtitle| {
                div()
                    .truncate()
                    .type_scale(Type::Small)
                    .line_height(relative(1.25))
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(subtitle)
            }));
        let actions = self.actions.filter(|_| shows_actions).map(|build| {
            let buttons = build(cx).into_iter().map(|b| b.size(m.icon_small + 6.0).icon_size(m.icon_small));
            div().flex().flex_none().children(buttons)
        });
        let typing = (!self.typing.is_empty())
            .then(|| typing_avatars("typing", &self.typing, (m.icon_small - 2.0).max(12.0), cx));
        let on = container.unwrap_or(surface);
        let side = (m.icon_small - 2.0).max(12.0);
        let ornaments: Vec<_> =
            self.ornaments.iter().enumerate().map(|(i, o)| o.render(("ornament", i), side, on, cx)).collect();
        let row = div()
            .id("row")
            .role(Role::ListItem)
            .aria_label(self.name)
            .aria_selected(self.selected)
            .when(!description.is_empty(), |d| d.aria_description(description.join(", ")))
            .tab_index(0)
            .flex()
            .items_center()
            .w_full()
            .h(px(height))
            .gap(px(m.gap))
            .pl(px(m.gap + f32::from(self.depth) * (m.icon + m.gap)))
            .pr(px(m.gap))
            .rounded(radius)
            .when_some(container, |d, c| d.bg(color(c)))
            .text_color(color(content))
            .states(container, content)
            .child(leading)
            .child(text)
            .children(typing)
            .children(ornaments)
            .children(self.detail.map(|detail| div().flex_none().type_scale(Type::Small).child(detail)))
            .children(voice_marks(self.mark.as_slice(), side))
            .children(actions)
            .when(self.mentions > 0, |d| d.child(count_badge(self.mentions, cx)))
            .when_some(self.on_click, |d, f| d.on_click(f))
            .middle_click(self.on_middle_click)
            .context_menu(self.on_menu);
        // The unread mark sticks to the edge of the panel, as in Discord.
        let mark = (strong && !self.selected).then(|| {
            let size = (m.channel_row * 0.24).max(4.0);
            div()
                .absolute()
                .left(px(-m.gap))
                .top(px((height - size) / 2.0))
                .w(px(size / 2.0))
                .h(px(size))
                .rounded_r_full()
                .bg(color(ColorRole::ON_SURFACE))
        });
        div()
            .id(self.id)
            .relative()
            .flex_none()
            .w_full()
            .on_hover(move |over, _, cx| {
                hovered.update(cx, |hovered, cx| {
                    *hovered = *over;
                    cx.notify();
                });
            })
            .when(self.muted && !self.selected, |d| d.opacity(0.55))
            .child(ripple("ripple", radius, content, row))
            .children(mark)
    }
}

/// Something to know about someone in a call: a microphone that is off, a sound that cannot be read.
#[derive(Clone, PartialEq, Debug)]
pub struct VoiceMark {
    pub glyph: Glyph,
    /// Its tooltip, also read aloud.
    pub label: SharedString,
    pub role: ColorRole,
}

fn voice_marks(marks: &[VoiceMark], size: f32) -> impl Iterator<Item = Stateful<Div>> {
    marks.iter().enumerate().map(move |(i, mark)| {
        let glyph = icon(mark.glyph, px(size));
        div().id(("mark", i)).flex_none().text_color(color(mark.role)).tip(mark.label.clone()).child(glyph)
    })
}

/// Someone in a call, as a line below a channel or as a tile. A ring tells who talks.
#[derive(IntoElement)]
pub struct Speaker {
    id: ElementId,
    name: SharedString,
    avatar: Option<Source>,
    flair: Flair,
    speaking: Option<SharedString>,
    marks: Vec<VoiceMark>,
    note: Option<(SharedString, ColorRole)>,
    away: bool,
    tile: Option<Size<Pixels>>,
    indent: f32,
    live: Option<Live>,
    picture: Option<(AnyElement, ColorRole)>,
    on_click: Option<OnClick>,
    on_menu: Option<OnMenu>,
}

/// The word that says that someone shares their screen, and what a click on it does.
struct Live {
    word: SharedString,
    label: SharedString,
    on_click: Option<OnClick>,
}

/// "LIVE", red and full wherever it is.
pub fn live_tag(word: impl Into<SharedString>) -> Div {
    let (container, content) = danger();
    tag(word, container, content)
}

/// What is written over a picture that may have any colour: on a ground of its own.
pub fn over_picture() -> Div {
    div().bg(tint(ColorRole::SURFACE_CONTAINER_HIGHEST, 0.94)).text_color(color(ColorRole::ON_SURFACE))
}

impl Speaker {
    /// A line as high as those of the channels.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            avatar: None,
            flair: Flair::default(),
            speaking: None,
            marks: Vec::new(),
            note: None,
            away: false,
            tile: None,
            indent: 0.0,
            live: None,
            picture: None,
            on_click: None,
            on_menu: None,
        }
    }

    /// A tile of that size instead.
    pub fn tile(mut self, size: Size<Pixels>) -> Self {
        self.tile = Some(size);
        self
    }

    /// Room on the left of a line, in pixels.
    pub fn indent(mut self, indent: f32) -> Self {
        self.indent = indent;
        self
    }

    pub fn avatar(mut self, avatar: Option<Source>) -> Self {
        self.avatar = avatar;
        self
    }

    /// The tag is only drawn on a line, and the colours of the name are not.
    pub fn flair(mut self, flair: Flair) -> Self {
        self.flair = flair;
        self
    }

    /// Heard now, with the words for those who do not see the ring.
    pub fn speaking(mut self, speaking: Option<SharedString>) -> Self {
        self.speaking = speaking;
        self
    }

    pub fn marks(mut self, marks: Vec<VoiceMark>) -> Self {
        self.marks = marks;
        self
    }

    /// What is wrong, or what is awaited, in words: only a tile has room for them.
    pub fn note(mut self, note: Option<(SharedString, ColorRole)>) -> Self {
        self.note = note;
        self
    }

    /// Shares their screen: a word, and what it means. A click may lead there.
    pub fn live(
        mut self,
        word: impl Into<SharedString>,
        label: impl Into<SharedString>,
        on_click: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    ) -> Self {
        let on_click = on_click.map(|f| Box::new(f) as OnClick);
        self.live = Some(Live { word: word.into(), label: label.into(), on_click });
        self
    }

    /// Their camera, which fills a tile instead of their avatar. `ground` is what the tile is on.
    pub fn picture(mut self, picture: Option<impl IntoElement>, ground: ColorRole) -> Self {
        self.picture = picture.map(|picture| (picture.into_any_element(), ground));
        self
    }

    /// Not there yet.
    pub fn away(mut self, away: bool) -> Self {
        self.away = away;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    /// A right click, with its position in the window.
    pub fn on_menu(mut self, f: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.on_menu = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Speaker {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let marks = voice_marks(&self.marks, (m.icon_small - 2.0).max(12.0));
        let marks = div().flex().flex_none().items_center().gap(px(m.gap * 0.5)).children(marks);
        let avatar = |side: f32, on| {
            Avatar::new("avatar", self.name.clone(), side)
                .image(self.avatar.clone())
                .decoration(self.flair.decoration.clone())
                .speaking(self.speaking.is_some())
                .on(on)
        };
        // Whoever shares their screen has a bubble of their own, with what it looks like.
        let bubble = self.live.is_none() || self.tile.is_some();
        let name = div().id("name").min_w_0().truncate().child(self.name.clone());
        let name = if bubble { name.tip(self.name.clone()) } else { name };
        let spoken = self.live.as_ref().map(|live| live.label.clone());
        let live = self.live.map(|Live { word, label, on_click }| {
            let badge = live_tag(word).id("live").aria_label(label.clone());
            let badge = if bubble { badge.tip(label.clone()) } else { badge };
            match on_click {
                Some(f) => badge
                    .role(Role::Button)
                    .aria_label(label)
                    .tab_index(0)
                    .cursor_pointer()
                    .focus_visible(|s| s.shadow(focus_ring()))
                    // Not the person around it.
                    .on_click(move |e, window, cx| {
                        cx.stop_propagation();
                        f(e, window, cx);
                    }),
                None => badge,
            }
        });
        let (radius, row) = match self.tile {
            None => {
                let radius = cx.ui().radius(m.channel_row / 2.0);
                let row = div()
                    .flex()
                    .items_center()
                    .w_full()
                    .h(px(m.channel_row))
                    .pl(px(self.indent + m.gap))
                    .pr(px(m.gap))
                    .gap(px(m.gap))
                    .type_scale(Type::Small)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .when(self.speaking.is_some(), |d| d.text_color(color(ColorRole::ON_SURFACE)))
                    .child(avatar(m.avatar_list * 0.75, ColorRole::SURFACE_CONTAINER_LOW))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(4.0))
                            .child(name)
                            .children(self.flair.tag.clone().map(|tag| tag.render(None))),
                    )
                    .children(live)
                    .child(marks);
                (radius, row)
            }
            Some(size) if self.picture.is_some() => {
                let radius = cx.ui().radius(12.0);
                let said = over_picture()
                    .absolute()
                    .left(px(m.gap * 0.75))
                    .bottom(px(m.gap * 0.75))
                    .max_w(size.width - px(m.gap * 1.5))
                    .flex()
                    .items_center()
                    .gap(px(m.gap * 0.5))
                    .px(px(m.gap * 0.75))
                    .py(px(2.0))
                    .rounded(cx.ui().radius(8.0))
                    .type_scale(Type::Small)
                    .child(name)
                    .children(live)
                    .child(marks);
                let ring = self.speaking.is_some().then(|| {
                    div().absolute().inset_0().rounded(radius).border_2().border_color(color(ColorRole::SUCCESS))
                });
                let picture = self.picture.map(|(picture, ground)| {
                    div().absolute().inset_0().overflow_hidden().child(picture).child(corners(radius, ground))
                });
                let row = div().relative().w(size.width).h(size.height).children(picture).children(ring).child(said);
                (radius, row)
            }
            Some(size) => {
                let radius = cx.ui().radius(12.0);
                let height = f32::from(size.height);
                let note = self.note.map(|(note, role)| {
                    div().w_full().truncate().text_center().type_scale(Type::Small).text_color(color(role)).child(note)
                });
                // The name first.
                let live = live.filter(|_| size.width > px(150.0));
                let row = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .w(size.width)
                    .h(size.height)
                    .p(px(m.gap))
                    .gap(px(m.gap * 0.75))
                    .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
                    .child(avatar((height * 0.42).min(112.0), ColorRole::SURFACE_CONTAINER_HIGH))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w_full()
                            .gap(px(m.gap * 0.5))
                            .type_scale(Type::Label)
                            .child(name)
                            .children(live)
                            .child(marks),
                    )
                    .children(note);
                (radius, row)
            }
        };
        let described: Vec<_> =
            self.speaking.into_iter().chain(spoken).chain(self.marks.into_iter().map(|m| m.label)).collect();
        let container = self.tile.map(|_| ColorRole::SURFACE_CONTAINER_HIGH);
        let row = row
            .id(self.id.clone())
            .role(Role::ListItem)
            .aria_label(self.name)
            .when(!described.is_empty(), |d| d.aria_description(described.join(", ")))
            .tab_index(0)
            .flex_none()
            .rounded(radius)
            .states(container, ColorRole::ON_SURFACE)
            .when(self.away, |d| d.opacity(0.5))
            .when_some(self.on_click, |d, f| d.on_click(f))
            .context_menu(self.on_menu);
        ripple(ElementId::from((self.id, "ripple")), radius, ColorRole::ON_SURFACE, row)
    }
}

/// Collapsible title of a group of channels.
#[derive(IntoElement)]
pub struct CategoryHeader {
    id: ElementId,
    name: SharedString,
    collapsed: bool,
    on_toggle: Option<OnClick>,
    on_add: Option<OnClick>,
    on_menu: Option<OnMenu>,
}

impl CategoryHeader {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, collapsed: bool) -> Self {
        Self { id: id.into(), name: name.into(), collapsed, on_toggle: None, on_add: None, on_menu: None }
    }

    pub fn on_toggle(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Box::new(f));
        self
    }

    /// Shows a button to create a channel, on hover.
    pub fn on_add(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_add = Some(Box::new(f));
        self
    }

    /// A right click, with its position in the window.
    pub fn on_menu(mut self, f: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.on_menu = Some(Box::new(f));
        self
    }
}

impl RenderOnce for CategoryHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let group = SharedString::from("category");
        let add = self.on_add.map(|f| {
            div().invisible().group_hover(group.clone(), |s| s.visible()).child(
                IconBtn::new("add", Glyph::Add, cx.tr(Label::CreateChannel))
                    .size(m.icon_small + 4.0)
                    .icon_size(m.icon_small)
                    .on_click(f),
            )
        });
        let chevron = if self.collapsed { Glyph::ChevronRight } else { Glyph::ChevronDown };
        let title = div()
            .id("toggle")
            .role(Role::Button)
            .aria_label(self.name.clone())
            .aria_expanded(!self.collapsed)
            .tab_index(0)
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(2.0))
            .cursor_pointer()
            .rounded(px(4.0))
            .hover(|s| s.text_color(color(ColorRole::ON_SURFACE)))
            .focus_visible(|s| s.shadow(crate::base::focus_ring()))
            .child(div().truncate().child(self.name))
            .child(icon(chevron, px(m.icon_small - 2.0)))
            .when_some(self.on_toggle, |d, f| d.on_click(f));
        div()
            .id(self.id)
            .group(group)
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .pt(px(m.gap))
            .px(px(m.gap))
            .min_h(px(m.channel_row))
            .type_scale(Type::Small)
            .font_weight(FontWeight::MEDIUM)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .child(title)
            .children(add)
            .context_menu(self.on_menu)
    }
}

/// Title of a role in the member list: "Moderators — 4".
pub fn section_title(text: impl Into<SharedString>, cx: &App) -> Div {
    let m = cx.ui().metrics();
    div()
        .flex()
        .flex_none()
        .w_full()
        .pt(px(m.gap * 1.5))
        .pb(px(2.0))
        .px(px(m.gap))
        .type_scale(Type::Small)
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
        .child(div().truncate().child(text.into()))
}

/// Someone in the member list.
#[derive(IntoElement)]
pub struct MemberRow {
    id: ElementId,
    name: SharedString,
    avatar: Option<Source>,
    presence: Presence,
    name_color: Option<u32>,
    flair: Flair,
    status: Option<SharedString>,
    tag: Option<SharedString>,
    role: Option<RoleBadge>,
    owner: Option<SharedString>,
    typing: bool,
    compact: bool,
    ornaments: Vec<Ornament>,
    on_click: Option<OnClick>,
    on_menu: Option<OnMenu>,
}

impl MemberRow {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, presence: Presence) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            avatar: None,
            presence,
            name_color: None,
            flair: Flair::default(),
            status: None,
            tag: None,
            role: None,
            owner: None,
            typing: false,
            compact: false,
            ornaments: Vec::new(),
            on_click: None,
            on_menu: None,
        }
    }

    pub fn avatar(mut self, avatar: Option<Source>) -> Self {
        self.avatar = avatar;
        self
    }

    /// The colour of the member's highest role; adjusted to stay readable.
    pub fn name_color(mut self, rgb: Option<u32>) -> Self {
        self.name_color = rgb;
        self
    }

    /// What they show with their name, whose colours win over the one above.
    pub fn flair(mut self, flair: Flair) -> Self {
        self.flair = flair;
        self
    }

    /// Custom status or activity.
    pub fn status(mut self, status: Option<SharedString>) -> Self {
        self.status = status;
        self
    }

    /// Marks an application.
    pub fn tag(mut self, tag: Option<SharedString>) -> Self {
        self.tag = tag;
        self
    }

    /// The icon of a role, after the name.
    pub fn role(mut self, role: Option<RoleBadge>) -> Self {
        self.role = role;
        self
    }

    /// Adds a crown with this tooltip.
    pub fn owner(mut self, label: Option<SharedString>) -> Self {
        self.owner = label;
        self
    }

    pub fn typing(mut self, typing: bool) -> Self {
        self.typing = typing;
        self
    }

    /// The avatar alone; the pointer over it says the rest.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// What plugins add to the row.
    pub fn ornaments(mut self, ornaments: Vec<Ornament>) -> Self {
        self.ornaments = ornaments;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    /// A right click, with its position in the window.
    pub fn on_menu(mut self, f: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.on_menu = Some(Box::new(f));
        self
    }
}

/// Who it is, and what they do.
fn person_bubble(
    name: &SharedString,
    ink: Hsla,
    image: Option<Source>,
    presence: Presence,
    detail: &SharedString,
    cx: &App,
) -> AnyElement {
    let words = div()
        .flex_1()
        .min_w_0()
        .child(div().truncate().type_scale(Type::Title).text_color(ink).child(name.clone()))
        .child(div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(detail.clone()));
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .max_w(px(280.0 * cx.ui().metrics().text_scale))
        .child(
            Avatar::new("bubble", name.clone(), 40.0)
                .image(image)
                .presence(presence)
                .on(ColorRole::SURFACE_CONTAINER_HIGHEST),
        )
        .child(words)
        .into_any_element()
}

impl RenderOnce for MemberRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let surface = ColorRole::SURFACE_CONTAINER_LOW;
        let radius = cx.ui().radius(m.member_row / 2.0);
        let name_color: Hsla =
            self.name_color.map_or_else(|| color(ColorRole::ON_SURFACE).into(), crate::theme::readable);
        if self.compact {
            let detail = self.status.unwrap_or_else(|| cx.tr(self.presence.label()));
            let face = div()
                .id(self.id.clone())
                .role(Role::ListItem)
                .aria_label(self.name.clone())
                .aria_description(detail.clone())
                .tab_index(0)
                .flex()
                .items_center()
                .justify_center()
                .w_full()
                .h(px(m.member_row))
                .rounded(radius)
                .states(None, ColorRole::ON_SURFACE)
                .tooltip({
                    let (name, image, presence) = (self.name.clone(), self.avatar.clone(), self.presence);
                    crate::base::tip_rich(move |cx| {
                        person_bubble(&name, name_color, image.clone(), presence, &detail, cx)
                    })
                })
                .when(self.presence == Presence::Offline, |d| d.opacity(0.5))
                .child(
                    Avatar::new("avatar", self.name, m.avatar_list)
                        .image(self.avatar)
                        .presence(self.presence)
                        .speaking(self.typing)
                        .on(surface),
                )
                .when_some(self.on_click, |d, f| d.on_click(f))
                .context_menu(self.on_menu);
            return ripple(ElementId::from((self.id, "ripple")), radius, ColorRole::ON_SURFACE, face);
        }
        let title = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .type_scale(Type::Body)
                    .line_height(relative(1.25))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(name_color)
                    .child(flair::name(&self.name, self.flair.gradient)),
            )
            .children(self.tag.map(|t| crate::base::tag(t, ColorRole::PRIMARY, ColorRole::ON_PRIMARY)))
            .children(self.flair.tag.map(|tag| tag.render(None)))
            .children(self.role)
            .children(self.owner.map(|label| {
                div()
                    .id("owner")
                    .text_color(color(ColorRole::WARNING))
                    .child(icon(Glyph::Crown, px(m.icon_small - 4.0)))
                    .tooltip(tip(label))
            }));
        let status = self.status.filter(|_| m.member_row >= 32.0).map(|status| {
            div()
                .truncate()
                .type_scale(Type::Small)
                .line_height(relative(1.25))
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(status)
        });
        let side = (m.icon_small - 2.0).max(12.0);
        let ornaments: Vec<_> =
            self.ornaments.iter().enumerate().map(|(i, o)| o.render(("ornament", i), side, surface, cx)).collect();
        let row = div()
            .id(self.id.clone())
            .role(Role::ListItem)
            .aria_label(self.name.clone())
            .aria_description(cx.tr(self.presence.label()))
            .tab_index(0)
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(m.member_row))
            .px(px(m.gap))
            .gap(px(m.gap * 1.25))
            .rounded(radius)
            .relative()
            .states(None, ColorRole::ON_SURFACE)
            .children(self.flair.nameplate.map(|plate| plate.behind(m.member_row, radius, surface)))
            .when(self.presence == Presence::Offline, |d| d.opacity(0.5))
            .child(
                Avatar::new("avatar", self.name, m.avatar_list)
                    .image(self.avatar)
                    .decoration(self.flair.decoration)
                    .presence(self.presence)
                    .on(surface),
            )
            .child(div().flex().flex_col().flex_1().min_w_0().child(title).children(status))
            .children(ornaments)
            .when(self.typing, |d| d.child(typing_dots(4.0, ColorRole::PRIMARY)))
            .when_some(self.on_click, |d, f| d.on_click(f))
            .context_menu(self.on_menu);
        ripple(ElementId::from((self.id, "ripple")), radius, ColorRole::ON_SURFACE, row)
    }
}
