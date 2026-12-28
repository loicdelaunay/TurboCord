use crate::{
    bridge::follow,
    dialogs::form::Form,
    i18n::{Translate, pages as t, shell},
    images, menus,
    people::{presence, status_text},
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Key, state::FriendList};
use turbocord_model::RelationshipKind;
use turbocord_ui::{
    UiExt,
    avatar::{Avatar, Presence},
    base::{IconBtn, Tone},
    controls::{Emphasis, button, chip},
    icons::Glyph,
    media::Source,
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

/// Friends of every account, with a filter.
pub struct Friends {
    list: FriendList,
    scroll: UniformListScrollHandle,
    _follow: Subscription,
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
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.has(Change::Relationships) || batch.has(Change::Presence) || batch.instances() {
                cx.notify();
            }
        });
        Self { list: FriendList::Online, scroll: UniformListScrollHandle::new(), _follow: follow }
    }

    fn people(&self, cx: &App) -> Vec<Friend> {
        let lang = cx.lang();
        let side = cx.ui().metrics().avatar_list;
        cx.core().read(|s| {
            let several = s.instances.len() > 1;
            let one = |f: &turbocord_core::state::Friend| {
                let instance = s.instance(f.user.instance)?;
                let user = s.user(f.user)?;
                let status = instance.presences.get(&f.user.id).and_then(status_text);
                let what = match f.kind {
                    RelationshipKind::Incoming => Some(t::RECEIVED.get(lang).to_owned()),
                    RelationshipKind::Outgoing => Some(t::SENT.get(lang).to_owned()),
                    _ => status.or_else(|| Some(shell::status(f.status, lang).to_owned())),
                };
                let place = several.then(|| instance.config.name.clone());
                Some(Friend {
                    key: f.user,
                    kind: f.kind,
                    name: instance.name_of(None, user).to_owned().into(),
                    username: user.username.clone().into(),
                    avatar: images::avatar(instance, user, side),
                    presence: presence(Some(f.status)),
                    detail: [place, what].into_iter().flatten().collect::<Vec<_>>().join(" · ").into(),
                })
            };
            s.friends(self.list, None).iter().filter_map(one).collect()
        })
    }
}

fn add(window: &mut Window, cx: &mut App) {
    // On the account of the place on screen, or the first one.
    let Some(instance) = cx.core().read(crate::shell::account) else { return };
    Form::new(cx.t(t::ADD_TITLE), cx.t(t::ADD_ACTION)).text(cx.t(t::ADD_TEXT)).field(cx.t(t::ADD_FIELD), "").open(
        window,
        cx,
        move |values, core| async move {
            core.request_friend(instance, values.into_iter().next().unwrap_or_default()).await
        },
    );
}

fn row(friend: Friend, cx: &App) -> AnyElement {
    let m = *cx.ui().metrics();
    let person = friend.key;
    let accept = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
        act(cx, |core| async move { core.add_friend(person).await });
    };
    let remove = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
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
            IconBtn::new("message", Glyph::Direct, cx.t(t::MESSAGE))
                .on_click(move |_, _, cx| menus::user::message(person, cx)),
            IconBtn::new("more", Glyph::MoreVert, cx.t(t::MORE)).on_click(move |e, window, cx| {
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
                    div().flex().gap(px(6.0)).child(div().truncate().type_scale(Type::Label).child(friend.name)).child(
                        div()
                            .truncate()
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(friend.username),
                    ),
                )
                .when(two_lines, |d| {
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
        let people = self.people(cx);
        let waiting = cx.core().read(|s| {
            s.friends(FriendList::Pending, None).iter().filter(|f| f.kind == RelationshipKind::Incoming).count()
        });
        let filters = [
            (FriendList::Online, t::ONLINE),
            (FriendList::All, t::ALL),
            (FriendList::Pending, t::PENDING),
            (FriendList::Blocked, t::BLOCKED),
        ];
        let filters = filters.into_iter().enumerate().map(|(i, (list, label))| {
            let label = match list {
                FriendList::Pending if waiting > 0 => format!("{} ({waiting})", cx.t(label)).into(),
                _ => cx.t(label),
            };
            chip(
                ("filter", i),
                label,
                self.list == list,
                cx.listener(move |this, _, _, cx| {
                    this.list = list;
                    cx.notify();
                }),
            )
        });
        let filters: Vec<_> = filters.collect();
        let count = people.len();
        let content = if people.is_empty() {
            EmptyState::new(Glyph::Friends, cx.t(t::NOBODY)).detail(cx.t(t::NOBODY_DETAIL)).into_any_element()
        } else {
            uniform_list("friends", count, move |range, _, cx| {
                people[range].iter().map(|f| div().px(px(m.gap)).child(row(f.clone(), cx))).collect::<Vec<_>>()
            })
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(px(m.gap))
                    .px(px(m.padding))
                    .py(px(m.gap))
                    .children(filters)
                    .child(div().flex_1())
                    .child(
                        button("add", cx.t(t::ADD_FRIEND), Emphasis::Filled, cx)
                            .on_click(|_, window, cx| add(window, cx)),
                    ),
            )
            .child(div().flex_1().min_h_0().child(content))
    }
}
