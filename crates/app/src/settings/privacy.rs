//! Who may write to us and ask to be our friend, and who is blocked.

use super::{account::on_discord, whose};
use crate::{
    bridge::follow,
    i18n::{Text, Translate, account as t, menus as mt, people},
    manage::{
        choose::{Choice, Look, row},
        widgets::{hint, person},
    },
    overlay::{self, Confirm},
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, InstanceId, Key, client::SettingsEdit, state::FriendList};
use turbocord_model::FriendSources;
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button, switch},
    page::{SettingRow, setting_group},
    theme::{Type, TypeExt},
};

pub struct Privacy {
    account: Option<InstanceId>,
    _follow: Subscription,
}

/// Refuses the private messages of the members of a guild, or accepts them.
pub fn restrict(guild: Key, restricted: bool, cx: &mut App) {
    let known = cx.core().read(|s| s.instance(guild.instance).map(|i| i.account.restricted_guilds.clone()));
    let mut guilds = known.unwrap_or_default();
    guilds.retain(|g| *g != guild.id);
    if restricted {
        guilds.push(guild.id);
    }
    edit(guild.instance, SettingsEdit { restricted_guilds: Some(guilds), ..Default::default() }, cx);
}

fn edit(account: InstanceId, edit: SettingsEdit, cx: &mut App) {
    act(cx, |core| async move { core.edit_privacy(account, edit).await });
}

impl Privacy {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |_, batch, cx| {
            if batch.instances() || batch.has(Change::Relationships) || batch.has(Change::Guilds) {
                cx.notify();
            }
        });
        Self { account: whose::account(cx), _follow: follow }
    }
}

/// For the guilds to come, and those where we are if wanted.
fn set_default(account: InstanceId, allowed: bool, window: &mut Window, cx: &mut App) {
    edit(account, SettingsEdit { default_guilds_restricted: Some(!allowed), ..Default::default() }, cx);
    let guilds: Vec<_> =
        cx.core().read(|s| s.instance(account).into_iter().flat_map(|i| i.guilds.keys().copied()).collect());
    if guilds.is_empty() {
        return;
    }
    let question = Confirm {
        title: cx.t(t::DM_EXISTING_TITLE),
        text: cx.t(t::DM_EXISTING_TEXT),
        action: cx.t(t::DM_EXISTING),
        danger: false,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        let guilds = if allowed { Vec::new() } else { guilds.clone() };
        edit(account, SettingsEdit { restricted_guilds: Some(guilds), ..Default::default() }, cx);
    });
}

impl Render for Privacy {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let picker = whose::picker(self.account, cx, |this: &mut Self, id, _, _| this.account = Some(id));
        let page = div().flex().flex_col().w_full().gap(px(m.padding * 1.25)).children(picker);
        let known = self.account.and_then(|id| {
            cx.core().read(|s| {
                let i = s.instance(id)?;
                let mut guilds: Vec<_> = i
                    .guilds
                    .values()
                    .map(|g| (i.key(g.info.id), g.info.name.clone(), crate::images::guild_icon(i, &g.info, 24.0)))
                    .collect();
                guilds.sort_by_cached_key(|g| g.1.to_lowercase());
                let listed = |list| {
                    let all = s.friends(list, Some(id)).into_iter();
                    all.filter_map(|f| Some((f.user, s.user(f.user)?.clone()))).collect::<Vec<_>>()
                };
                let (blocked, ignored) = (listed(FriendList::Blocked), listed(FriendList::Ignored));
                Some((id, i.account.clone(), guilds, blocked, ignored))
            })
        });
        let Some((account, settings, guilds, blocked, ignored)) = known else { return page.child(whose::none(cx)) };
        let allowed = !settings.default_guilds_restricted;
        let default = SettingRow::new(cx.t(t::DM_DEFAULT)).detail(cx.t(t::DM_DEFAULT_D)).control(switch(
            "default",
            cx.t(t::DM_DEFAULT),
            allowed,
            move |on, window, cx| set_default(account, *on, window, cx),
        ));
        let each = guilds.into_iter().map(|(key, name, icon)| {
            let on = !settings.restricted_guilds.contains(&key.id);
            let choice = Choice::new(key.id.0, name.clone(), Look::Person(icon));
            div()
                .flex()
                .items_center()
                .min_h(px(38.0))
                .child(row(&choice, m.list_row.min(44.0), cx).flex_1().w_auto())
                .child(switch(("guild", key.id.0), name, on, move |on: &bool, _, cx| restrict(key, !*on, cx)))
                .into_any_element()
        });
        let each: Vec<_> = each.collect();
        let sources = settings.friend_source_flags.unwrap_or_default();
        let source = |id: &'static str, label: Text, on: bool, set: fn(&mut FriendSources, bool)| {
            let toggle = switch(id, cx.t(label), on, move |on: &bool, _, cx| {
                let mut new = sources;
                set(&mut new, *on);
                edit(account, SettingsEdit { friend_source_flags: Some(new), ..Default::default() }, cx);
            });
            SettingRow::new(cx.t(label)).control(toggle).into_any_element()
        };
        let requests = [
            source("all", t::FROM_ALL, sources.all, |s, on| {
                // "Everyone" includes the others.
                *s = FriendSources { all: on, mutual_friends: true, mutual_guilds: true };
            }),
            source("friends", t::FROM_FRIENDS, sources.all || sources.mutual_friends, |s, on| {
                *s = FriendSources { all: false, mutual_friends: on, mutual_guilds: s.all || s.mutual_guilds };
            }),
            source("guilds", t::FROM_GUILDS, sources.all || sources.mutual_guilds, |s, on| {
                *s = FriendSources { all: false, mutual_guilds: on, mutual_friends: s.all || s.mutual_friends };
            }),
        ];
        let nobody = blocked.is_empty().then(|| hint(cx.t(t::NOBODY_BLOCKED)).py(px(m.gap)).into_any_element());
        let blocked = blocked.into_iter().map(|(key, user)| {
            let name = user.display_name().to_owned();
            let detail = Some(user.username.clone().into());
            div()
                .flex()
                .items_center()
                .py(px(m.gap * 0.75))
                .child(person(account, None, &user, name, None, detail, cx))
                .child(
                    button(("unblock", key.id.0), cx.t(mt::UNBLOCK), Emphasis::Outlined, cx)
                        .on_click(move |_, _, cx| act(cx, |core| async move { core.remove_relationship(key).await })),
                )
                .into_any_element()
        });
        let blocked: Vec<_> = blocked.chain(nobody).collect();
        let nobody = ignored.is_empty().then(|| hint(cx.t(people::NOBODY_IGNORED)).py(px(m.gap)).into_any_element());
        let ignored = ignored.into_iter().map(|(key, user)| {
            let (name, detail) = (user.display_name().to_owned(), Some(user.username.clone().into()));
            div()
                .flex()
                .items_center()
                .py(px(m.gap * 0.75))
                .child(person(account, None, &user, name, None, detail, cx))
                .child(
                    button(("unignore", key.id.0), cx.t(people::STOP_IGNORING), Emphasis::Outlined, cx)
                        .on_click(move |_, _, cx| crate::menus::ignoring::stop(key, cx)),
                )
                .into_any_element()
        });
        let ignored: Vec<_> = ignored.chain(nobody).collect();
        let official = whose::is_official(account, cx).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(m.padding))
                .child(hint(cx.t(t::MORE_OFFICIAL)).flex_1().min_w_0())
                .child(on_discord("discord", cx))
        });
        page.child(setting_group(Some(cx.t(t::DM_SECTION)), [default.into_any_element()], cx))
            .when(!each.is_empty(), |d| d.child(setting_group(Some(cx.t(t::DM_GUILDS)), each, cx)))
            .child(setting_group(Some(cx.t(t::REQUESTS_SECTION)), requests, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(m.gap))
                    .child(setting_group(Some(cx.t(t::BLOCKED_SECTION)), blocked, cx))
                    .child(hint(cx.t(t::BLOCKED_D)).type_scale(Type::Small)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(m.gap))
                    .child(setting_group(Some(cx.t(people::IGNORED_SECTION)), ignored, cx))
                    .child(hint(cx.t(people::IGNORED_D)).type_scale(Type::Small)),
            )
            .children(official)
    }
}
