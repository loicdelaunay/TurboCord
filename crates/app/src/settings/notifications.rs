//! What makes noise: everything at once, by account, by server.

use crate::{
    background::notify,
    bridge::follow,
    dialogs,
    i18n::{Text, Translate, background, preferences as t},
    images,
    shared::AppExt,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use turbocord_core::{Change, Key, Settings};
use turbocord_model::NotificationLevel;
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    controls::{Emphasis, SearchBox, button, switch},
    media::Source,
    page::{SettingRow, setting_group},
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct Notifications {
    query: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

pub fn level_name(level: NotificationLevel) -> Text {
    match level {
        NotificationLevel::Mentions => t::MENTIONS,
        NotificationLevel::Nothing => t::NOTHING,
        _ => t::ALL,
    }
}

impl Notifications {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = cx.t(t::SEARCH_GUILD);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let subscriptions = [
            follow(cx, |_, batch, cx| {
                // The level of a guild is announced with its badge.
                if batch.has(Change::Settings) || batch.any(|c| matches!(c, Change::Unread(_) | Change::Guilds)) {
                    cx.notify();
                }
            }),
            cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify()),
        ];
        Self { query, _subscriptions: subscriptions }
    }

    fn guild(guild: Guild, cx: &App) -> AnyElement {
        let m = *cx.ui().metrics();
        let key = guild.key;
        let mut detail = cx.t(level_name(guild.level)).to_string();
        if guild.muted {
            detail = format!("{detail} · {}", cx.t(t::MUTED));
        }
        div()
            .id(ElementId::Name(format!("guild-{}-{}", key.instance.0, key.id).into()))
            .flex()
            .items_center()
            .gap(px(m.gap * 1.25))
            .py(px(m.gap * 0.75))
            .child(Avatar::new("icon", guild.name.clone(), m.avatar_list).image(guild.icon))
            .child(div().flex_1().min_w_0().child(div().truncate().type_scale(Type::Label).child(guild.name)).child(
                div().truncate().type_scale(Type::Small).text_color(color(ColorRole::ON_SURFACE_VARIANT)).child(detail),
            ))
            .child(
                button("edit", cx.t(t::EDIT), Emphasis::Tonal, cx)
                    .on_click(move |_, window, cx| dialogs::notifications::guild(key, window, cx)),
            )
            .into_any_element()
    }
}

struct Guild {
    key: Key,
    name: SharedString,
    icon: Option<Source>,
    level: NotificationLevel,
    muted: bool,
}

impl Render for Notifications {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wanted = self.query.read(cx).value().trim().to_lowercase();
        let (settings, accounts, sections) = cx.core().read(|s| {
            let accounts: Vec<_> =
                s.instances.iter().map(|i| (i.id(), i.config.name.clone(), i.me.username.clone())).collect();
            let sections = s.instances.iter().map(|instance| {
                let guild = |g: &turbocord_core::state::GuildState| Guild {
                    key: instance.key(g.info.id),
                    name: g.info.name.clone().into(),
                    icon: images::guild_icon(instance, &g.info, 32.0),
                    level: instance.guild_level(g.info.id),
                    muted: instance.is_guild_muted(g.info.id),
                };
                let mut guilds: Vec<_> = instance
                    .guilds
                    .values()
                    .filter(|g| g.info.name.to_lowercase().contains(&wanted))
                    .map(guild)
                    .collect();
                guilds.sort_by_key(|g| g.name.to_lowercase());
                (instance.config.name.clone(), guilds)
            });
            let sections: Vec<_> = sections.collect();
            (s.settings.notifications.clone(), accounts, sections)
        });
        let toggle = |id: &'static str,
                      title: Text,
                      detail: Option<Text>,
                      on: bool,
                      change: fn(&mut Settings, bool),
                      cx: &App| {
            let control = switch(id, cx.t(title), on, move |on, _, cx| {
                let on = *on;
                cx.core().update_settings(|s| change(s, on));
            });
            let row = SettingRow::new(cx.t(title)).control(control.disabled(id != "enabled" && !settings.enabled));
            match detail {
                Some(detail) => row.detail(cx.t(detail)),
                None => row,
            }
            .into_any_element()
        };
        let general = [
            toggle(
                "enabled",
                t::ENABLED,
                Some(t::ENABLED_DETAIL),
                settings.enabled,
                |s, on| s.notifications.enabled = on,
                cx,
            ),
            toggle("sound", t::SOUND, None, settings.sound, |s, on| s.notifications.sound = on, cx),
            toggle(
                "content",
                t::CONTENT,
                Some(t::CONTENT_DETAIL),
                settings.show_content,
                |s, on| s.notifications.show_content = on,
                cx,
            ),
            toggle("badge", t::BADGE, None, settings.badge, |s, on| s.notifications.badge = on, cx),
        ];
        let test = button("test", cx.t(background::TRY), Emphasis::Tonal, cx).on_click(|_, _, cx| notify::test(cx));
        let several = accounts.len() > 1;
        let accounts = accounts.into_iter().map(|(id, name, me)| {
            let on = !settings.muted_instances.contains(&id);
            let label = SharedString::from(name);
            SettingRow::new(label.clone())
                .detail(me)
                .control(switch(("account", usize::from(id.0)), label, on, move |on, _, cx| {
                    let on = *on;
                    cx.core().update_settings(|s| {
                        let muted = &mut s.notifications.muted_instances;
                        if on { _ = muted.remove(&id) } else { _ = muted.insert(id) }
                    });
                }))
                .into_any_element()
        });
        let accounts: Vec<_> = accounts.collect();
        let accounts = several.then(|| setting_group(Some(cx.t(t::ACCOUNTS)), accounts, cx));
        let guilds = sections.into_iter().filter(|(_, guilds)| !guilds.is_empty()).map(|(server, guilds)| {
            let title = if several { format!("{} — {server}", cx.t(t::SERVERS)).into() } else { cx.t(t::SERVERS) };
            setting_group(Some(title), guilds.into_iter().map(|g| Self::guild(g, cx)), cx)
        });
        let guilds: Vec<_> = guilds.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(cx.ui().metrics().padding))
            .child(setting_group(Some(cx.t(t::GENERAL)), general, cx))
            .child(div().flex().child(test))
            .children(accounts)
            .child(SearchBox::new("query", &self.query))
            .children(guilds)
    }
}
