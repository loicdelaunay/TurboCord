//! What is planned in a guild, and who is interested.

use super::event;
use crate::{
    bridge::follow,
    format,
    i18n::{Translate, events as t, menus as mt},
    manage::widgets::person,
    menus,
    overlay::{self, Confirm},
    shared::{AppExt, act, copy},
};
use gpui_kit::{prelude::*, *};
use std::collections::HashSet;
use turbocord_core::{Change, Key, Snowflake, client::ScheduledEventEdit, clock};
use turbocord_model::{Permissions, ScheduledEvent, User};
use turbocord_ui::{
    UiExt,
    base::{IconBtn, tag},
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    media::Picture,
    overlay::{MenuEntry, dialog, dialog_body},
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color},
};

const ACTIVE: u8 = 2;

pub fn may_create(guild: Key, cx: &App) -> bool {
    crate::manage::guild::permissions(guild, cx).intersects(Permissions::CREATE_EVENTS | Permissions::MANAGE_EVENTS)
}

/// One's own, or any for who manages them.
fn may_edit(guild: Key, event: &ScheduledEvent, cx: &App) -> bool {
    let permissions = crate::manage::guild::permissions(guild, cx);
    let mine = cx.core().read(|s| s.instance(guild.instance).map(|i| i.me.id)) == event.creator_id;
    permissions.contains(Permissions::MANAGE_EVENTS) || mine && permissions.contains(Permissions::CREATE_EVENTS)
}

/// Those to come and under way, the first to start on top.
pub fn upcoming(guild: Key, cx: &App) -> Vec<ScheduledEvent> {
    let all = cx.core().read(|s| s.guild(guild).map(|g| g.info.guild_scheduled_events.clone()));
    let mut all = all.unwrap_or_default();
    all.retain(|e| e.status <= ACTIVE);
    all.sort_by(|a, b| (b.status, &a.scheduled_start_time).cmp(&(a.status, &b.scheduled_start_time)));
    all
}

pub fn open(guild: Key, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let follow = follow(cx, move |this: &mut Events, batch, cx| {
            if batch.has(Change::Guild(guild)) {
                // Whoever creates an event is interested in it.
                let count = upcoming(guild, cx).len();
                if std::mem::replace(&mut this.count, count) < count {
                    this.load(cx);
                }
                cx.notify();
            }
        });
        let this =
            Events { guild, count: upcoming(guild, cx).len(), followed: HashSet::new(), people: None, _follow: follow };
        this.load(cx);
        this
    });
    overlay::dialog(view, window, cx);
}

struct Events {
    guild: Key,
    /// How many there were at the last change.
    count: usize,
    /// Those we said we are interested in.
    followed: HashSet<Snowflake>,
    /// Who is interested in an event, once asked.
    people: Option<(Snowflake, Vec<User>)>,
    _follow: Subscription,
}

impl Events {
    fn load(&self, cx: &mut Context<Self>) {
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn(async move |this, cx| {
            let Ok(followed) = core.followed_scheduled_events(guild).await else { return };
            let _ = this.update(cx, |this, cx| {
                this.followed = followed.into_iter().collect();
                cx.notify();
            });
        })
        .detach();
    }

    fn interest(&mut self, event: Snowflake, cx: &mut Context<Self>) {
        let interested = !self.followed.remove(&event);
        if interested {
            self.followed.insert(event);
        }
        let guild = self.guild;
        act(cx, |core| async move { core.follow_scheduled_event(guild, event, interested).await });
        cx.notify();
    }

    fn show_people(&mut self, event: Snowflake, cx: &mut Context<Self>) {
        if self.people.take_if(|(shown, _)| *shown == event).is_some() {
            return cx.notify();
        }
        let (core, guild) = (cx.core().clone(), self.guild);
        cx.spawn(async move |this, cx| {
            let Ok(people) = core.scheduled_event_users(guild, event, None).await else { return };
            let _ = this.update(cx, |this, cx| {
                this.people = Some((event, people));
                cx.notify();
            });
        })
        .detach();
    }

    fn card(&self, event: &ScheduledEvent, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let (guild, id) = (self.guild, event.id);
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let active = event.status == ACTIVE;
        let time = |text: &Option<String>| text.as_deref().and_then(clock::parse_iso).map(format::local);
        let start = time(&Some(event.scheduled_start_time.clone()));
        let end = time(&event.scheduled_end_time);
        let when = match (&start, &end) {
            (Some(start), Some(end)) if start.date() == end.date() => {
                format!("{} – {}", format::full(lang, start), format::clock(lang, end))
            }
            (Some(start), Some(end)) => format!("{} – {}", format::full(lang, start), format::full(lang, end)),
            (Some(start), None) => format::full(lang, start),
            _ => String::new(),
        };
        let place = match event.channel_id {
            Some(channel) => format!("#{}", cx.core().read(|s| s.channel_name(guild.with(channel)))),
            None => {
                let place = event.entity_metadata.as_ref().and_then(|m| m["location"].as_str());
                place.unwrap_or_default().to_owned()
            }
        };
        let (cover, creator) = cx.core().read(|s| {
            let cover = s.instance(guild.instance).and_then(|i| i.config.endpoints.cdn().event_image(event, 1024));
            let creator = event.creator.clone().or_else(|| s.user(guild.with(event.creator_id?)).cloned());
            (cover, creator.map(|u| s.display_name(guild, &u).to_owned()))
        });
        let interested = self.followed.contains(&id);
        let label = if interested { t::INTERESTED } else { t::NOT_INTERESTED };
        let emphasis = if interested { Emphasis::Filled } else { Emphasis::Tonal };
        let toggle = button(("interest", id.0), cx.t(label), emphasis, cx)
            .on_click(cx.listener(move |this, _, _, cx| this.interest(id, cx)));
        let menu_event = event.clone();
        let line = |glyph, text: String| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(icon(glyph, px(m.icon_small)))
                .child(div().flex_1().min_w_0().child(text))
        };
        let people = self.people.as_ref().filter(|(shown, _)| *shown == id).map(|(_, people)| {
            div().flex().flex_col().gap(px(6.0)).max_h(px(200.0)).id("people").overflow_y_scroll().children(
                people
                    .iter()
                    .map(|u| person(guild.instance, None, u, u.display_name().to_owned(), None, None, cx))
                    .collect::<Vec<_>>(),
            )
        });
        let radius = cx.ui().radius(16.0);
        div()
            .id(("event", id.0))
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .rounded(radius)
            .overflow_hidden()
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .children(cover.map(|url| Picture::new(("cover", id.0), url, size(px(512.0), px(150.0))).heading(radius)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(m.gap))
                    .p(px(m.padding))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(m.gap))
                            .child(icon(Glyph::Event, px(m.icon_small)).text_color(color(ColorRole::PRIMARY)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .type_scale(Type::Label)
                                    .text_color(color(ColorRole::PRIMARY))
                                    .child(when),
                            )
                            .when(active, |d| {
                                d.child(tag(cx.t(t::HAPPENING), ColorRole::SUCCESS, ColorRole::ON_SUCCESS))
                            }),
                    )
                    .child(div().type_scale(Type::Title).child(event.name.clone()))
                    .children(
                        event.description.clone().filter(|d| !d.is_empty()).map(|d| div().text_color(muted).child(d)),
                    )
                    .when(!place.is_empty(), |d| d.child(line(Glyph::Place, place)))
                    .children(
                        creator.map(|name| {
                            div().type_scale(Type::Small).text_color(muted).child(t::created_by(lang, name))
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(m.gap))
                            .child(
                                div()
                                    .id("count")
                                    .role(Role::Button)
                                    .aria_label(cx.t(t::WHO))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.underline())
                                    .child(icon(Glyph::Members, px(m.icon_small)))
                                    .child(t::interested(lang, event.user_count))
                                    .on_click(cx.listener(move |this, _, _, cx| this.show_people(id, cx))),
                            )
                            .child(div().flex_1())
                            .child(toggle)
                            .child(IconBtn::new("more", Glyph::MoreVert, cx.t(mt::MORE)).on_click(
                                move |e, window, cx| menu(guild, menu_event.clone(), e.position(), window, cx),
                            )),
                    )
                    .children(people),
            )
            .into_any_element()
    }
}

/// Starts, ends or cancels an event.
fn set_status(guild: Key, event: Snowflake, status: u8, cx: &mut App) {
    let edit = ScheduledEventEdit { status: Some(status), ..Default::default() };
    act(cx, |core| async move { core.edit_scheduled_event(guild, event, edit).await });
}

fn menu(guild: Key, event: ScheduledEvent, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| {
        let id = event.id;
        let mut entries = Vec::new();
        if may_edit(guild, &event, cx) {
            let (status, label) = if event.status == ACTIVE { (3, t::END) } else { (ACTIVE, t::START) };
            entries.push(MenuEntry::new(cx.t(label), move |_, cx| set_status(guild, id, status, cx)).icon(Glyph::Play));
            let edited = event.clone();
            entries.push(
                MenuEntry::new(cx.t(t::EDIT), move |window, cx| event::open(guild, Some(edited.clone()), window, cx))
                    .icon(Glyph::Edit),
            );
            if event.status != ACTIVE {
                let title = crate::i18n::dialogs::delete_title(cx.lang(), &event.name);
                entries.push(
                    MenuEntry::new(cx.t(t::CANCEL), move |window, cx| {
                        let question = Confirm {
                            title: title.clone().into(),
                            text: cx.t(t::CANCEL_TEXT),
                            action: cx.t(t::CANCEL),
                            danger: true,
                        };
                        overlay::confirm(question, window, cx, move |_, cx| set_status(guild, id, 4, cx));
                    })
                    .icon(Glyph::Close)
                    .danger(),
                );
            }
        }
        let details = {
            let when = clock::parse_iso(&event.scheduled_start_time).map(|t| format!("<t:{}:F>", t / 1000));
            [Some(event.name.clone()), when, event.description.clone()].into_iter().flatten().collect::<Vec<_>>()
        };
        entries
            .push(MenuEntry::new(cx.t(t::COPY_DETAILS), move |_, cx| copy(details.join("\n"), cx)).icon(Glyph::Copy));
        entries.extend(menus::copy_event_id(id, cx));
        entries
    });
}

impl Render for Events {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let guild = self.guild;
        let events = upcoming(guild, cx);
        let title = if events.is_empty() { cx.t(t::EVENTS) } else { t::count(cx.lang(), events.len() as u64).into() };
        let cards: Vec<_> = events.iter().map(|e| self.card(e, cx)).collect();
        let empty = events.is_empty().then(|| EmptyState::new(Glyph::Event, cx.t(t::NONE)).detail(cx.t(t::NONE_D)));
        let create = may_create(guild, cx).then(|| {
            button("create", cx.t(t::CREATE), Emphasis::Filled, cx)
                .on_click(move |_, window, cx| event::open(guild, None, window, cx))
        });
        let body = dialog_body().gap(px(m.padding)).children(cards).children(empty);
        let dialog = dialog("events", title, |window, cx| _ = overlay::close(window, cx)).width(560.0).content(body);
        let dialog = dialog.action(
            button("close", cx.t(crate::i18n::manage::DONE), Emphasis::Text, cx)
                .on_click(|_, window, cx| _ = overlay::close(window, cx)),
        );
        match create {
            Some(create) => dialog.action(create),
            None => dialog,
        }
    }
}
