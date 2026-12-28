//! What a server or a channel notifies of.

use crate::{
    bridge::follow,
    format,
    i18n::{Text, Translate, preferences as t},
    menus, overlay,
    settings::level_name,
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::MaterialRadio;
use turbocord_core::{
    Change, Key, Snowflake,
    client::{ChannelNotificationEdit, NotificationEdit},
};
use turbocord_model::NotificationLevel;
use turbocord_ui::{
    UiExt,
    base::IconBtn,
    controls::{Emphasis, button, switch},
    icons::{Glyph, icon},
    overlay::{dialog, dialog_body},
    theme::{ColorRole, Type, TypeExt, color},
};

pub fn guild(key: Key, window: &mut Window, cx: &mut App) {
    open(key, true, window, cx);
}

pub fn channel(key: Key, window: &mut Window, cx: &mut App) {
    open(key, false, window, cx);
}

fn open(target: Key, guild: bool, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Notifications {
        target,
        guild,
        // Whatever the change, it comes with the badges.
        _follow: follow(cx, |_, batch, cx| {
            if batch.any(|c| matches!(c, Change::Unread(_) | Change::Channels(_) | Change::Guilds | Change::Guild(_))) {
                cx.notify();
            }
        }),
    });
    overlay::dialog(view, window, cx);
}

struct Notifications {
    target: Key,
    guild: bool,
    _follow: Subscription,
}

/// A channel with settings of its own.
struct Override {
    key: Key,
    name: String,
    level: NotificationLevel,
    muted: bool,
}

struct Shown {
    name: String,
    muted: bool,
    until: Option<u64>,
    level: NotificationLevel,
    /// Of the guild, for a channel that follows it.
    general: NotificationLevel,
    no_everyone: bool,
    no_roles: bool,
    overrides: Vec<Override>,
}

fn edit_guild(guild: Key, edit: NotificationEdit, cx: &mut App) {
    act(cx, |core| async move { core.edit_notifications(guild.instance, Some(guild.id), edit).await });
}

fn small(text: SharedString) -> Div {
    div().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(text)
}

fn line(title: SharedString, detail: Option<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(div().min_w_0().child(title).children(detail.map(small)))
        .child(div().flex_none().child(control))
}

impl Notifications {
    fn shown(&self, cx: &App) -> Option<Shown> {
        let target = self.target;
        cx.core().read(|s| {
            let instance = s.instance(target.instance)?;
            let guild = if self.guild { Some(target.id) } else { s.guild_of(target).map(|g| g.id) };
            let settings = instance.guild_settings(guild);
            let general = guild.map_or(NotificationLevel::All, |g| instance.guild_level(g));
            let named = |id: Snowflake| {
                instance.channel(id)?;
                Some(s.channel_name(target.with(id)))
            };
            let overrides = settings.into_iter().flat_map(|s| &s.channel_overrides);
            let overrides = overrides.filter(|o| o.muted || o.message_notifications != NotificationLevel::Inherit);
            let mut overrides: Vec<_> = overrides
                .filter_map(|o| {
                    Some(Override {
                        key: target.with(o.channel_id),
                        name: named(o.channel_id)?,
                        level: o.message_notifications,
                        muted: o.muted,
                    })
                })
                .collect();
            overrides.sort_by_key(|o| o.name.to_lowercase());
            let own = overrides.iter().find(|o| o.key == target);
            Some(Shown {
                name: if self.guild { s.guild(target)?.info.name.clone() } else { s.channel_name(target) },
                muted: if self.guild { settings.is_some_and(|s| s.muted) } else { own.is_some_and(|o| o.muted) },
                until: s.muted_until(target),
                level: if self.guild { general } else { instance.own_level(target.id) },
                general,
                no_everyone: settings.is_some_and(|s| s.suppress_everyone),
                no_roles: settings.is_some_and(|s| s.suppress_roles),
                overrides,
            })
        })
    }

    fn set_level(&self, level: NotificationLevel, cx: &mut App) {
        let target = self.target;
        if self.guild {
            edit_guild(target, NotificationEdit { message_notifications: Some(level), ..Default::default() }, cx);
        } else {
            let edit = ChannelNotificationEdit { message_notifications: Some(level), ..Default::default() };
            act(cx, |core| async move { core.edit_channel_notifications(target, edit).await });
        }
    }

    fn levels(&self, shown: &Shown, cx: &Context<Self>) -> Vec<AnyElement> {
        use NotificationLevel::{All, Inherit, Mentions, Nothing};
        let choices = if self.guild { &[All, Mentions, Nothing][..] } else { &[Inherit, All, Mentions, Nothing] };
        let radio = |(i, level): (usize, &NotificationLevel)| {
            let level = *level;
            let label: SharedString = match level {
                Inherit => t::server_default(cx.lang(), cx.t(level_name(shown.general)).to_lowercase()).into(),
                level => cx.t(level_name(level)),
            };
            let this = cx.weak_entity();
            MaterialRadio::new(("level", i), label)
                .visible_label(true)
                .selected(shown.level == level)
                .on_change(move |_, _, cx| _ = this.update(cx, |this, cx| this.set_level(level, cx)))
                .into_any_element()
        };
        choices.iter().enumerate().map(radio).collect()
    }
}

impl Render for Notifications {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |window: &mut Window, cx: &mut App| _ = overlay::close(window, cx);
        let Some(shown) = self.shown(cx) else { return dialog("notifications", "", close) };
        let lang = cx.lang();
        let target = self.target;
        let title = if self.guild { t::guild_title(lang, &shown.name) } else { t::channel_title(lang, &shown.name) };
        let muting = if self.guild { t::MUTE_GUILD } else { t::MUTE_CHANNEL };
        let detail = match (shown.muted, shown.until) {
            (true, Some(until)) => Some(t::muted_until(lang, format::full(lang, &format::local(until))).into()),
            (true, None) => Some(cx.t(t::MUTED_ALWAYS)),
            _ if self.guild => Some(cx.t(t::MUTE_GUILD_DETAIL)),
            _ => None,
        };
        // For how long is asked right after.
        let mute = button(
            "mute",
            cx.t(if shown.muted { crate::i18n::menus::UNMUTE } else { crate::i18n::menus::MUTE }),
            Emphasis::Tonal,
            cx,
        )
        .on_click(move |e, window, cx| {
            if shown.muted {
                act(cx, |core| async move { core.unmute(target).await });
            } else {
                menus::notifications::durations(target, e.position(), window, cx);
            }
        });
        let suppress = |id: &'static str, label: Text, on: bool, change: fn(bool) -> NotificationEdit| {
            let control = switch(id, cx.t(label), on, move |on, _, cx| edit_guild(target, change(*on), cx));
            line(cx.t(label), None, control)
        };
        let guild_only = self.guild.then(|| {
            let overrides = shown.overrides.iter().enumerate().map(|(i, o)| {
                let key = o.key;
                let mut what = match o.level {
                    NotificationLevel::Inherit => Vec::new(),
                    level => vec![cx.t(level_name(level)).to_string()],
                };
                what.extend(o.muted.then(|| cx.t(t::MUTED).to_string()));
                div()
                    .id(("override", i))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(icon(Glyph::Text, px(16.0)))
                    .child(div().flex_1().min_w_0().truncate().child(o.name.clone()))
                    .child(small(what.join(" · ").into()))
                    .child(IconBtn::new("reset", Glyph::Close, cx.t(t::RESET)).size(26.0).icon_size(16.0).on_click(
                        move |_, _, cx| {
                            let edit = ChannelNotificationEdit {
                                muted: Some(false),
                                mute_config: Some(None),
                                message_notifications: Some(NotificationLevel::Inherit),
                            };
                            act(cx, |core| async move { core.edit_channel_notifications(key, edit).await });
                        },
                    ))
            });
            let overrides: Vec<_> = overrides.collect();
            let none = overrides.is_empty().then(|| small(cx.t(t::NO_OVERRIDE)));
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(suppress("everyone", t::NO_EVERYONE, shown.no_everyone, |on| NotificationEdit {
                    suppress_everyone: Some(on),
                    ..Default::default()
                }))
                .child(suppress("roles", t::NO_ROLES, shown.no_roles, |on| NotificationEdit {
                    suppress_roles: Some(on),
                    ..Default::default()
                }))
                .child(div().pt(px(6.0)).type_scale(Type::Label).child(cx.t(t::OVERRIDES)))
                .children(none)
                .children(overrides)
        });
        let levels = self.levels(&shown, cx);
        dialog("notifications", title, close).width(480.0).close_button(cx.t(crate::i18n::media::CLOSE)).content(
            dialog_body()
                .pb(px(20.0))
                .gap(px(cx.ui().metrics().padding))
                .child(line(cx.t(muting), detail, mute))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().pb(px(4.0)).type_scale(Type::Label).child(cx.t(t::WHAT)))
                        .children(levels),
                )
                .children(guild_only),
        )
    }
}
