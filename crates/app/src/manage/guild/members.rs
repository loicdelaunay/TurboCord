//! Every member: finding them, their roles, and moderating several at once.

use super::permissions;
use crate::{
    bridge::follow,
    dialogs::moderate::{self, Action, Moderated, Person},
    errors, format,
    i18n::{Text, Translate, manage as t, moderation as mt},
    manage::{
        choose::{self, Choice, Look},
        widgets::{Loaded, person, role_chip, select},
    },
    menus, overlay, popups,
    shared::{AppExt, sleep},
    signals,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::{collections::BTreeSet, ops::Range, time::Duration};
use turbocord_core::{
    Change, Key, Snowflake,
    client::{MemberOrder, MemberQuery},
    clock,
};
use turbocord_model::{Member, Permissions};
use turbocord_ui::{
    UiExt,
    base::{IconBtn, tag},
    controls::{Emphasis, SearchBox, button},
    icons::{Glyph, icon},
    overlay::MenuEntry,
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

const ORDERS: [(MemberOrder, Text); 4] = [
    (MemberOrder::LastJoined, t::SORT_JOINED_NEW),
    (MemberOrder::FirstJoined, t::SORT_JOINED_OLD),
    (MemberOrder::NewestAccount, t::SORT_ACCOUNT_NEW),
    (MemberOrder::OldestAccount, t::SORT_ACCOUNT_OLD),
];

/// Enough to look for someone; the search finds the others.
const MAX_ROWS: usize = 10_000;

pub struct Members {
    guild: Key,
    query: Entity<InputState>,
    role: Option<Snowflake>,
    order: MemberOrder,
    people: Loaded<Vec<Member>>,
    total: Option<u32>,
    has_more: bool,
    /// The request under way; a new one replaces it.
    asking: Option<Task<()>>,
    selected: BTreeSet<Snowflake>,
    scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// Where the page after this member starts.
pub fn cursor(last: Option<&Member>) -> Option<(Snowflake, u64)> {
    let member = last?;
    let joined = member.joined_at.as_deref().and_then(clock::parse_iso).unwrap_or_default();
    Some((member.id()?, joined))
}

impl Members {
    pub fn new(guild: Key, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = cx.t(t::SEARCH_MEMBERS);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscriptions = vec![
            cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.reload(true, cx);
                }
            }),
            follow(cx, move |_, batch, cx| {
                if batch.has(Change::Members(guild)) || batch.has(Change::Guild(guild)) {
                    cx.notify();
                }
            }),
            signals::follow(cx, move |this: &mut Self, done: &Moderated, cx| {
                if done.guild == guild {
                    this.moderated(&done.users, done.gone, cx);
                }
            }),
        ];
        let mut this = Self {
            guild,
            query,
            role: None,
            order: MemberOrder::default(),
            people: Loaded::Waiting,
            total: None,
            has_more: false,
            asking: None,
            selected: BTreeSet::new(),
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.reload(false, cx);
        this
    }

    fn wanted(&self, after: Option<(Snowflake, u64)>, cx: &App) -> MemberQuery {
        let name = self.query.read(cx).value().trim().to_owned();
        MemberQuery { name, role: self.role, order: self.order, after }
    }

    /// From the start. While typing, the last letters are waited for.
    fn reload(&mut self, typing: bool, cx: &mut Context<Self>) {
        let (core, guild, query) = (cx.core().clone(), self.guild, self.wanted(None, cx));
        self.selected.clear();
        self.asking = Some(cx.spawn(async move |this, cx| {
            if typing {
                sleep(&core, Duration::from_millis(300)).await;
            }
            let result = core.browse_members(guild, query).await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                (this.total, this.has_more) = result.as_ref().map_or((None, false), |p| (p.total, p.has_more));
                this.people = Loaded::from(result.map(|p| p.members), cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        let after = cursor(self.people.ready().and_then(|p| p.last()));
        if self.asking.is_some() || !self.has_more || after.is_none() {
            return;
        }
        let (core, guild, query) = (cx.core().clone(), self.guild, self.wanted(after, cx));
        self.asking = Some(cx.spawn(async move |this, cx| {
            let result = core.browse_members(guild, query).await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                match (result, this.people.ready_mut()) {
                    (Ok(page), Some(people)) => {
                        let known: BTreeSet<_> = people.iter().filter_map(Member::id).collect();
                        let new = page.members.into_iter().filter(|m| m.id().is_some_and(|id| !known.contains(&id)));
                        let before = people.len();
                        people.extend(new);
                        // A server repeating itself must not be asked for ever.
                        this.has_more = page.has_more && people.len() > before && people.len() < MAX_ROWS;
                    }
                    (Err(e), _) => {
                        this.has_more = false;
                        let text = errors::describe(&e, cx.lang());
                        overlay::toast(text, cx);
                    }
                    _ => {}
                }
                cx.notify();
            });
        }));
    }

    fn moderated(&mut self, users: &[Snowflake], gone: bool, cx: &mut Context<Self>) {
        self.selected.retain(|id| !users.contains(id));
        if gone {
            if let Some(people) = self.people.ready_mut() {
                people.retain(|m| m.id().is_none_or(|id| !users.contains(&id)));
            }
            self.total = self.total.map(|n| n.saturating_sub(users.len() as u32));
            return cx.notify();
        }
        for user in users.iter().copied() {
            let (core, guild) = (cx.core().clone(), self.guild);
            cx.spawn(async move |this, cx| {
                let Ok(new) = core.member(guild, user).await else { return };
                let _ = this.update(cx, |this, cx| {
                    let people = this.people.ready_mut().into_iter().flatten();
                    if let Some(member) = people.into_iter().find(|m| m.id() == Some(user)) {
                        *member = new;
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn toggle(&mut self, id: Snowflake, cx: &mut Context<Self>) {
        if !self.selected.remove(&id) {
            self.selected.insert(id);
        }
        cx.notify();
    }

    /// The members ticked, with their names.
    fn chosen(&self) -> Vec<Person> {
        let people = self.people.ready().into_iter().flatten();
        people
            .filter(|m| m.id().is_some_and(|id| self.selected.contains(&id)))
            .filter_map(|m| Some((m.id()?, name(m))))
            .collect()
    }

    fn give_role(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (guild, users, this) = (self.guild, self.selected.clone(), cx.weak_entity());
        let list = move |cx: &App| {
            choose::roles(guild, |r| r.id != guild.id && !r.managed && super::is_editable_role(guild, r, cx), cx)
        };
        choose::open(at, list, window, cx, move |role, _, cx| {
            let (core, users, this) = (cx.core().clone(), users.clone(), this.clone());
            cx.spawn(async move |cx: &mut AsyncApp| {
                let mut failure = None;
                for user in &users {
                    if let Err(e) = core.add_role(guild, *user, Snowflake(role)).await {
                        failure = Some(e);
                    }
                }
                cx.update(|cx| {
                    if let Some(e) = failure {
                        overlay::toast(errors::describe(&e, cx.lang()), cx);
                    }
                    let users: Vec<_> = users.into_iter().collect();
                    let _ = this.update(cx, |this, cx| this.moderated(&users, false, cx));
                });
            })
            .detach();
        });
    }

    fn choose_role(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (guild, this) = (self.guild, cx.weak_entity());
        let list = move |cx: &App| {
            let all = Choice::new(0, cx.t(t::ALL_ROLES), Look::Glyph(Glyph::Members));
            std::iter::once(all).chain(choose::roles(guild, |r| r.id != guild.id, cx)).collect()
        };
        choose::open(at, list, window, cx, move |id, _, cx| {
            let _ = this.update(cx, |this, cx| {
                this.role = Some(Snowflake(id)).filter(|id| id.0 != 0);
                this.reload(false, cx);
            });
        });
    }

    fn choose_order(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (this, current) = (cx.weak_entity(), self.order);
        overlay::menu(at, window, cx, move |_, cx| {
            let entry = |(order, label): (MemberOrder, Text)| {
                let this = this.clone();
                MenuEntry::new(cx.t(label), move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.order = order;
                        this.reload(false, cx);
                    });
                })
                .checked(order == current)
            };
            ORDERS.into_iter().map(entry).collect()
        });
    }

    fn rows(&mut self, range: Range<usize>, height: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let count = self.people.ready().map_or(0, Vec::len);
        if range.end + 20 >= count && self.has_more && self.asking.is_none() {
            // Not while the list is being drawn.
            let this = cx.weak_entity();
            cx.defer(move |cx| _ = this.update(cx, |this, cx| this.load_more(cx)));
        }
        let guild = self.guild;
        let wide = self.selected.is_empty();
        let mut rows = Vec::with_capacity(range.len());
        for index in range {
            let Some(listed) = self.people.ready().and_then(|p| p.get(index)) else { continue };
            let Some(user) = listed.user.clone() else { continue };
            // What the core heard since the list was received wins.
            let member = cx.core().read(|s| s.guild(guild).and_then(|g| g.members.get(&user.id).cloned()));
            let member = member.unwrap_or_else(|| listed.clone());
            rows.push(self.row(&user, &member, height, wide, cx));
        }
        rows
    }

    fn row(
        &self,
        user: &turbocord_model::User,
        member: &Member,
        height: f32,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let m = *cx.ui().metrics();
        let (guild, id) = (self.guild, user.id);
        let ticked = self.selected.contains(&id);
        let (roles, owner, can) = cx.core().read(|s| {
            let state = s.guild(guild);
            let mut roles: Vec<_> = state
                .into_iter()
                .flat_map(|g| &g.info.roles)
                .filter(|r| member.roles.contains(&r.id))
                .map(|r| (r.position, r.name.clone(), r.color))
                .collect();
            roles.sort_by_key(|r| std::cmp::Reverse(r.0));
            let owner = state.is_some_and(|g| g.info.owner_id == Some(id));
            let rank = roles.first().map_or(0, |r| r.0);
            let mine = s.instance(guild.instance).map(|i| i.me.id).unwrap_or_default();
            // Someone from this list may be unknown to the core, which could not tell.
            let can = !owner && state.is_some_and(|g| g.rank(mine) > rank);
            (roles, owner, can)
        });
        let ink = roles.iter().find(|r| r.2 != 0).map(|r| r.2);
        let now = clock::now_ms();
        let silenced =
            member.communication_disabled_until.as_deref().and_then(clock::parse_iso).is_some_and(|until| until > now);
        let date = |ms: u64| format::short_date(cx.lang(), format::local(ms).date_naive());
        let joined = member.joined_at.as_deref().and_then(clock::parse_iso).map(date);
        let detail = match &joined {
            Some(joined) => format!("{} · {}", user.username, t::joined(cx.lang(), joined)),
            None => user.username.clone(),
        };
        let (known, met) = (user.clone(), user.clone());
        let shown = if m.list_row < 40.0 { 2 } else { 3 };
        let more = roles.len().saturating_sub(shown);
        let chips = roles.iter().take(shown).map(|(_, name, rgb)| role_chip(name.clone(), *rgb, cx));
        let chips: Vec<_> = chips.collect();
        let check = div()
            .id("check")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(20.0))
            .rounded(px(5.0))
            .when(!can, |d| d.opacity(0.3))
            .when(ticked, |d| d.bg(color(ColorRole::PRIMARY)).text_color(color(ColorRole::ON_PRIMARY)))
            .when(!ticked, |d| d.border_2().border_color(color(ColorRole::ON_SURFACE_VARIANT)))
            .when(ticked, |d| d.child(icon(Glyph::Check, px(16.0))))
            .when(can, |d| {
                d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle(id, cx);
                }))
            });
        div()
            .id(("member", id.0))
            .flex()
            .items_center()
            .w_full()
            .h(px(height))
            .px(px(m.gap))
            .gap(px(m.gap * 1.25))
            .rounded(cx.ui().radius(12.0))
            .cursor_pointer()
            .when(ticked, |d| d.bg(color(ColorRole::SECONDARY_CONTAINER)))
            .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
            .child(check)
            .child(person(guild.instance, Some(guild.id), user, name(member), ink, Some(detail.into()), cx))
            .when(owner, |d| d.child(icon(Glyph::Crown, px(m.icon_small)).text_color(color(ColorRole::WARNING))))
            .when(silenced, |d| {
                d.child(tag(cx.t(t::TIMED_OUT), ColorRole::ERROR_CONTAINER, ColorRole::ON_ERROR_CONTAINER))
            })
            .when(wide, |d| {
                d.children(chips).when(more > 0, |d| {
                    d.child(
                        div()
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(format!("+{more}")),
                    )
                })
            })
            .child(IconBtn::new("more", Glyph::MoreVert, cx.t(crate::i18n::menus::MORE)).on_click(
                move |e, window, cx| {
                    cx.stop_propagation();
                    menus::user::open_known(guild, known.clone(), e.position(), window, cx);
                },
            ))
            .on_click(move |e, window, cx| popups::profile::open(guild, id, e.position(), window, cx))
            .on_mouse_down(MouseButton::Right, move |e, window, cx| {
                menus::user::open_known(guild, met.clone(), e.position, window, cx);
            })
            .into_any_element()
    }

    /// What can be done to those who are ticked.
    fn bulk(&self, cx: &mut Context<Self>) -> Div {
        let m = *cx.ui().metrics();
        let can = |p| permissions(self.guild, cx).contains(p);
        let act = |id, label: Text, action: Action, allowed: bool, cx: &mut Context<Self>| {
            allowed.then(|| {
                let emphasis = if action == Action::Timeout { Emphasis::Tonal } else { Emphasis::Danger };
                button(id, cx.t(label), emphasis, cx).on_click(cx.listener(move |this, _, window, cx| {
                    moderate::open(action, this.guild, this.chosen(), window, cx);
                }))
            })
        };
        let (roles, moderates, kicks, bans) = (
            can(Permissions::MANAGE_ROLES),
            can(Permissions::MODERATE_MEMBERS),
            can(Permissions::KICK_MEMBERS),
            can(Permissions::BAN_MEMBERS),
        );
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .w_full()
            .gap(px(m.gap))
            .p(px(m.gap))
            .pl(px(m.padding))
            .rounded(cx.ui().radius(16.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .child(div().type_scale(Type::Label).child(t::selected(cx.lang(), self.selected.len())))
            .child(div().flex_1())
            .when(roles, |d| {
                d.child(
                    button("role", cx.t(t::ADD_ROLE), Emphasis::Tonal, cx).on_click(
                        cx.listener(|this, e: &ClickEvent, window, cx| this.give_role(e.position(), window, cx)),
                    ),
                )
            })
            .children(act("timeout", mt::TIMEOUT, Action::Timeout, moderates, cx))
            .children(act("kick", mt::KICK, Action::Kick, kicks, cx))
            .children(act("ban", mt::BAN, Action::Ban, bans, cx))
            .child(IconBtn::new("clear", Glyph::Close, cx.t(t::UNSELECT)).on_click(cx.listener(|this, _, _, cx| {
                this.selected.clear();
                cx.notify();
            })))
    }
}

fn name(member: &Member) -> SharedString {
    let user = member.user.as_ref();
    member.nick.clone().or_else(|| user.map(|u| u.display_name().to_owned())).unwrap_or_default().into()
}

impl Render for Members {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let guild = self.guild;
        let role = self.role.and_then(|id| cx.core().read(|s| s.guild(guild)?.role(id).cloned()));
        let role = match role {
            Some(role) => Choice::new(role.id.0, role.name, Look::Dot(role.color)),
            None => Choice::new(0, cx.t(t::ALL_ROLES), Look::Glyph(Glyph::Badge)),
        };
        let order = ORDERS.iter().find(|(o, _)| *o == self.order).map_or(t::SORT, |(_, label)| *label);
        let order = Choice::new(0, cx.t(order), Look::Glyph(Glyph::Tune));
        let filters =
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .w_full()
                .gap(px(m.gap))
                .child(div().flex_1().min_w(px(200.0)).child(SearchBox::new("search", &self.query)))
                .child(div().w(px(180.0)).child(select("role", &role, cx).on_click(
                    cx.listener(|this, e: &ClickEvent, window, cx| this.choose_role(e.position(), window, cx)),
                )))
                .child(div().w(px(200.0)).child(select("order", &order, cx).on_click(
                    cx.listener(|this, e: &ClickEvent, window, cx| this.choose_order(e.position(), window, cx)),
                )));
        let count = self.people.ready().map_or(0, Vec::len);
        let height = (m.avatar_list + m.gap * 1.5).max(m.list_row);
        let content = match self.people.placeholder(cx.listener(|this, _, _, cx| this.reload(false, cx)), cx) {
            Some(waiting) => waiting,
            None if count == 0 => EmptyState::new(Glyph::Search, cx.t(t::NO_MEMBERS)).into_any_element(),
            None => uniform_list(
                "members",
                count,
                cx.processor(move |this, range: Range<usize>, _, cx| this.rows(range, height, cx)),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element(),
        };
        let total = self.total.map(|n| {
            div()
                .flex_none()
                .type_scale(Type::Small)
                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                .child(crate::i18n::shell::members(cx.lang(), u64::from(n)))
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap(px(m.gap))
            .child(filters)
            .children(total)
            .child(div().flex_1().min_h_0().child(content))
            .when(!self.selected.is_empty(), |d| d.child(self.bulk(cx)))
    }
}
