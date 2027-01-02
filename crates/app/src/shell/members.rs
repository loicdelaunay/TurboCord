//! Who is in the active pane: the list the server sorts and sends by parts, drawn line by line.

use crate::{
    bridge::follow,
    flair,
    i18n::{Lang, Translate, shell as t},
    images, menus,
    people::{presence, status_text},
    plugins::shown,
    popups,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    Change, Key, Location, Snowflake, State,
    state::{Instance, MemberRow as Line},
};
use turbocord_model::{ChannelKind, Status, User};
use turbocord_plugin_host::Target;
use turbocord_ui::{
    UiExt,
    avatar::{Presence, RoleBadge},
    base::IconBtn,
    channels::{MemberRow, section_title},
    flair::Flair,
    icons::Glyph,
    media::Source,
    page::{EmptyState, skeleton},
    theme::{ColorRole, Type, TypeExt, color, text_px},
};

pub struct Members {
    scroll: UniformListScrollHandle,
    shown: Option<Key>,
    /// Its first line is that of the window, under its buttons.
    first_line: bool,
    _follow: Subscription,
}

/// Whether a place has a list of members.
pub fn applies(state: &State, place: &Location) -> bool {
    let kind = place.channel().and_then(|key| state.channel(key)).map(|c| c.kind);
    kind.is_some_and(|k| k.has_messages() && !k.is_voice() && k != ChannelKind::Dm)
}

struct Person {
    name: SharedString,
    avatar: Option<Source>,
    color: Option<u32>,
    flair: Flair,
    presence: Presence,
    status: Option<SharedString>,
    bot: bool,
    role: Option<RoleBadge>,
    owner: bool,
    typing: bool,
}

fn person(state: &State, instance: &Instance, channel: Key, user: &User, side: f32, lang: Lang) -> Person {
    let guild = instance.guild_of(channel.id);
    let known = instance.presences.get(&user.id);
    Person {
        name: state.display_name(channel, user).to_owned().into(),
        avatar: images::member_avatar(instance, guild.map(|g| g.info.id), user, side),
        color: state.name_color(channel, user.id),
        flair: flair::of(state, channel, user, side, flair::Place::List, lang),
        // The gateway does not always tell our own.
        presence: presence(if user.id == instance.me.id {
            instance.account.status.or(Some(Status::Online))
        } else {
            known.map(|p| p.status)
        }),
        status: known.and_then(status_text).map(SharedString::from),
        bot: user.bot,
        role: images::role_badge(state, channel, user.id),
        owner: match guild {
            Some(guild) => guild.info.owner_id == Some(user.id),
            None => instance.channel(channel.id).is_some_and(|c| c.owner_id == Some(user.id)),
        },
        typing: state.typing(channel).any(|k| k.id == user.id),
    }
}

/// `id` is a role, `online` or `offline`.
fn group_name(state: &State, guild: Key, id: &str, lang: Lang) -> String {
    match id {
        "online" => t::MEMBERS_ONLINE.get(lang).into(),
        "offline" => t::MEMBERS_OFFLINE.get(lang).into(),
        role => {
            let role = role.parse().ok().and_then(|id: Snowflake| state.guild(guild)?.role(id));
            role.map_or_else(|| "…".to_owned(), |r| r.name.clone())
        }
    }
}

impl Members {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this, batch, cx| {
            let mine = this.shown.is_some_and(|key| {
                batch.has(Change::Typing(key))
                    || batch.any(|c| matches!(c, Change::Members(g) | Change::Guild(g) if g.instance == key.instance))
            });
            if mine
                || batch.has(Change::Presence)
                || batch.has(Change::Tabs)
                || batch.has(Change::PrivateChannels)
                || batch.has(Change::Settings)
            {
                cx.notify();
            }
        });
        let ornaments = shown::follow(cx, |_, t| matches!(t, Target::Member(_)));
        let follow = Subscription::join(follow, ornaments);
        Self { scroll: UniformListScrollHandle::new(), shown: None, first_line: false, _follow: follow }
    }

    pub fn set_first_line(&mut self, first: bool, cx: &mut Context<Self>) {
        if self.first_line != first {
            self.first_line = first;
            cx.notify();
        }
    }

    /// What reduces the list, and what gives it back its width.
    fn head(faces: bool, first_line: bool, cx: &App) -> impl IntoElement + use<> {
        let side = 24.0;
        let button =
            |id: &'static str, glyph, label, run: fn(&mut super::Shell, &mut Window, &mut Context<super::Shell>)| {
                let button = IconBtn::new(id, glyph, cx.t(label)).size(side);
                div()
                    .debug_selector(move || id.into())
                    .occlude()
                    .child(button.on_click(move |_, window, cx| super::with_shell(window, cx, run)))
            };
        let whole =
            button("members-whole", Glyph::ChevronLeft, t::WHOLE_MEMBERS, |s, w, cx| s.reduce_members(false, w, cx));
        let less =
            button("members-faces", Glyph::ChevronRight, t::REDUCE_MEMBERS, |s, w, cx| s.reduce_members(true, w, cx));
        let hide = button("members-hide", Glyph::ChevronRight, t::HIDE_MEMBERS, |s, _, cx| s.toggle_members(cx));
        let tabs = turbocord_ui::tabs::tab_height(cx).max(side + 4.0);
        // The buttons of the window take all of the line when only avatars are left.
        let (above, height) = match (first_line, faces) {
            (true, true) => (tabs, side + 4.0),
            (true, false) => (0.0, tabs),
            (false, _) => (0.0, side + 4.0),
        };
        div()
            .pt(px(above))
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(above + height))
            .when(first_line, |d| d.window_control_area(WindowControlArea::Drag))
            .map(|d| match faces {
                true => d.justify_center().child(whole).child(hide),
                false => d.px(px(cx.ui().metrics().gap)).child(less),
            })
    }

    fn line(channel: Key, index: usize, faces: bool, cx: &App) -> AnyElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        enum Shown {
            Title(String, String),
            Person(Snowflake, Box<Person>),
        }
        let shown = cx.core().read(|s| {
            let instance = s.instance(channel.instance)?;
            let one = |user: Snowflake| {
                let user = s.user(channel.with(user))?;
                Some(Shown::Person(user.id, Box::new(person(s, instance, channel, user, m.avatar_list, lang))))
            };
            let Some(guild) = instance.guild_of(channel.id) else {
                // A group, or one person: everybody at once, ourselves last.
                let people = &instance.channel(channel.id)?.recipient_ids;
                return match index {
                    0 => {
                        let count = (people.len() + 1).to_string();
                        Some(Shown::Title(t::group(lang, t::MEMBERS.get(lang), &count), count))
                    }
                    i => one(people.get(i - 1).copied().unwrap_or(instance.me.id)),
                };
            };
            let list = guild.member_list.as_ref()?;
            match list.row(index)? {
                Line::Group { id, .. } => {
                    let name = group_name(s, channel.with(guild.info.id), id, lang);
                    let count = crate::i18n::grouped(lang, u64::from(list.count(id)));
                    Some(Shown::Title(t::group(lang, name, &count), count))
                }
                Line::Member(user) => one(*user),
            }
        });
        let line = match shown {
            // Only how many they are, under a line.
            Some(Shown::Title(title, count)) if faces => div()
                .id(("group", index))
                .flex()
                .flex_col()
                .items_center()
                .justify_end()
                .size_full()
                .gap(px(4.0))
                .pb(px(2.0))
                .tooltip(turbocord_ui::base::tip(title))
                .when(index > 0, |d| d.child(div().w(px(24.0)).h(px(1.0)).bg(color(ColorRole::OUTLINE_VARIANT))))
                .child(div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(count))
                .into_any_element(),
            Some(Shown::Title(title, _)) => {
                div().flex().items_end().size_full().child(section_title(title, cx)).into_any_element()
            }
            Some(Shown::Person(id, p)) => MemberRow::new(("member", index), p.name, p.presence)
                .avatar(p.avatar)
                .name_color(p.color)
                .flair(p.flair)
                .status(p.status)
                .tag(p.bot.then(|| cx.t(t::APP_TAG)))
                .role(p.role)
                .owner(p.owner.then(|| cx.t(t::OWNER)))
                .typing(p.typing)
                .compact(faces)
                .ornaments(shown::ornaments(Target::Member(channel.with(id)), cx))
                .on_click(move |e, window, cx| popups::profile::open(channel, id, e.position(), window, cx))
                .on_menu(move |at, window, cx| menus::user::open(channel, id, at, window, cx))
                .into_any_element(),
            // On its way.
            None => div()
                .flex()
                .items_center()
                .size_full()
                .px(px(m.gap))
                .gap(px(m.gap))
                .child(skeleton(px(m.avatar_list), px(m.avatar_list), cx).rounded_full())
                .child(skeleton(relative(0.5), text_px(12.0), cx))
                .into_any_element(),
        };
        let side = if faces { m.gap * 0.5 } else { m.gap };
        div().w_full().h(px(m.member_row)).px(px(side)).child(line).into_any_element()
    }
}

impl Render for Members {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let faces = crate::look::sizes(cx).faces;
        let panel = div().flex().flex_col().size_full().bg(color(ColorRole::SURFACE_CONTAINER_LOW));
        let panel = panel.child(Self::head(faces, self.first_line, cx));
        let found = cx.core().read(|s| {
            // Nobody will ever be listed for a channel that was deleted.
            let channel = s.tabs().active().location.channel().filter(|c| !s.is_gone(*c))?;
            let count = match s.guild_of(channel) {
                Some(guild) => s.guild(guild)?.member_list.as_ref().map(|l| l.len()),
                None => s.channel(channel).map(|c| c.recipient_ids.len() + 2),
            };
            Some((channel, count))
        });
        // Only next to several panes, where another one has members.
        let Some((channel, count)) = found else {
            self.shown = None;
            return panel.when(!faces, |p| p.child(EmptyState::new(Glyph::Members, cx.t(t::NO_MEMBERS))));
        };
        if self.shown != Some(channel) {
            self.shown = Some(channel);
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        let Some(count) = count else {
            // Asks for the first lines: the rest follows the scroll.
            ask(0..1, cx);
            let m = *cx.ui().metrics();
            return panel.child(turbocord_ui::page::row_skeletons(12, m.member_row, m.avatar_list, cx));
        };
        panel.child(
            div().flex_1().min_h_0().w_full().child(
                uniform_list("members", count, move |range, _, cx| {
                    ask(range.clone(), cx);
                    range.map(|i| Self::line(channel, i, faces, cx)).collect::<Vec<_>>()
                })
                .track_scroll(&self.scroll)
                .size_full(),
            ),
        )
    }
}

/// Tells the core which lines are on screen, so that the server sends them.
fn ask(lines: std::ops::Range<usize>, cx: &App) {
    let wanted = [lines.start as u32, lines.end.max(1) as u32 - 1];
    if cx.core().read(|s| s.view.members != Some(wanted)) {
        cx.core().view(|v| v.members = Some(wanted));
    }
}
