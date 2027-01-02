//! What is linked to a guild: its applications, accounts of Twitch and YouTube, channels followed.

use super::{Page, commands::Commands, permissions};
use crate::{
    bridge::follow,
    format,
    i18n::{Text, Translate, admin as t},
    manage::{
        draft,
        picks::{back, title},
        widgets::{Loaded, hint},
    },
    overlay::{self, Confirm},
    shared::{AppExt, act_then},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Change, Key, clock};
use turbocord_model::{Integration, Permissions, Webhook};
use turbocord_ui::{
    UiExt,
    avatar::Avatar,
    base::{IconBtn, Tone, tag},
    controls::{Emphasis, button},
    icons::{Glyph, icon},
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color},
};

/// A webhook that receives the announcements of another channel.
const FOLLOWER: u8 = 2;

pub struct Integrations {
    guild: Key,
    found: Loaded<Vec<Integration>>,
    /// The channels followed, for those who manage webhooks.
    followed: Vec<Webhook>,
    commands: Option<Entity<Commands>>,
    _follow: Subscription,
}

impl Integrations {
    pub fn new(guild: Key, cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, move |this, batch, cx| {
            if batch.has(Change::Integrations(guild)) {
                this.load(cx);
            }
        });
        let this = Self { guild, found: Loaded::Waiting, followed: Vec::new(), commands: None, _follow: follow };
        this.load(cx);
        this
    }

    fn manages_webhooks(&self, cx: &App) -> bool {
        permissions(self.guild, cx).contains(Permissions::MANAGE_WEBHOOKS)
    }

    fn load(&self, cx: &mut Context<Self>) {
        let (core, guild, webhooks) = (cx.core().clone(), self.guild, self.manages_webhooks(cx));
        cx.spawn(async move |this, cx| {
            let result = core.integrations(guild).await;
            let _ = this.update(cx, |this, cx| {
                this.found = Loaded::from(result, cx);
                cx.notify();
            });
            if webhooks && let Ok(mut hooks) = core.guild_webhooks(guild).await {
                hooks.retain(|h| h.kind == FOLLOWER);
                let _ = this.update(cx, |this, cx| {
                    this.followed = hooks;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn remove(&mut self, integration: &Integration, window: &mut Window, cx: &mut Context<Self>) {
        let application = integration.application.is_some();
        let question = Confirm {
            title: t::remove_title(cx.lang(), &integration.name).into(),
            text: cx.t(if application { t::REMOVE_APP_TEXT } else { t::REMOVE_ACCOUNT_TEXT }),
            action: cx.t(t::REMOVE),
            danger: true,
        };
        let (guild, id, this) = (self.guild, integration.id.clone(), cx.weak_entity());
        overlay::confirm(question, window, cx, move |_, cx| {
            let (this, gone, sent) = (this.clone(), id.clone(), id.clone());
            act_then(
                cx,
                |core| async move { core.delete_integration(guild, sent).await },
                move |(), cx| {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(found) = this.found.ready_mut() {
                            found.retain(|i| i.id != gone);
                        }
                        cx.notify();
                    });
                },
            );
        });
    }

    fn stop_following(&mut self, hook: &Webhook, window: &mut Window, cx: &mut Context<Self>) {
        let name = hook.name.clone().unwrap_or_default();
        let question = Confirm {
            title: t::remove_title(cx.lang(), name).into(),
            text: cx.t(t::REMOVE_FOLLOW_TEXT),
            action: cx.t(t::REMOVE),
            danger: true,
        };
        let (key, this) = (self.guild.with(hook.id), cx.weak_entity());
        overlay::confirm(question, window, cx, move |_, cx| {
            let this = this.clone();
            act_then(
                cx,
                |core| async move { core.delete_webhook(key).await },
                move |(), cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.followed.retain(|h| h.id != key.id);
                        cx.notify();
                    });
                },
            );
        });
    }

    fn open_commands(&mut self, integration: &Integration, cx: &mut Context<Self>) {
        let Some(application) = &integration.application else { return };
        let (guild, id, name) = (self.guild, application.id, integration.name.clone());
        self.commands = Some(cx.new(|cx| Commands::new(guild, id, name, cx)));
        cx.notify();
    }

    /// Whether an application was given a right, such as `bot`.
    fn may(integration: &Integration, scope: &str) -> bool {
        integration.scopes.iter().any(|s| s == scope)
    }

    fn row(&self, index: usize, integration: &Integration, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let side = m.avatar_list.max(36.0);
        let application = integration.application.as_ref();
        let picture = application.and_then(|a| {
            let size = (side * 2.0) as u32;
            cx.core().read(|s| {
                let cdn = s.instance(self.guild.instance)?.config.endpoints.cdn();
                match (&a.icon, &a.bot) {
                    (Some(hash), _) => Some(cdn.application_icon(a.id, hash, size)),
                    (None, Some(bot)) => Some(cdn.avatar(bot, size, false)),
                    _ => None,
                }
            })
        });
        let face = match application {
            Some(_) => Avatar::new("picture", integration.name.clone(), side).image(picture).into_any_element(),
            None => {
                let glyph = if integration.kind == "guild_subscription" { Glyph::StarFill } else { Glyph::Video };
                div().flex().flex_none().justify_center().w(px(side)).child(icon(glyph, px(m.icon))).into_any_element()
            }
        };
        let adder = integration.user.as_ref().map(|u| {
            let name = cx.core().read(|s| s.display_name(self.guild, u).to_owned());
            t::added_by(lang, name)
        });
        let account = Some(integration.account.name.clone())
            .filter(|n| application.is_none() && !n.is_empty() && *n != integration.name);
        let count = integration.subscriber_count.map(|n| t::subscribers(lang, crate::i18n::grouped(lang, n)));
        let role =
            integration.role_id.and_then(|id| cx.core().read(|s| Some(s.guild(self.guild)?.role(id)?.name.clone())));
        let role = role.map(|name| t::gives_role(lang, name));
        let synced = integration
            .synced_at
            .as_deref()
            .and_then(clock::parse_iso)
            .map(|at| t::synced(lang, format::relative(lang, (at as i64 - clock::now_ms() as i64) / 1000)));
        let facts: Vec<_> = [account, adder, count, role, synced].into_iter().flatten().collect();
        let chip =
            |text: Text, cx: &App| tag(cx.t(text), ColorRole::SECONDARY_CONTAINER, ColorRole::ON_SECONDARY_CONTAINER);
        let has_commands = Self::may(integration, "applications.commands");
        let commands = has_commands.then(|| {
            let integration = integration.clone();
            IconBtn::new("commands", Glyph::Key, cx.t(t::COMMAND_ACCESS))
                .icon_size(m.icon_small + 2.0)
                .on_click(cx.listener(move |this, _, _, cx| this.open_commands(&integration, cx)))
        });
        let about = application.map(|a| a.description.clone()).filter(|d| !d.trim().is_empty());
        let removed = integration.clone();
        div()
            .id(("integration", index))
            .flex()
            .items_center()
            .w_full()
            .gap(px(m.gap * 1.25))
            .p(px(m.padding * 0.75))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(face)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().min_w_0().truncate().type_scale(Type::Label).child(integration.name.clone()))
                            .when(application.is_some_and(|a| a.bot.is_some()), |d| d.child(chip(t::HAS_BOT, cx)))
                            .when(has_commands, |d| d.child(chip(t::HAS_COMMANDS, cx)))
                            .when(!integration.enabled || integration.revoked, |d| {
                                d.child(tag(
                                    cx.t(t::INTEGRATION_OFF),
                                    ColorRole::ERROR_CONTAINER,
                                    ColorRole::ON_ERROR_CONTAINER,
                                ))
                            }),
                    )
                    .child(div().type_scale(Type::Small).text_color(muted).child(facts.join(" · ")))
                    .children(about.map(|a| div().line_clamp(2).type_scale(Type::Small).text_color(muted).child(a))),
            )
            .children(commands)
            .child(
                IconBtn::new("remove", Glyph::Delete, cx.t(t::REMOVE))
                    .tone(Tone::Danger)
                    .icon_size(m.icon_small + 2.0)
                    .on_click(cx.listener(move |this, _, window, cx| this.remove(&removed, window, cx))),
            )
            .into_any_element()
    }

    fn followed(&self, hook: &Webhook, cx: &mut Context<Self>) -> AnyElement {
        let m = *cx.ui().metrics();
        let guild = self.guild;
        let named = |source: &Option<turbocord_model::WebhookSource>| {
            source.as_ref().map(|s| s.name.clone()).filter(|n| !n.is_empty())
        };
        let source = match (named(&hook.source_guild), named(&hook.source_channel)) {
            (Some(guild), Some(channel)) => format!("{guild} #{channel}"),
            (Some(one), None) | (None, Some(one)) => one,
            (None, None) => cx.t(t::FOLLOWS_UNKNOWN).to_string(),
        };
        let channel = hook.channel_id.map(|c| cx.core().read(|s| s.channel_name(guild.with(c)))).unwrap_or_default();
        let gone = hook.clone();
        div()
            .id(("followed", hook.id.0))
            .flex()
            .items_center()
            .w_full()
            .gap(px(m.gap * 1.25))
            .p(px(m.padding * 0.75))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_LOW))
            .child(icon(Glyph::Announcement, px(m.icon)).text_color(color(ColorRole::ON_SURFACE_VARIANT)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().type_scale(Type::Label).child(hook.name.clone().unwrap_or_default()))
                    .child(
                        div()
                            .type_scale(Type::Small)
                            .text_color(color(ColorRole::ON_SURFACE_VARIANT))
                            .child(t::follows(cx.lang(), source, channel)),
                    ),
            )
            .child(
                IconBtn::new("remove", Glyph::Delete, cx.t(t::REMOVE))
                    .tone(Tone::Danger)
                    .icon_size(m.icon_small + 2.0)
                    .on_click(cx.listener(move |this, _, window, cx| this.stop_following(&gone, window, cx))),
            )
            .into_any_element()
    }
}

impl Render for Integrations {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let page = div().flex().flex_col().w_full().gap(px(m.padding));
        if let Some(commands) = &self.commands {
            let back = back(
                t::BACK_TO_INTEGRATIONS,
                cx,
                cx.listener(|this, _, window, cx| {
                    if !draft::keeps(window, cx) {
                        this.commands = None;
                        cx.notify();
                    }
                }),
            );
            return page.child(back).child(commands.clone());
        }
        let guild = self.guild;
        let waiting = self.found.placeholder(cx.listener(|this, _, _, cx| this.load(cx)), cx);
        let mut groups: [Vec<AnyElement>; 3] = Default::default();
        if let Some(found) = self.found.ready() {
            for (i, integration) in found.iter().enumerate() {
                let group = match integration.kind.as_str() {
                    "discord" => 0,
                    "guild_subscription" => 2,
                    _ => 1,
                };
                groups[group].push(self.row(i, integration, cx));
            }
        }
        let [apps, accounts, subscriptions] = groups;
        let none = (self.found.ready().is_some() && apps.is_empty())
            .then(|| EmptyState::new(Glyph::Extension, cx.t(t::NO_APPS)).into_any_element());
        let section = |label: Text, rows: Vec<AnyElement>, cx: &App| {
            (!rows.is_empty())
                .then(|| div().flex().flex_col().w_full().gap(px(m.gap)).child(title(label, cx)).children(rows))
        };
        let apps = section(t::APPS, apps.into_iter().chain(none).collect(), cx);
        let accounts = section(t::ACCOUNTS, accounts, cx);
        let subscriptions = section(t::SUBSCRIPTIONS, subscriptions, cx);
        let followed: Vec<_> = self.followed.iter().map(|h| self.followed(h, cx)).collect();
        let followed = section(t::FOLLOWED, followed, cx);
        let webhooks = self.manages_webhooks(cx).then(|| {
            div().flex().child(button("webhooks", cx.t(t::SEE_WEBHOOKS), Emphasis::Tonal, cx).on_click(
                move |_, window, cx| {
                    window.defer(cx, move |window, cx| super::open(guild, Some(Page::Webhooks), window, cx));
                },
            ))
        });
        page.child(hint(cx.t(t::INTEGRATIONS_INTRO)))
            .children(waiting)
            .children(apps)
            .children(accounts)
            .children(subscriptions)
            .children(followed)
            .children(webhooks)
    }
}
