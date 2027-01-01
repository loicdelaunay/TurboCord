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
    channels::{MemberRow, section_title},
    flair::Flair,
    icons::Glyph,
    media::Source,
    page::{EmptyState, skeleton},
    theme::{ColorRole, color, text_px},
};

pub struct Members {
    scroll: UniformListScrollHandle,
    shown: Option<Key>,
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
        Self { scroll: UniformListScrollHandle::new(), shown: None, _follow: follow }
    }

    fn line(channel: Key, index: usize, cx: &App) -> AnyElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        enum Shown {
            Title(String),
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
                    0 => Some(Shown::Title(t::group(lang, t::MEMBERS.get(lang), people.len() + 1))),
                    i => one(people.get(i - 1).copied().unwrap_or(instance.me.id)),
                };
            };
            match guild.member_list.as_ref()?.row(index)? {
                Line::Group { id, count } => {
                    let name = group_name(s, channel.with(guild.info.id), id, lang);
                    Some(Shown::Title(t::group(lang, name, crate::i18n::grouped(lang, u64::from(*count)))))
                }
                Line::Member(user) => one(*user),
            }
        });
        let line = match shown {
            Some(Shown::Title(title)) => {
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
        div().w_full().h(px(m.member_row)).px(px(m.gap)).child(line).into_any_element()
    }
}

impl Render for Members {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = div().size_full().bg(color(ColorRole::SURFACE_CONTAINER_LOW));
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
            return panel.child(EmptyState::new(Glyph::Members, cx.t(t::NO_MEMBERS)));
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
            uniform_list("members", count, move |range, _, cx| {
                ask(range.clone(), cx);
                range.map(|i| Self::line(channel, i, cx)).collect::<Vec<_>>()
            })
            .track_scroll(&self.scroll)
            .size_full(),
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
