//! A message, and what separates messages.

use crate::avatar::{Avatar, RoleBadge};
use crate::base::{
    Buttons, IconBtn, InputExt, OnClick, OnIndex, OnMenu, SharedClick, SharedMenu, StatesExt, emoji_glyph, floating,
    focus_ring, tag, tip,
};
use crate::flair::{self, Burst, Flair, Sparks};
use crate::icons::{Glyph, icon};
use crate::media::{Picture, Source};
use crate::strings::Label;
use crate::theme::{ColorRole, Type, TypeExt, UiExt, color, readable, text_px, tint};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::tokens::state;
use std::rc::Rc;

/// Width of the author's column in the inline layout, at the nominal text scale.
const INLINE_NAME: f32 = 96.0;
const INLINE_TIME: f32 = 50.0;

#[derive(Clone, PartialEq, Debug, Default)]
pub enum MessageState {
    #[default]
    Normal,
    /// Sent, not yet confirmed by the server. Files being uploaded have a progress, from 0 to 1.
    Pending(Option<f32>),
    /// Not sent, with the reason.
    Failed(SharedString),
    /// Deleted on the server and kept here.
    Deleted,
}

/// The message a message answers to.
#[derive(Clone, Debug, Default)]
pub struct ReplyPreview {
    /// `None` when the original cannot be found.
    pub author: Option<SharedString>,
    pub author_color: Option<u32>,
    pub gradient: Option<flair::Gradient>,
    pub avatar: Option<Source>,
    /// One line of plain text.
    pub text: SharedString,
}

/// Content (text, embeds, attachments, reactions) is added as children.
#[derive(IntoElement)]
pub struct MessageRow {
    key: u64,
    author: SharedString,
    author_color: Option<u32>,
    flair: Flair,
    avatar: Option<Source>,
    tag: Option<SharedString>,
    role: Option<RoleBadge>,
    time: SharedString,
    full_time: SharedString,
    grouped: bool,
    mentioned: bool,
    own: bool,
    /// The message just jumped to.
    marked: bool,
    focused: bool,
    state: MessageState,
    deleted_note: Option<SharedString>,
    deleted_quietly: bool,
    reply: Option<ReplyPreview>,
    children: Vec<AnyElement>,
    toolbar: Option<Buttons>,
    on_author: Option<SharedClick>,
    on_reply: Option<OnClick>,
    on_retry: Option<OnClick>,
    on_menu: Option<OnMenu>,
    on_author_menu: Option<SharedMenu>,
}

impl MessageRow {
    /// `key` identifies the message in its list. `time` is short, `full_time` is
    /// its tooltip.
    pub fn new(
        key: u64,
        author: impl Into<SharedString>,
        time: impl Into<SharedString>,
        full_time: impl Into<SharedString>,
    ) -> Self {
        Self {
            key,
            author: author.into(),
            author_color: None,
            flair: Flair::default(),
            avatar: None,
            tag: None,
            role: None,
            time: time.into(),
            full_time: full_time.into(),
            grouped: false,
            mentioned: false,
            own: false,
            marked: false,
            focused: false,
            state: MessageState::Normal,
            deleted_note: None,
            deleted_quietly: false,
            reply: None,
            children: Vec::new(),
            toolbar: None,
            on_author: None,
            on_reply: None,
            on_retry: None,
            on_menu: None,
            on_author_menu: None,
        }
    }

    pub fn author_color(mut self, rgb: Option<u32>) -> Self {
        self.author_color = rgb;
        self
    }

    /// What the author shows with their name, whose colours win over the one above.
    pub fn flair(mut self, flair: Flair) -> Self {
        self.flair = flair;
        self
    }

    pub fn avatar(mut self, avatar: Option<Source>) -> Self {
        self.avatar = avatar;
        self
    }

    /// Next to the author: "APP".
    pub fn tag(mut self, tag: Option<SharedString>) -> Self {
        self.tag = tag;
        self
    }

    /// The icon of a role, after the name.
    pub fn role(mut self, role: Option<RoleBadge>) -> Self {
        self.role = role;
        self
    }

    /// Follows a message of the same author: neither avatar nor name.
    pub fn grouped(mut self, grouped: bool) -> Self {
        self.grouped = grouped;
        self
    }

    pub fn mentioned(mut self, mentioned: bool) -> Self {
        self.mentioned = mentioned;
        self
    }

    pub fn own(mut self, own: bool) -> Self {
        self.own = own;
        self
    }

    pub fn marked(mut self, marked: bool) -> Self {
        self.marked = marked;
        self
    }

    /// Chosen with the keyboard, whose list has the focus.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn state(mut self, state: MessageState) -> Self {
        self.state = state;
        self
    }

    /// What to say under a deleted message, instead of just that.
    pub fn deleted_note(mut self, note: Option<SharedString>) -> Self {
        self.deleted_note = note;
        self
    }

    /// Only its colour tells that it was deleted: when is said elsewhere.
    pub fn deleted_quietly(mut self, quietly: bool) -> Self {
        self.deleted_quietly = quietly;
        self
    }

    pub fn reply(mut self, reply: Option<ReplyPreview>) -> Self {
        self.reply = reply;
        self
    }

    /// Buttons floating over the message; built only for the one under the
    /// pointer or holding the keyboard focus.
    pub fn toolbar(mut self, buttons: impl FnOnce(&mut App) -> Vec<IconBtn> + 'static) -> Self {
        self.toolbar = Some(Box::new(buttons));
        self
    }

    /// A click on the avatar or on the name.
    pub fn on_author(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_author = Some(Rc::new(f));
        self
    }

    /// A click on the answered message.
    pub fn on_reply(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_reply = Some(Box::new(f));
        self
    }

    pub fn on_retry(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_retry = Some(Box::new(f));
        self
    }

    /// A right click, with its position in the window.
    pub fn on_menu(mut self, f: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.on_menu = Some(Box::new(f));
        self
    }

    /// The same on the avatar or on the name.
    pub fn on_author_menu(mut self, f: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.on_author_menu = Some(Rc::new(f));
        self
    }
}

impl ParentElement for MessageRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

struct RowState {
    hovered: bool,
    focus: FocusHandle,
}

impl RenderOnce for MessageRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let inline = cx.ui().is_inline();
        let theme = cx.ui().theme();
        let (mention, deleted, own) = (theme.mention, theme.deleted, theme.own_message);
        let row = window
            .use_keyed_state(("message", self.key), cx, |_, cx| RowState { hovered: false, focus: cx.focus_handle() });
        let (hovered, focus) = {
            let row = row.read(cx);
            (row.hovered, row.focus.clone())
        };
        // A click leaves the focus on the row, but the pointer says enough then.
        let active = hovered || self.focused || window.last_input_was_keyboard() && focus.contains_focused(window, cx);

        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let ink = match self.state {
            MessageState::Deleted => deleted.map_or_else(|| color(ColorRole::ERROR).into(), readable),
            MessageState::Failed(_) => color(ColorRole::ERROR).into(),
            _ => Hsla::from(color(ColorRole::ON_SURFACE)),
        };
        let background: Option<Hsla> = if self.marked {
            Some(tint(ColorRole::PRIMARY, 0.14))
        } else if self.mentioned {
            Some(
                mention.map_or_else(|| tint(ColorRole::TERTIARY_CONTAINER, 0.45), |c| Hsla::from(rgb(c)).opacity(0.16)),
            )
        } else if self.state == MessageState::Deleted {
            Some(Hsla::from(color(crate::theme::danger().0)).opacity(0.10))
        } else if self.own {
            own.map(|c| Hsla::from(rgb(c)).opacity(0.10))
        } else {
            None
        };

        let time_text = |text: SharedString| {
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_size(text_px(11.0))
                .line_height(text_px(if inline { 18.0 } else { 20.0 }))
                .text_color(muted)
                .child(text)
        };
        let author_ink = self.author_color.map_or_else(|| color(ColorRole::ON_SURFACE).into(), readable);
        let author_menu = || {
            let f = self.on_author_menu.clone()?;
            Some(Box::new(move |at: Point<Pixels>, window: &mut Window, cx: &mut App| f(at, window, cx)) as OnMenu)
        };
        let author = |id: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(self.author.clone())
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(author_ink)
                .cursor_pointer()
                .hover(|s| s.underline())
                .child(flair::name(&self.author, self.flair.gradient))
                .when_some(self.on_author.clone(), |d, f| d.on_click(move |e, window, cx| f(e, window, cx)))
                .context_menu(author_menu())
        };
        let status = match &self.state {
            // Without a line of its own: the height must not change once it is confirmed.
            MessageState::Normal | MessageState::Pending(None) => None,
            MessageState::Pending(Some(progress)) => Some(
                status_line(Glyph::Upload, cx.tr(Label::Sending), muted.into(), None).child(
                    div().w(px(160.0)).h(px(4.0)).rounded_full().bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST)).child(
                        div()
                            .h_full()
                            .w(relative(progress.clamp(0.0, 1.0)))
                            .rounded_full()
                            .bg(color(ColorRole::PRIMARY)),
                    ),
                ),
            ),
            MessageState::Deleted if self.deleted_quietly => None,
            MessageState::Deleted => {
                let text = self.deleted_note.unwrap_or_else(|| cx.tr(Label::Deleted));
                Some(status_line(Glyph::Delete, text, color(ColorRole::ERROR).into(), None))
            }
            MessageState::Failed(reason) => {
                let text = format!("{} — {reason}", cx.tr(Label::SendFailed));
                let retry = self.on_retry.map(|f| (cx.tr(Label::Retry), f));
                Some(status_line(Glyph::Error, text.into(), color(ColorRole::ERROR).into(), retry))
            }
        };
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(4.0))
            .when(matches!(self.state, MessageState::Pending(_)), |d| d.opacity(0.6))
            .text_color(ink);

        let body =
            if inline {
                let time = div()
                    .id("time")
                    .w(text_px(INLINE_TIME))
                    .flex_none()
                    .when(self.grouped && !active, |d| d.invisible())
                    .tooltip(tip(self.full_time.clone()))
                    .child(time_text(self.time.clone()));
                let name = div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .w(text_px(INLINE_NAME))
                    .children((!self.grouped).then(|| author("author")));
                let reply = self.reply.map(|r| reply_line(r, self.on_reply, px(0.0), cx));
                div()
                    .flex()
                    .w_full()
                    .gap(px(6.0))
                    .child(time)
                    .child(name)
                    .child(content.gap(px(2.0)).children(reply).children(self.children).children(status))
            } else {
                let avatar = m.avatar_message;
                let gutter = div().id("gutter").flex().flex_none().justify_center().w(px(avatar)).map(|gutter| {
                    if self.grouped {
                        gutter
                            .when(!active, |d| d.invisible())
                            .tooltip(tip(self.full_time.clone()))
                            .child(time_text(self.time.clone()).text_size(text_px(10.0)))
                    } else {
                        gutter
                            .pt(px(2.0))
                            .cursor_pointer()
                            .child(
                                Avatar::new("avatar", self.author.clone(), avatar)
                                    .image(self.avatar)
                                    .decoration(self.flair.decoration),
                            )
                            .when_some(self.on_author.clone(), |d, f| d.on_click(move |e, window, cx| f(e, window, cx)))
                            .context_menu(author_menu())
                    }
                });
                let header = (!self.grouped).then(|| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .min_w_0()
                        .child(author("author"))
                        .children(self.tag.map(|t| tag(t, ColorRole::PRIMARY, ColorRole::ON_PRIMARY)))
                        .children(self.flair.tag.map(|t| t.render(self.on_author.clone())))
                        .children(self.role)
                        .child(div().id("time").flex_none().tooltip(tip(self.full_time)).child(time_text(self.time)))
                });
                let gap = m.gap * 1.5;
                let reply = self.reply.map(|r| {
                    // A line curves from the avatar up to the answered message.
                    let curve = div()
                        .absolute()
                        .left(px(avatar / 2.0 - 1.0))
                        .top(px(9.0))
                        .w(px(avatar / 2.0 + gap - 4.0))
                        .h(px(11.0))
                        .border_l_2()
                        .border_t_2()
                        .rounded_tl(px(8.0))
                        .border_color(color(ColorRole::OUTLINE_VARIANT));
                    reply_line(r, self.on_reply, px(avatar + gap), cx).relative().pb(px(2.0)).child(curve)
                });
                div().flex().flex_col().w_full().children(reply).child(
                    div().flex().w_full().gap(px(gap)).child(gutter).child(
                        content
                            .child(
                                div().flex().flex_col().w_full().min_w_0().children(header).child(
                                    div().flex().flex_col().w_full().min_w_0().gap(px(6.0)).children(self.children),
                                ),
                            )
                            .children(status),
                    ),
                )
            };

        let toolbar = self.toolbar.filter(|_| active).map(|build| {
            let size = (m.touch_target * 0.9).clamp(20.0, 40.0);
            let buttons = build(cx).into_iter().map(|b| b.size(size).icon_size((size * 0.62).round()));
            floating(cx.ui().radius(size * 0.45))
                .absolute()
                .top(px(if inline { -4.0 } else { -size * 0.35 }))
                .right(px(m.padding))
                .flex()
                .items_center()
                .p(px(2.0))
                .children(buttons)
        });
        let bar = self.mentioned.then(|| {
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(px(3.0))
                .rounded_r_full()
                .bg(mention.map_or_else(|| Hsla::from(color(ColorRole::TERTIARY)), |c| Hsla::from(rgb(c))))
        });
        let above = if self.grouped { m.message_gap } else { m.group_gap };
        let row_state = row.clone();
        div().w_full().pt(px(above)).child(
            div()
                .id(("row", self.key))
                .role(Role::ListItem)
                .aria_label(self.author.clone())
                .track_focus(&focus)
                .tab_index(0)
                .relative()
                .w_full()
                .px(px(m.padding))
                .py(px(if inline { 1.0 } else { 2.0 }))
                .text_size(text_px(if inline { 14.0 } else { 15.0 }))
                .line_height(text_px(if inline { 18.0 } else { 21.0 }))
                .when_some(background, |d, b| d.bg(b))
                .when(hovered, |d| {
                    d.bg(background.map_or_else(
                        || tint(ColorRole::ON_SURFACE, state::HOVER * 0.5),
                        |b| b.blend(tint(ColorRole::ON_SURFACE, state::HOVER * 0.5)),
                    ))
                })
                .focus_visible(|s| s.shadow(focus_ring()))
                .when(self.focused, |d| d.shadow(focus_ring()))
                .on_hover(move |hovered, _, cx| {
                    row_state.update(cx, |row, cx| {
                        row.hovered = *hovered;
                        cx.notify();
                    });
                })
                .context_menu(self.on_menu)
                .children(bar)
                .child(body)
                .children(toolbar),
        )
    }
}

fn status_line(glyph: Glyph, text: SharedString, ink: Hsla, action: Option<(SharedString, OnClick)>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .type_scale(Type::Small)
        .text_color(ink)
        .child(icon(glyph, px(14.0)))
        .child(div().min_w_0().child(text))
        .children(action.map(|(label, f)| {
            div()
                .id("retry")
                .role(Role::Button)
                .aria_label(label.clone())
                .tab_index(0)
                .flex_none()
                .px(px(6.0))
                .rounded(px(4.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(ColorRole::PRIMARY))
                .states(None, ColorRole::PRIMARY)
                .child(label)
                .on_click(f)
        }))
}

fn reply_line(reply: ReplyPreview, on_click: Option<OnClick>, indent: Pixels, cx: &App) -> Div {
    let ink = reply.author_color.map_or_else(|| color(ColorRole::ON_SURFACE).into(), readable);
    let size = 16.0;
    let line = div()
        .id("reply")
        .flex()
        .items_center()
        .gap(px(5.0))
        .min_w_0()
        .type_scale(Type::Small)
        .text_color(color(ColorRole::ON_SURFACE_VARIANT));
    let line = match reply.author {
        Some(author) => line
            .cursor_pointer()
            .hover(|s| s.text_color(color(ColorRole::ON_SURFACE)))
            .child(Avatar::new("reply-avatar", author.clone(), size).image(reply.avatar))
            .child(
                div()
                    .flex_none()
                    .max_w(px(180.0))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
                    .child(flair::name(&author, reply.gradient)),
            )
            .child(div().min_w_0().truncate().child(reply.text))
            .when_some(on_click, |d, f| d.on_click(f)),
        None => {
            line.child(icon(Glyph::Reply, px(size - 2.0))).child(div().italic().child(cx.tr(Label::OriginalDeleted)))
        }
    };
    div().flex().w_full().min_w_0().pl(indent).child(line)
}

/// Joins, pins, boosts: an icon and a sentence.
#[derive(IntoElement)]
pub struct SystemRow {
    key: u64,
    glyph: Glyph,
    time: SharedString,
    children: Vec<AnyElement>,
}

impl SystemRow {
    pub fn new(key: u64, glyph: Glyph, time: impl Into<SharedString>) -> Self {
        Self { key, glyph, time: time.into(), children: Vec::new() }
    }
}

impl ParentElement for SystemRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SystemRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = cx.ui().metrics();
        let gutter = if cx.ui().is_inline() {
            text_px(INLINE_TIME + INLINE_NAME).into()
        } else {
            Length::from(px(m.avatar_message))
        };
        let time = div().flex_none().whitespace_nowrap().text_size(text_px(11.0)).child(self.time);
        div()
            .id(("system", self.key))
            .flex()
            .w_full()
            .pt(px(m.group_gap))
            .px(px(m.padding))
            .gap(px(m.gap * 1.5))
            .type_scale(Type::Body)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .child(div().flex().flex_none().justify_end().w(gutter).child(icon(self.glyph, px(m.icon_small))))
            .child(div().flex_1().min_w_0().children(self.children))
            .child(time)
    }
}

/// Above the first unread message.
pub fn new_messages_divider(cx: &App) -> Div {
    let (container, content) = crate::theme::danger();
    let line = || div().flex_1().h(px(1.0)).bg(color(container));
    div().flex().w_full().items_center().pt(px(4.0)).px(px(cx.ui().metrics().padding)).child(line()).child(
        div()
            .px(px(8.0))
            .rounded_full()
            .bg(color(container))
            .text_color(color(content))
            .text_size(text_px(11.0))
            .line_height(text_px(16.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child(cx.tr(Label::NewMessages)),
    )
}

/// Between two days.
pub fn date_divider(date: impl Into<SharedString>, cx: &App) -> Div {
    let m = cx.ui().metrics();
    let line = || div().flex_1().h(px(1.0)).bg(color(ColorRole::OUTLINE_VARIANT));
    div()
        .flex()
        .w_full()
        .items_center()
        .gap(px(m.gap))
        .pt(px(m.group_gap))
        .px(px(m.padding))
        .child(line())
        .child(div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(date.into()))
        .child(line())
}

/// The emoji of a reaction.
#[derive(Clone, Debug, PartialEq)]
pub enum ReactionEmoji {
    Unicode(SharedString),
    Custom { name: SharedString, image: Source },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reaction {
    pub emoji: ReactionEmoji,
    pub count: u32,
    pub me: bool,
    /// Of a super reaction, which has a chip of its own.
    pub burst: Option<Burst>,
}

/// Reactions below a message; one more button adds another.
#[derive(IntoElement)]
pub struct ReactionsBar {
    reactions: Vec<Reaction>,
    on_toggle: Option<OnIndex>,
    on_add: Option<OnClick>,
}

impl ReactionsBar {
    pub fn new(reactions: Vec<Reaction>) -> Self {
        Self { reactions, on_toggle: None, on_add: None }
    }

    /// Called with the index of the reaction.
    pub fn on_toggle(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(f));
        self
    }

    pub fn on_add(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_add = Some(Box::new(f));
        self
    }
}

impl RenderOnce for ReactionsBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = cx.ui().metrics();
        let height = (m.touch_target * 0.8).clamp(18.0, 36.0);
        let radius = cx.ui().radius(height / 2.0);
        let emoji_side = (height * 0.64).round();
        let chips = self.reactions.into_iter().enumerate().map(|(i, reaction)| {
            let (container, content) = if reaction.burst.is_some() {
                (ColorRole::SURFACE_CONTAINER_HIGH, ColorRole::ON_SURFACE)
            } else if reaction.me {
                (ColorRole::PRIMARY_CONTAINER, ColorRole::ON_PRIMARY_CONTAINER)
            } else {
                (ColorRole::SURFACE_CONTAINER_HIGH, ColorRole::ON_SURFACE_VARIANT)
            };
            let name = match &reaction.emoji {
                ReactionEmoji::Unicode(glyph) => crate::emoji::by_glyph(glyph)
                    .map_or_else(|| glyph.clone(), |e| e.name(cx.ui().strings().lang()).into()),
                ReactionEmoji::Custom { name, .. } => format!(":{name}:").into(),
            };
            let emoji = match reaction.emoji {
                ReactionEmoji::Unicode(glyph) => emoji_glyph(glyph, emoji_side, cx).into_any_element(),
                ReactionEmoji::Custom { image, .. } => {
                    Picture::square("image", image, emoji_side).fit(crate::media::Fit::Contain).into_any_element()
                }
            };
            let count = match reaction.burst {
                Some(_) => Label::SuperReactionCount(reaction.count),
                None => Label::ReactionCount(reaction.count),
            };
            let ring = match &reaction.burst {
                Some(burst) => burst.ring(reaction.me),
                None if reaction.me => color(ColorRole::PRIMARY).into(),
                None => transparent_black(),
            };
            // Under what is written, over the tone of the chip.
            let ground =
                reaction.burst.as_ref().map(|burst| div().absolute().inset_0().rounded(radius).bg(burst.ground()));
            let sparks = reaction.burst.map(|burst| Sparks { burst, count: reaction.count });
            div()
                .id(("reaction", i))
                .relative()
                .role(Role::Button)
                .aria_label(name.clone())
                .aria_toggled(reaction.me.into())
                .tab_index(0)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(5.0))
                .h(px(height))
                .px(px(height * 0.32))
                .rounded(radius)
                .bg(color(container))
                .text_color(color(content))
                .type_scale(Type::Small)
                .font_weight(FontWeight::MEDIUM)
                .border_1()
                .border_color(ring)
                .states(Some(container), content)
                .tooltip(crate::base::tip_with(name, Some(cx.tr(count))))
                .children(ground)
                .child(emoji)
                .child(reaction.count.to_string())
                .children(sparks)
                .when_some(self.on_toggle.clone(), |d, f| d.on_click(move |_, window, cx| f(i, window, cx)))
        });
        let chips: Vec<_> = chips.collect();
        let add = self.on_add.map(|f| {
            IconBtn::new("add-reaction", Glyph::AddReaction, cx.tr(Label::React))
                .size(height)
                .icon_size(emoji_side)
                .on_click(f)
        });
        div().flex().flex_wrap().w_full().gap(px(4.0)).children(chips).children(add)
    }
}
