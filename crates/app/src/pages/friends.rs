//! Friends of every account: online, all, requests, blocked, and how to add some.

use crate::{
    bridge::follow,
    errors,
    i18n::{Text, Translate, pages as t, people, shell, social},
    images, menus,
    people::{presence, status_text},
    shared::{AppExt, act},
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Change, InstanceId, Key, state::FriendList};
use turbocord_model::RelationshipKind;
use turbocord_ui::{
    UiExt,
    avatar::{Avatar, Presence},
    base::{IconBtn, Tone},
    controls::{Emphasis, SearchBox, button, chip, text_field},
    icons::Glyph,
    media::Source,
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

#[derive(Clone, Copy, PartialEq)]
enum Page {
    List(FriendList),
    Add,
}

pub struct Friends {
    page: Page,
    query: Entity<InputState>,
    /// The account that asks, and the name asked for.
    account: Option<InstanceId>,
    name: Entity<InputState>,
    /// Whether the last request left, and what to say about it.
    answer: Option<(bool, SharedString)>,
    busy: bool,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 3],
}

#[derive(Clone)]
struct Friend {
    key: Key,
    kind: RelationshipKind,
    name: SharedString,
    username: SharedString,
    avatar: Option<Source>,
    presence: Presence,
    detail: SharedString,
}

impl Friends {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = cx.t(social::FIND);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let name = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = [
            follow(cx, |_, batch, cx| {
                if batch.has(Change::Relationships) || batch.has(Change::Presence) || batch.instances() {
                    cx.notify();
                }
            }),
            cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.answer = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.ask(window, cx),
                _ => {}
            }),
        ];
        Self {
            page: Page::List(FriendList::Online),
            query,
            account: cx.core().read(crate::shell::account),
            name,
            answer: None,
            busy: false,
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn people(&self, list: FriendList, cx: &App) -> Vec<Friend> {
        let lang = cx.lang();
        let side = cx.ui().metrics().avatar_list;
        let wanted = self.query.read(cx).value().trim().to_lowercase();
        cx.core().read(|s| {
            let several = s.instances.len() > 1;
            let one = |f: &turbocord_core::state::Friend| {
                let instance = s.instance(f.user.instance)?;
                let user = s.user(f.user)?;
                let name = instance.name_of(None, user);
                if !name.to_lowercase().contains(&wanted) && !user.username.to_lowercase().contains(&wanted) {
                    return None;
                }
                let status = instance.presences.get(&f.user.id).and_then(status_text);
                let what = match f.kind {
                    RelationshipKind::Incoming => Some(t::RECEIVED.get(lang).to_owned()),
                    RelationshipKind::Outgoing => Some(t::SENT.get(lang).to_owned()),
                    RelationshipKind::Blocked => None,
                    _ => status.or_else(|| Some(shell::status(f.status, lang).to_owned())),
                };
                let place = several.then(|| instance.config.name.clone());
                Some(Friend {
                    key: f.user,
                    kind: f.kind,
                    name: name.to_owned().into(),
                    username: user.username.clone().into(),
                    avatar: images::avatar(instance, user, side),
                    presence: presence(Some(f.status)),
                    detail: [place, what].into_iter().flatten().collect::<Vec<_>>().join(" · ").into(),
                })
            };
            s.friends(list, None).iter().filter_map(one).collect()
        })
    }

    /// Sends the request typed in the page that adds friends.
    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let Some(instance) = self.account.filter(|_| !name.is_empty() && !self.busy) else { return };
        (self.busy, self.answer) = (true, None);
        cx.notify();
        let core = cx.core().clone();
        cx.spawn_in(window, async move |this, cx| {
            let sent = core.request_friend(instance, name.clone()).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                this.answer = Some(match sent {
                    Ok(()) => {
                        this.name.update(cx, |field, cx| field.set_value("", window, cx));
                        (true, social::sent(cx.lang(), name).into())
                    }
                    Err(e) => (false, errors::describe(&e, cx.lang())),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn add_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let servers = cx.core().read(|s| {
            let ready = s.instances.iter().filter(|i| i.ready);
            ready.map(|i| (i.id(), i.config.name.clone(), i.me.username.clone())).collect::<Vec<_>>()
        });
        if self.account.is_none_or(|a| !servers.iter().any(|(id, ..)| *id == a)) {
            self.account = servers.first().map(|(id, ..)| *id);
        }
        let several = servers.len() > 1;
        let chips = servers.into_iter().map(|(id, server, me)| {
            chip(
                ("account", usize::from(id.0)),
                format!("{server} · {me}"),
                self.account == Some(id),
                cx.listener(move |this, _: &bool, _, cx| {
                    (this.account, this.answer) = (Some(id), None);
                    cx.notify();
                }),
            )
        });
        let chips: Vec<_> = chips.collect();
        let ready = !self.busy && self.account.is_some() && !self.name.read(cx).value().trim().is_empty();
        let failed = self.answer.as_ref().is_some_and(|(sent, _)| !sent);
        let answer = self.answer.clone().map(|(sent, text)| {
            let ink = if sent { ColorRole::PRIMARY } else { ColorRole::ERROR };
            div().type_scale(Type::Small).text_color(color(ink)).child(text)
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(720.0))
            .p(px(m.padding * 1.5))
            .gap(px(m.padding))
            .child(div().type_scale(Type::Title).child(cx.t(social::ADD_FRIEND)))
            .child(
                div()
                    .type_scale(Type::Body)
                    .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                    .child(cx.t(social::ADD_TEXT)),
            )
            .when(several, |d| d.child(div().flex().flex_wrap().gap(px(m.gap)).children(chips)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(m.gap * 1.5))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(text_field("name", &self.name, cx.t(social::ADD_HINT), cx).error(failed)),
                    )
                    .child(
                        button("ask", cx.t(social::ADD_ACTION), Emphasis::Filled, cx)
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| this.ask(window, cx))),
                    ),
            )
            .children(answer)
            .into_any_element()
    }
}

fn row(friend: Friend, cx: &App) -> AnyElement {
    let m = *cx.ui().metrics();
    let person = friend.key;
    let accept = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        act(cx, |core| async move { core.add_friend(person).await });
    };
    let remove = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
        cx.stop_propagation();
        act(cx, |core| async move { core.remove_relationship(person).await });
    };
    let actions = match friend.kind {
        RelationshipKind::Incoming => vec![
            IconBtn::new("accept", Glyph::Check, cx.t(t::ACCEPT)).tone(Tone::Tonal).on_click(accept),
            IconBtn::new("refuse", Glyph::Close, cx.t(t::REFUSE)).tone(Tone::Danger).on_click(remove),
        ],
        RelationshipKind::Outgoing => {
            vec![IconBtn::new("cancel", Glyph::Close, cx.t(t::CANCEL_REQUEST)).on_click(remove)]
        }
        RelationshipKind::Blocked => vec![IconBtn::new("unblock", Glyph::Undo, cx.t(t::UNBLOCK)).on_click(remove)],
        _ => vec![
            IconBtn::new("message", Glyph::Direct, cx.t(t::MESSAGE)).on_click(move |_, _, cx| {
                cx.stop_propagation();
                menus::user::message(person, cx);
            }),
            IconBtn::new("more", Glyph::MoreVert, cx.t(t::MORE)).on_click(move |e, window, cx| {
                cx.stop_propagation();
                menus::user::open(person, person.id, e.position(), window, cx);
            }),
        ],
    };
    let can_write = friend.kind == RelationshipKind::Friend;
    let two_lines = m.list_row >= 32.0;
    div()
        .id(ElementId::Name(format!("friend-{}-{}", person.instance.0, person.id).into()))
        .role(Role::ListItem)
        .aria_label(friend.name.clone())
        .flex()
        .items_center()
        .w_full()
        .h(px(m.member_row + m.gap))
        .px(px(m.padding))
        .gap(px(m.gap * 1.5))
        .rounded(cx.ui().radius(12.0))
        .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
        .child(Avatar::new("avatar", friend.name.clone(), m.avatar_list).image(friend.avatar).presence(friend.presence))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_none()
                                .max_w(relative(0.6))
                                .truncate()
                                .type_scale(Type::Label)
                                .child(friend.name),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .type_scale(Type::Small)
                                .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                                // On one line, where they are says more than how they are called.
                                .child(if two_lines { friend.username } else { friend.detail.clone() }),
                        ),
                )
                .when(two_lines && !friend.detail.is_empty(), |d| {
                    d.child(
                        div()
                            .truncate()
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(friend.detail),
                    )
                }),
        )
        .children(actions)
        .when(can_write, |d| d.cursor_pointer().on_click(move |_, _, cx| menus::user::message(person, cx)))
        .on_mouse_down(MouseButton::Right, move |e, window, cx| {
            menus::user::open(person, person.id, e.position, window, cx);
        })
        .into_any_element()
}

impl Render for Friends {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let waiting = cx.core().read(|s| {
            s.friends(FriendList::Pending, None).iter().filter(|f| f.kind == RelationshipKind::Incoming).count()
        });
        let tabs: [(Page, Text); 4] = [
            (Page::List(FriendList::Online), t::ONLINE),
            (Page::List(FriendList::All), t::ALL),
            (Page::List(FriendList::Pending), t::PENDING),
            (Page::List(FriendList::Blocked), t::BLOCKED),
        ];
        let tabs = tabs.into_iter().enumerate().map(|(i, (page, label))| {
            let label = match page {
                Page::List(FriendList::Pending) if waiting > 0 => format!("{} ({waiting})", cx.t(label)).into(),
                _ => cx.t(label),
            };
            chip(
                ("filter", i),
                label,
                self.page == page,
                cx.listener(move |this, _: &bool, _, cx| {
                    this.page = page;
                    cx.notify();
                }),
            )
        });
        let tabs: Vec<_> = tabs.collect();
        let emphasis = if self.page == Page::Add { Emphasis::Tonal } else { Emphasis::Filled };
        let add = button("add", cx.t(social::ADD_FRIEND), emphasis, cx).on_click(cx.listener(|this, _, window, cx| {
            this.page = Page::Add;
            let name = this.name.clone();
            // It is not drawn yet.
            window.on_next_frame(move |window, cx| name.update(cx, |field, cx| field.focus(window, cx)));
            cx.notify();
        }));
        let bar = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(m.gap))
            .px(px(m.padding))
            .py(px(m.gap))
            .children(tabs)
            .child(add);
        let page = div().flex().flex_col().size_full().child(bar);
        let list = match self.page {
            Page::Add => return page.child(self.add_page(cx)),
            Page::List(list) => list,
        };
        let people = self.people(list, cx);
        let count = people.len();
        let searching = !self.query.read(cx).value().trim().is_empty();
        let content = if people.is_empty() {
            let (glyph, text) = match list {
                _ if searching => (Glyph::Search, t::NOBODY),
                FriendList::Online => (Glyph::Friends, social::NO_ONE_ONLINE),
                FriendList::All => (Glyph::Friends, social::NO_FRIEND),
                FriendList::Pending => (Glyph::CheckCircle, social::ALL_CAUGHT_UP),
                FriendList::Blocked => (Glyph::Shield, social::NO_BLOCKED),
                FriendList::Ignored => (Glyph::VisibilityOff, people::NOBODY_IGNORED),
            };
            let empty = EmptyState::new(glyph, cx.t(text));
            let empty =
                if list == FriendList::All && !searching { empty.detail(cx.t(t::NOBODY_DETAIL)) } else { empty };
            empty.into_any_element()
        } else {
            uniform_list("friends", count, move |range, _, cx| {
                people[range].iter().map(|f| div().px(px(m.gap)).child(row(f.clone(), cx))).collect::<Vec<_>>()
            })
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };
        let label = match list {
            FriendList::Online => t::ONLINE,
            FriendList::All => t::ALL,
            FriendList::Pending => t::PENDING,
            FriendList::Blocked => t::BLOCKED,
            FriendList::Ignored => people::IGNORED_SECTION,
        };
        page.child(div().flex_none().px(px(m.padding)).pb(px(m.gap)).child(SearchBox::new("query", &self.query)))
            .child(
                turbocord_ui::channels::section_title(social::count(cx.lang(), label, count), cx)
                    .flex_none()
                    .px(px(m.padding * 1.5)),
            )
            .child(div().flex_1().min_h_0().child(content))
    }
}
