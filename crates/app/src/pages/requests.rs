//! The conversations that strangers started: read them, then accept or delete them.

use crate::{
    bridge::follow,
    flair, format,
    i18n::{Translate, people as t},
    images, menus, popups,
    shared::{AppExt, act},
    shell::navigate::follow_click,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Key, Location};
use turbocord_model::ChannelKind;
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::{IconBtn, Tone, tag},
    controls::{Emphasis, button},
    flair::Decoration,
    icons::{Glyph, icon},
    media::Source,
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color, danger, tint},
};

/// Whether a conversation waits for our answer.
pub fn is_one(channel: Key, cx: &App) -> bool {
    cx.core().read(|s| s.instance(channel.instance).is_some_and(|i| i.is_request(channel.id)))
}

fn accept(channel: Key, cx: &mut App) {
    act(cx, |core| async move {
        core.accept_request(channel).await?;
        core.go(Location::Channel(channel));
        Ok(())
    });
}

fn refuse(channel: Key, cx: &mut App) {
    // Where the conversation was shown, there is nothing left to see.
    let here = cx.core().read(|s| s.tabs().active().location.channel() == Some(channel));
    act(cx, |core| async move {
        core.refuse_request(channel).await?;
        if here {
            core.go(Location::requests());
        }
        Ok(())
    });
}

pub struct Requests {
    scroll: UniformListScrollHandle,
    _follow: Subscription,
}

/// What a line says.
struct Request {
    key: Key,
    /// Whom it is about, when it is not a group.
    person: Option<Key>,
    name: SharedString,
    detail: SharedString,
    avatar: Option<Source>,
    decoration: Option<Decoration>,
    spam: bool,
}

impl Requests {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.has(Change::PrivateChannels) || batch.instances() {
                cx.notify();
            }
        });
        Self { scroll: UniformListScrollHandle::new(), _follow: follow }
    }
}

fn read(key: Key, cx: &App) -> Option<Request> {
    let lang = cx.lang();
    let side = cx.ui().metrics().avatar_list;
    cx.core().read(|s| {
        let instance = s.instance(key.instance)?;
        let channel = instance.channel(key.id)?;
        let person = instance.recipients(channel).next().filter(|_| channel.kind == ChannelKind::Dm);
        let last = channel.last_message_id.unwrap_or(channel.id);
        let when = format::message_time(lang, &format::local(last.timestamp_ms()), format::now().date());
        let place = (s.instances.len() > 1).then(|| instance.config.name.clone());
        let detail = [place, person.map(|p| p.username.clone()), Some(when)];
        Some(Request {
            key,
            person: person.map(|p| key.with(p.id)),
            name: s.channel_name(key).into(),
            detail: detail.into_iter().flatten().collect::<Vec<_>>().join(" · ").into(),
            avatar: images::conversation(instance, channel, side),
            decoration: person.and_then(|p| flair::decoration(s, instance, None, p, side, flair::Place::List)),
            spam: channel.is_spam,
        })
    })
}

fn row(request: Request, cx: &App) -> AnyElement {
    let m = *cx.ui().metrics();
    let (key, person) = (request.key, request.person);
    let (container, content) = danger();
    let spam = request.spam.then(|| tag(cx.t(t::SPAM), container, content));
    div()
        .id(ElementId::Name(format!("request-{}-{}", key.instance.0, key.id).into()))
        .role(Role::ListItem)
        .aria_label(request.name.clone())
        .debug_selector(move || format!("request-{}", key.id))
        .flex()
        .items_center()
        .w_full()
        .h(px(m.member_row + m.gap))
        .px(px(m.padding))
        .gap(px(m.gap * 1.5))
        .rounded(cx.ui().radius(12.0))
        .cursor_pointer()
        .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.08)))
        .child(
            Avatar::new("avatar", request.name.clone(), m.avatar_list)
                .image(request.avatar)
                .decoration(request.decoration),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().min_w_0().truncate().type_scale(Type::Label).child(request.name))
                        .children(spam),
                )
                .child(
                    div()
                        .truncate()
                        .type_scale(Type::Small)
                        .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                        .child(request.detail),
                ),
        )
        .child(IconBtn::new("accept", Glyph::Check, cx.t(t::ACCEPT)).tone(Tone::Tonal).on_click(move |_, _, cx| {
            cx.stop_propagation();
            accept(key, cx);
        }))
        .child(IconBtn::new("decline", Glyph::Delete, cx.t(t::DECLINE)).tone(Tone::Danger).on_click(move |_, _, cx| {
            cx.stop_propagation();
            refuse(key, cx);
        }))
        .on_click(move |e, _, cx| follow_click(Location::Channel(key), e, cx))
        .when_some(person, |d, person| {
            d.on_mouse_down(MouseButton::Right, move |e, window, cx| {
                menus::user::open(key, person.id, e.position, window, cx);
            })
        })
        .into_any_element()
}

impl Render for Requests {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let waiting: Vec<_> = cx.core().read(|s| s.message_requests(None).into_iter().map(|c| c.key).collect());
        let page = div().flex().flex_col().size_full();
        if waiting.is_empty() {
            return page
                .child(EmptyState::new(Glyph::Mail, cx.t(t::NO_REQUEST)).detail(cx.t(t::NO_REQUEST_DETAIL)));
        }
        let text = div()
            .flex_none()
            .max_w(px(720.0))
            .px(px(m.padding * 1.5))
            .py(px(m.padding))
            .type_scale(Type::Body)
            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
            .child(cx.t(t::REQUESTS_TEXT));
        let count = waiting.len();
        let list = uniform_list("requests", count, move |range, _, cx| {
            let lines = waiting[range].iter().filter_map(|key| read(*key, cx));
            lines.map(|request| div().px(px(m.gap)).child(row(request, cx))).collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
        .size_full();
        page.child(text).child(div().flex_1().min_h_0().child(list))
    }
}

/// Above the message field of such a conversation, which cannot be used until it is accepted.
pub fn bar(channel: Key, cx: &App) -> AnyElement {
    let m = *cx.ui().metrics();
    let (name, person) = cx.core().read(|s| {
        let person = s.channel(channel).and_then(|c| c.recipient_ids.first().copied());
        (s.channel_name(channel), person)
    });
    div()
        .debug_selector(|| "request-bar".into())
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap(px(m.gap))
        .mx(px(m.padding))
        .mb(px(m.gap))
        .px(px(m.padding))
        .py(px(m.gap))
        .rounded(cx.ui().radius(16.0))
        .bg(color(ColorRole::SURFACE_CONTAINER_HIGH))
        .type_scale(Type::Body)
        .child(icon(Glyph::Mail, px(m.icon)))
        .child(div().flex_1().min_w(px(160.0)).child(t::request_from(cx.lang(), name)))
        .children(person.map(|person| {
            button("profile", cx.t(crate::i18n::menus::PROFILE), Emphasis::Text, cx)
                .on_click(move |e, window, cx| popups::profile::open(channel, person, e.position(), window, cx))
        }))
        .child(
            button("decline", cx.t(t::DECLINE), Emphasis::Outlined, cx).on_click(move |_, _, cx| refuse(channel, cx)),
        )
        .child(button("accept", cx.t(t::ACCEPT), Emphasis::Filled, cx).on_click(move |_, _, cx| accept(channel, cx)))
        .into_any_element()
}
