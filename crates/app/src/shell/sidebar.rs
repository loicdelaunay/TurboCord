//! The channels of the guild of the active pane, or the private conversations.

use super::{
    Rows,
    channel_order::{Target as Drop, drop_on},
    drag::DraggedPlace,
    navigate::{follow_click, open_in_new_tab},
};
use crate::{
    bridge::{Batch, follow},
    calls::{
        self, Look, PersonView,
        status::{self, Note},
    },
    dialogs, flair,
    i18n::{Translate, shell as t},
    images,
    manage::channel::Access,
    menus,
    people::{presence, status_text},
    plugins::shown,
    shared::{AppExt, act},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::collections::HashMap;
use turbocord_core::{
    Change, InstanceId, Key, Location, Snowflake, State,
    state::{ChannelRow as Row, FriendList, RowKind},
};
use turbocord_model::{ChannelKind, Permissions, RelationshipKind};
use turbocord_plugin_host::Target;
use turbocord_ui::{
    UiExt,
    avatar::Presence,
    base::IconBtn,
    channels::{CategoryHeader, ChannelIcon, ChannelRow},
    controls::SearchBox,
    flair::Decoration,
    icons::{Glyph, icon},
    media::Source,
    page::{EmptyState, row_skeletons},
    theme::{ColorRole, Type, TypeExt, color},
};

#[derive(Clone, PartialEq, Eq, Hash)]
enum RowId {
    Channel(Snowflake),
    /// Someone in a voice channel.
    Voice(Snowflake, Snowflake),
    Note(Snowflake, Note),
}

/// The channels of a guild, or the conversations when there is none.
pub struct Sidebar {
    guild: Option<Key>,
    /// The former lists, so that coming back finds the same scroll.
    rows: Rows<RowId>,
    lines: Vec<Line>,
    /// Those that were on screen, each with what draws it: someone who talks only draws their own.
    channels: HashMap<Snowflake, Entity<ChannelView>>,
    people: HashMap<(Snowflake, Snowflake), Entity<PersonView>>,
    find: Entity<InputState>,
    conversations: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone)]
enum Line {
    Channel(Row),
    Voice {
        channel: Snowflake,
        user: Snowflake,
    },
    /// What a voice channel says of itself.
    Note {
        channel: Snowflake,
        note: Note,
    },
}

impl Line {
    fn id(&self) -> RowId {
        match self {
            Self::Channel(row) => RowId::Channel(row.key.id),
            Self::Voice { channel, user } => RowId::Voice(*channel, *user),
            Self::Note { channel, note } => RowId::Note(*channel, *note),
        }
    }
}

pub fn channel_icon(kind: ChannelKind) -> ChannelIcon {
    match kind {
        ChannelKind::Voice => ChannelIcon::Voice,
        ChannelKind::Stage => ChannelIcon::Stage,
        ChannelKind::Announcement => ChannelIcon::Announcement,
        ChannelKind::Forum => ChannelIcon::Forum,
        ChannelKind::Media => ChannelIcon::Media,
        kind if kind.is_thread() => ChannelIcon::Thread,
        _ => ChannelIcon::Text,
    }
}

/// Lets a row be dragged to a pane and, for who may, others be dropped on it.
fn movable(row: Row, line: AnyElement, cx: &App) -> AnyElement {
    let key = row.key;
    let known = cx.core().read(|s| {
        let channel = s.channel(key)?;
        let guild = s.guild_of(key)?;
        let me = s.instance(key.instance)?.me.id;
        // In the whole guild: the others move too.
        let may = s.guild(guild)?.base_permissions(me).contains(Permissions::MANAGE_CHANNELS);
        Some((SharedString::from(s.channel_name(key)), channel.kind, may && row.kind != RowKind::Thread))
    });
    let Some((name, kind, may)) = known else { return line };
    let category = kind == ChannelKind::Category;
    let glyph = if category { Glyph::Folder } else { channel_icon(kind).glyph() };
    let place = (!category).then_some(Location::Channel(key));
    let dragged = DraggedPlace { place, moved: may.then_some(key), name, glyph };
    if dragged.place.is_none() && !may {
        return line;
    }
    let half = |after: bool| {
        div()
            .absolute()
            .left_0()
            .w_full()
            .h_1_2()
            .map(|d| if after { d.bottom_0() } else { d.top_0() })
            .drag_over::<DraggedPlace>(move |style, dragged, _, _| {
                if dragged.moved.is_none_or(|moved| moved == key) {
                    return style;
                }
                let style = style.border_color(color(ColorRole::PRIMARY));
                if after { style.border_b_2() } else { style.border_t_2() }
            })
            .on_drop(move |dragged: &DraggedPlace, _, cx| {
                if let Some(moved) = dragged.moved {
                    dropped(moved, key, category, after, cx);
                }
            })
    };
    let guild = cx.core().read(|s| s.guild_of(key)).filter(|_| kind.is_voice());
    draggable(("move", key.id.0), dragged, line)
        .debug_selector(move || format!("channel-{}", key.id))
        .when(may, |d| d.child(half(false)).child(half(true)))
        .when_some(guild, |d, guild| calls::accept(d, key, guild))
        .into_any_element()
}

/// A line that can be taken to a pane, or to its tabs.
fn draggable(id: impl Into<ElementId>, dragged: DraggedPlace, line: impl IntoElement) -> Stateful<Div> {
    div().id(id).relative().w_full().on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone())).child(line)
}

fn dropped(moved: Key, on: Key, on_category: bool, after: bool, cx: &mut App) {
    let found = cx.core().read(|s| {
        let guild = s.guild_of(on).filter(|g| Some(*g) == s.guild_of(moved))?;
        let channels: Vec<_> = s.guild(guild)?.channels.values().cloned().collect();
        let channel = s.channel(moved)?;
        // One that followed its category follows the new one; one with permissions
        // of its own keeps them.
        let parent = channel.parent_id.and_then(|p| s.channel(guild.with(p)));
        let synced = parent.is_some_and(|p| Access::of(p).same(&Access::of(channel)));
        let target = if on_category && channel.kind != ChannelKind::Category {
            Drop::Into(on.id)
        } else {
            Drop::Beside { id: on.id, after }
        };
        Some((guild, drop_on(&channels, moved.id, target, synced)))
    });
    if let Some((guild, moves)) = found.filter(|(_, moves)| !moves.is_empty()) {
        act(cx, |core| async move { core.move_channels(guild, moves).await });
    }
}

/// What goes on in a voice channel, and who is there, come right below it.
fn lines(state: &State, guild: Key) -> Vec<Line> {
    let people = |channel: Key| {
        let voice = state.channel(channel).is_some_and(|c| c.kind.is_voice());
        let (before, here, after) = if voice {
            let (before, after) = status::notes(state, channel);
            (before, status::people(state, channel), after)
        } else {
            (None, Vec::new(), None)
        };
        let note = move |note| Line::Note { channel: channel.id, note };
        let here = here.into_iter().map(move |user| Line::Voice { channel: channel.id, user });
        before.map(note).into_iter().chain(here).chain(after.map(note))
    };
    let rows = state.channel_rows(guild, false).into_iter();
    rows.flat_map(|row| std::iter::once(Line::Channel(row)).chain(people(row.key))).collect()
}

/// The line of a channel, drawn again alone.
pub struct ChannelView {
    row: Row,
    #[cfg(test)]
    pub drawn: usize,
    _ornaments: Subscription,
}

impl ChannelView {
    fn new(row: Row, cx: &mut Context<Self>) -> Self {
        let ornaments = shown::follow(cx, |this: &Self, t| matches!(t, Target::Channel(c) if *c == this.row.key));
        Self {
            row,
            #[cfg(test)]
            drawn: 0,
            _ornaments: ornaments,
        }
    }
}

impl Render for ChannelView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        let line = channel(self.row, cx);
        movable(self.row, line, cx)
    }
}

impl Sidebar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t(t::FIND);
        let find = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscriptions = vec![
            follow(cx, Self::changed),
            // The channels of a guild look after theirs.
            shown::follow(cx, |this, t| matches!(t, Target::Channel(_) if this.guild.is_none())),
            cx.subscribe(&find, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let list = ListState::new(0, ListAlignment::Top, px(200.0));
        let mut this = Self {
            guild: None,
            rows: Rows::new(list),
            lines: Vec::new(),
            channels: HashMap::new(),
            people: HashMap::new(),
            find,
            conversations: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this
    }

    fn changed(&mut self, batch: &Batch, cx: &mut Context<Self>) {
        let mine = match self.guild {
            Some(guild) => {
                batch.has(Change::Channels(guild))
                    || batch.has(Change::Guild(guild))
                    || batch.has(Change::Unread(guild))
                    || batch.any(|c| matches!(c, Change::Unread(k) if k.instance == guild.instance))
            }
            None => {
                batch.has(Change::PrivateChannels)
                    || batch.has(Change::Presence)
                    || batch.has(Change::Relationships)
                    || batch.any(|c| matches!(c, Change::Unread(_)))
            }
        };
        if mine || batch.has(Change::Tabs) || batch.instances() {
            self.refresh(cx);
        } else if batch.any(|c| matches!(c, Change::Call | Change::Settings | Change::Relationships)) {
            // Often: who talks. Each one says whether they have to be drawn again.
            for person in self.people.values() {
                person.update(cx, |person, cx| person.refresh(cx));
            }
        }
    }

    /// Over the user panel, as it was last painted unless it changed.
    pub fn whole(this: &Entity<Self>, cx: &App) -> AnyElement {
        // GPUI draws all of a cached view again as soon as one of its parts has changed: while people
        // talk in there, only the lines are kept.
        let live = cx.core().read(|s| s.call.as_ref().and_then(|call| call.guild));
        if live.is_some() && live == this.read(cx).guild {
            return div().flex_1().min_h_0().w_full().child(this.clone()).into_any_element();
        }
        this.clone().cached(StyleRefinement::default().flex_1().min_h_0().w_full()).into_any_element()
    }

    #[cfg(test)]
    pub fn channel_views(&self) -> impl Iterator<Item = (Snowflake, &Entity<ChannelView>)> {
        self.channels.iter().map(|(id, view)| (*id, view))
    }

    #[cfg(test)]
    pub fn person_views(&self) -> impl Iterator<Item = (Snowflake, &Entity<PersonView>)> {
        self.people.iter().map(|((_, user), view)| (*user, view))
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let (guild, lines) = cx.core().read(|s| {
            let guild = match &s.tabs().active().location {
                Location::Channel(key) => s.guild_of(*key),
                Location::Guild(key) => Some(*key),
                _ => None,
            };
            (guild, guild.map(|g| lines(s, g)).unwrap_or_default())
        });
        let ids = lines.iter().map(Line::id).collect();
        if guild == self.guild {
            self.rows.update(ids);
        } else {
            self.rows.reset(ids);
            self.channels.clear();
            self.people.clear();
        }
        (self.guild, self.lines) = (guild, lines);
        let (mut channels, mut people) = (std::mem::take(&mut self.channels), std::mem::take(&mut self.people));
        for line in &self.lines {
            match line {
                Line::Channel(row) => {
                    if let Some(view) = channels.remove(&row.key.id) {
                        view.update(cx, |view, cx| {
                            view.row = *row;
                            cx.notify();
                        });
                        self.channels.insert(row.key.id, view);
                    }
                }
                Line::Voice { channel, user } => {
                    if let Some(view) = people.remove(&(*channel, *user)) {
                        view.update(cx, |view, cx| view.refresh(cx));
                        self.people.insert((*channel, *user), view);
                    }
                }
                Line::Note { .. } => {}
            }
        }
        cx.notify();
    }

    fn line(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(line) = self.lines.get(index).cloned() else { return div().into_any_element() };
        let m = *cx.ui().metrics();
        let line = match line {
            Line::Channel(row) => match row.kind {
                RowKind::Category { open } => {
                    let line = category(row, open, cx);
                    movable(row, line, cx)
                }
                RowKind::Channel | RowKind::Thread => {
                    let view = self.channels.entry(row.key.id);
                    let view = view.or_insert_with(|| cx.new(|cx| ChannelView::new(row, cx))).clone();
                    let style = StyleRefinement::default().flex_none().w_full().h(px(m.channel_row));
                    view.cached(style).into_any_element()
                }
            },
            Line::Voice { channel, user } => {
                let Some(guild) = self.guild else { return div().into_any_element() };
                let view = self.people.entry((channel, user)).or_insert_with(|| {
                    // Under the name of the channel.
                    let look = Look::Line(m.icon);
                    cx.new(|cx| PersonView::new(guild.with(channel), guild, user, look, cx))
                });
                let view = view.clone();
                // The density may be another one.
                view.update(cx, |view, cx| view.set_look(Look::Line(m.icon), cx));
                PersonView::cached(&view, cx).into_any_element()
            }
            Line::Note { channel, note } => match self.guild {
                Some(guild) => status::line(guild.with(channel), note, m.icon, cx),
                None => div().into_any_element(),
            },
        };
        div().w_full().px(px(cx.ui().metrics().gap)).pb(px(1.0)).child(line).into_any_element()
    }

    fn channels(&mut self, guild: Key, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let (name, ready) = cx.core().read(|s| {
            let ready = s.instance(guild.instance).is_some_and(|i| i.ready);
            (s.guild(guild).map(|g| SharedString::from(g.info.name.clone())), ready)
        });
        let header = div()
            .id("guild")
            .role(Role::Button)
            .aria_label(name.clone().unwrap_or_default())
            .tab_index(0)
            .flex()
            .flex_none()
            .items_center()
            .h(px(m.header_height))
            .px(px(m.padding))
            .gap(px(m.gap))
            .type_scale(Type::Title)
            .cursor_pointer()
            .hover(|s| s.bg(turbocord_ui::theme::tint(ColorRole::ON_SURFACE, 0.08)))
            .child(div().flex_1().min_w_0().truncate().child(name.unwrap_or_default()))
            .child(icon(Glyph::ChevronDown, px(m.icon_small)))
            .on_click(move |e, window, cx| menus::guild::open(guild, e.position(), window, cx))
            .on_mouse_down(MouseButton::Right, move |e, window, cx| {
                menus::guild::open(guild, e.position, window, cx);
            });
        let content = if self.lines.is_empty() {
            if ready {
                EmptyState::new(Glyph::Text, cx.t(t::NO_CHANNEL)).detail(cx.t(t::NO_CHANNEL_DETAIL)).into_any_element()
            } else {
                row_skeletons(9, m.channel_row, m.icon, cx).into_any_element()
            }
        } else {
            list(self.rows.list.clone(), cx.processor(|this, i: usize, _, cx| this.line(i, cx)))
                .size_full()
                .into_any_element()
        };
        // Above the channels, as on Discord, once there is something to announce.
        let planned = dialogs::events::upcoming(guild, cx).len();
        let events = (planned > 0).then(|| {
            div().flex_none().px(px(m.gap)).pb(px(m.gap)).child(
                ChannelRow::new("events", crate::i18n::events::count(cx.lang(), planned as u64), ChannelIcon::Events)
                    .on_click(move |_, window, cx| dialogs::events::open(guild, window, cx)),
            )
        });
        // So are the answers to its questions, where it asks some.
        let asks = cx.core().read(|s| s.guild(guild).is_some_and(|g| g.has_onboarding()));
        let answers = asks.then(|| {
            div().flex_none().px(px(m.gap)).pb(px(m.gap)).child(
                ChannelRow::new("answers", cx.t(crate::i18n::arrival::CHANNELS_AND_ROLES), ChannelIcon::Answers)
                    .on_click(move |_, window, cx| crate::arrival::open(guild, window, cx)),
            )
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .children(events)
            .children(answers)
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    fn private(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let wanted = self.find.read(cx).value().trim().to_lowercase();
        let (waiting, asked) =
            cx.core().read(|s| (s.message_requests(None).len(), s.tabs().active().location.is_requests()));
        // Kept while it is shown, to say that none is left.
        let waiting = (waiting > 0 || asked).then(|| {
            let title = crate::i18n::people::REQUESTS;
            div().flex_none().px(px(m.gap)).pb(px(m.gap)).child(draggable(
                "drag-requests",
                DraggedPlace { place: Some(Location::requests()), moved: None, name: cx.t(title), glyph: Glyph::Mail },
                ChannelRow::new("requests", cx.t(title), ChannelIcon::Requests)
                    .selected(asked)
                    .detail((waiting > 0).then(|| waiting.to_string().into()))
                    .on_click(|e, _, cx| follow_click(Location::requests(), e, cx))
                    .on_middle_click(|_, _, cx| open_in_new_tab(Location::requests(), false, cx)),
            ))
        });
        let (conversations, shown, friends, requests) = cx.core().read(|s| {
            let named = |key: Key| wanted.is_empty() || s.channel_name(key).to_lowercase().contains(&wanted);
            let all: Vec<_> = s.conversations(None).into_iter().filter(|c| named(c.key)).collect();
            let received =
                s.friends(FriendList::Pending, None).iter().filter(|f| f.kind == RelationshipKind::Incoming).count();
            let location = s.tabs().active().location.clone();
            (all, location.channel(), location == Location::Friends, received as u32)
        });
        let count = conversations.len();
        let rows = uniform_list("conversations", count, move |range, _, cx| {
            let gap = cx.ui().metrics().gap;
            conversations[range]
                .iter()
                .map(|c| div().px(px(gap)).pb(px(1.0)).w_full().child(conversation(*c, shown, cx)))
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.conversations)
        .size_full();
        let empty = (count == 0).then(|| {
            div()
                .p(px(m.padding))
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(cx.t(t::NO_CONVERSATION))
        });
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(m.header_height.max(m.list_row + m.gap)))
                    .px(px(m.gap))
                    .child(SearchBox::new("find", &self.find)),
            )
            .child(
                div().flex_none().px(px(m.gap)).pb(px(m.gap)).child(draggable(
                    "drag-friends",
                    DraggedPlace {
                        place: Some(Location::Friends),
                        moved: None,
                        name: cx.t(t::FRIENDS),
                        glyph: Glyph::Friends,
                    },
                    ChannelRow::new("friends", cx.t(t::FRIENDS), ChannelIcon::Friends)
                        .selected(friends)
                        .mentions(requests)
                        .on_click(|e, _, cx| follow_click(Location::Friends, e, cx))
                        .on_middle_click(|_, _, cx| open_in_new_tab(Location::Friends, false, cx)),
                )),
            )
            .children(waiting)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .px(px(m.gap * 2.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(turbocord_ui::channels::section_title(cx.t(t::DIRECT_MESSAGES), cx).px_0()),
                    )
                    .child(
                        IconBtn::new("new-group", Glyph::Add, cx.t(crate::i18n::social::NEW_GROUP))
                            .size(m.icon * 1.2)
                            .icon_size(m.icon_small)
                            .on_click(|_, window, cx| dialogs::group::create(window, cx)),
                    ),
            )
            .child(div().flex_1().min_h_0().children(empty).child(rows))
            .into_any_element()
    }
}

fn category(row: Row, open: bool, cx: &App) -> AnyElement {
    let key = row.key;
    let (name, can_create) = cx.core().read(|s| {
        let name = SharedString::from(s.channel_name(key));
        (name, s.permissions(key).contains(Permissions::MANAGE_CHANNELS))
    });
    let header = CategoryHeader::new(("category", key.id.0), name, !open)
        .on_toggle(move |_, _, cx| cx.core().set_collapsed(key, open))
        .on_menu(move |at, window, cx| menus::category::open(key, at, window, cx));
    let header = if can_create {
        header.on_add(move |_, window, cx| dialogs::create_channel::open(key, window, cx))
    } else {
        header
    };
    header.into_any_element()
}

fn channel(row: Row, cx: &App) -> AnyElement {
    let key = row.key;
    struct Shown {
        name: SharedString,
        kind: ChannelKind,
        selected: bool,
        can_invite: bool,
        can_edit: bool,
        /// How many people are in a voice channel that has a limit.
        count: Option<SharedString>,
    }
    let shown = cx.core().read(|s| {
        let permissions = s.permissions(key);
        Some(Shown {
            name: s.channel_name(key).into(),
            kind: s.channel(key)?.kind,
            selected: s.tabs().active().location.channel() == Some(key),
            can_invite: permissions.contains(Permissions::CREATE_INSTANT_INVITE),
            can_edit: permissions.intersects(Permissions::MANAGE_CHANNELS | Permissions::MANAGE_ROLES),
            count: calls::count(s, key),
        })
    });
    let Some(shown) = shown else { return div().into_any_element() };
    let (thread, voice) = (row.kind == RowKind::Thread, shown.kind.is_voice());
    let (invite, edit) = (shown.can_invite && !thread, shown.can_edit && !thread);
    ChannelRow::new(("channel", key.id.0), shown.name, channel_icon(shown.kind))
        .private(row.private && !thread)
        .depth(u8::from(thread))
        .selected(shown.selected)
        .unread(row.badge.unread)
        .mentions(row.badge.mentions)
        .muted(row.muted)
        .detail(shown.count)
        .ornaments(shown::ornaments(Target::Channel(key), cx))
        .actions(move |cx| {
            let invite = invite.then(|| {
                IconBtn::new("invite", Glyph::PersonAdd, cx.t(t::INVITE)).on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    dialogs::invite::open(key, window, cx);
                })
            });
            let edit = edit.then(|| {
                IconBtn::new("edit", Glyph::Settings, cx.t(t::EDIT_CHANNEL)).on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    crate::manage::channel::open(key, None, window, cx);
                })
            });
            invite.into_iter().chain(edit).collect()
        })
        .on_click(move |e, _, cx| {
            follow_click(Location::Channel(key), e, cx);
            // As on Discord. A tab opened behind only shows who is there.
            if voice && !e.modifiers().secondary(cx) && !calls::is_in(key, cx) {
                calls::join(key, cx);
            }
        })
        .on_middle_click(move |_, _, cx| open_in_new_tab(Location::Channel(key), false, cx))
        .on_menu(move |at, window, cx| menus::channel::open(key, at, window, cx))
        .into_any_element()
}

fn conversation(c: turbocord_core::state::Conversation, shown: Option<Key>, cx: &App) -> AnyElement {
    let key = c.key;
    let m = cx.ui().metrics();
    let (side, one_line) = (m.avatar_list, m.member_row < 32.0);
    struct Shown {
        name: SharedString,
        avatar: Option<Source>,
        decoration: Option<Decoration>,
        presence: Option<Presence>,
        detail: Option<SharedString>,
        call: Option<turbocord_ui::channels::VoiceMark>,
    }
    let several = |s: &State| s.instances.len() > 1;
    let origin = |s: &State, id: InstanceId| s.instance(id).map(|i| i.config.name.clone());
    let lang = cx.lang();
    let view = cx.core().read(|s| {
        let instance = s.instance(key.instance)?;
        let channel = instance.private_channels.get(&key.id)?;
        let person = (channel.kind == ChannelKind::Dm).then(|| instance.recipients(channel).next()).flatten();
        let status = person.and_then(|u| instance.presences.get(&u.id));
        let call = calls::mark(s, key, lang);
        let detail = match person {
            _ if call.is_some() => call.as_ref().map(|call| call.label.to_string()),
            Some(_) => status.and_then(status_text),
            None => Some(t::members(lang, channel.recipient_ids.len() as u64 + 1)),
        };
        // With several accounts, where someone is matters more than what they do.
        let place = several(s).then(|| origin(s, key.instance)).flatten();
        let name = match &place {
            // Tight rows have no second line to say it.
            Some(place) if one_line => format!("{place} · {}", s.channel_name(key)),
            _ => s.channel_name(key),
        };
        let detail = [place, detail].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        Some(Shown {
            name: name.into(),
            avatar: images::conversation(instance, channel, side),
            decoration: person.and_then(|user| flair::decoration(s, instance, None, user, side, flair::Place::List)),
            presence: person.map(|_| presence(status.map(|p| p.status))),
            detail: (!detail.is_empty()).then(|| detail.into()),
            call,
        })
    });
    let Some(view) = view else { return div().into_any_element() };
    let dragged = DraggedPlace {
        place: Some(Location::Channel(key)),
        moved: None,
        name: view.name.clone(),
        glyph: if view.presence.is_some() { Glyph::Person } else { Glyph::Members },
    };
    let row = ChannelRow::conversation(
        ElementId::Name(format!("dm-{}-{}", key.instance.0, key.id).into()),
        view.name,
        view.avatar,
        view.presence,
    )
    .called(cx.core().read(|s| s.channel_name(key)))
    .decoration(view.decoration)
    .subtitle(view.detail)
    .mark(view.call)
    .selected(shown == Some(key))
    .unread(c.badge.unread)
    .mentions(c.badge.mentions)
    .muted(c.muted)
    .ornaments(shown::ornaments(Target::Channel(key), cx))
    .actions(move |cx| {
        let close = IconBtn::new("close", Glyph::Close, cx.t(t::CLOSE_CONVERSATION));
        vec![close.on_click(move |_, window, cx| {
            cx.stop_propagation();
            // Closing a group is leaving it.
            if cx.core().read(|s| s.channel(key).is_some_and(|c| c.kind == ChannelKind::GroupDm)) {
                dialogs::group::leave(key, window, cx);
            } else {
                menus::conversation::close(key, cx);
            }
        })]
    })
    .on_click(move |e, _, cx| follow_click(Location::Channel(key), e, cx))
    .on_middle_click(move |_, _, cx| open_in_new_tab(Location::Channel(key), false, cx))
    .on_menu(move |at, window, cx| menus::conversation::open(key, at, window, cx));
    let id = ElementId::Name(format!("drag-{}-{}", key.instance.0, key.id).into());
    draggable(id, dragged, row).into_any_element()
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.guild {
            Some(guild) => self.channels(guild, cx),
            None => self.private(cx),
        };
        div().size_full().bg(color(ColorRole::SURFACE_CONTAINER_LOW)).child(content)
    }
}
