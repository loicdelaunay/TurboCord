//! Inviting: friends in one click, or a link with its settings.

use crate::manage::widgets::field_gap;
use crate::{
    errors,
    i18n::{Text, Translate, invites as t, moderation as mt},
    images, overlay,
    shared::{AppExt, copy},
    signals,
};
use gpui_kit::{
    base::input::{InputEvent, InputState},
    prelude::*,
    *,
};
use std::{collections::HashSet, ops::Range};
use turbocord_core::{
    InstanceId, Key, Location, Outgoing, Snowflake,
    client::{NewInstanceInvite, NewInvite},
    state::FriendList,
};
use turbocord_ui::{
    Label, UiExt,
    avatar::Avatar,
    controls::{Emphasis, SearchBox, button, chip, switch},
    overlay::{dialog, dialog_body},
    page::SettingRow,
    theme::{ColorRole, Type, TypeExt, color, tint},
};

const HOUR: u32 = 3600;
const DAY: u32 = 24 * HOUR;

/// In seconds, 0 for never.
const AGES: [(Text, u32); 7] = [
    (Text { en: "30 minutes", fr: "30 minutes" }, 1800),
    (mt::FOR_1H, HOUR),
    (Text { en: "6 hours", fr: "6 heures" }, 6 * HOUR),
    (Text { en: "12 hours", fr: "12 heures" }, 12 * HOUR),
    (mt::FOR_1D, DAY),
    (Text { en: "7 days", fr: "7 jours" }, 7 * DAY),
    (crate::i18n::manage::NEVER, 0),
];

/// 0 for no limit.
const USES: [u32; 7] = [0, 1, 5, 10, 25, 50, 100];

/// An invitation was made for this guild.
pub struct Created(pub Key);

/// The address to give to people.
pub fn link(instance: InstanceId, code: &str, cx: &App) -> String {
    cx.core().read(|s| {
        let Some(endpoints) = s.instance(instance).map(|i| &i.config.endpoints) else { return code.to_owned() };
        if endpoints.quirks.official {
            return format!("https://discord.gg/{code}");
        }
        format!("{}/invite/{code}", endpoints.api.origin().ascii_serialization())
    })
}

/// Invites to a channel, where people arrive.
pub fn open(channel: Key, window: &mut Window, cx: &mut App) {
    let Some(guild) = cx.core().read(|s| s.guild_of(channel)) else { return };
    let hint = cx.t(t::FIND_FRIENDS);
    let view = cx.new(|cx| {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let typed = cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify());
        let mut this = Invite {
            channel,
            guild,
            query,
            age: 7 * DAY,
            uses: 0,
            temporary: false,
            accounts: false,
            needs_account: false,
            code: None,
            settings: false,
            sent: HashSet::new(),
            asking: None,
            _typed: typed,
        };
        this.create(cx);
        this.ask_about_accounts(cx);
        this
    });
    overlay::dialog(view, window, cx);
}

/// For a guild, to where its members arrive.
pub fn open_for_guild(guild: Key, window: &mut Window, cx: &mut App) {
    if let Location::Channel(channel) = cx.core().read(|s| s.entrance(guild)) {
        open(channel, window, cx);
    }
}

struct Invite {
    channel: Key,
    guild: Key,
    query: Entity<InputState>,
    age: u32,
    uses: u32,
    temporary: bool,
    /// Made by an administrator of the server, to create an account too.
    accounts: bool,
    /// Whether the invitation of a guild is of no use without an account.
    needs_account: bool,
    code: Option<Result<String, SharedString>>,
    settings: bool,
    /// The friends who received the link.
    sent: HashSet<Snowflake>,
    asking: Option<Task<()>>,
    _typed: Subscription,
}

impl Invite {
    fn create(&mut self, cx: &mut Context<Self>) {
        let (core, channel, guild) = (cx.core().clone(), self.channel, self.guild);
        let (age, uses, temporary, accounts) = (self.age, self.uses, self.temporary, self.accounts);
        self.code = None;
        self.asking = Some(cx.spawn(async move |this, cx| {
            let made = if accounts {
                let new =
                    NewInstanceInvite { max_uses: Some(uses), max_age: Some(age.into()), guild_id: Some(guild.id) };
                core.create_instance_invite(guild.instance, new).await.map(|i| i.code)
            } else {
                let new = NewInvite {
                    max_age: Some(age),
                    max_uses: Some(uses),
                    temporary: temporary.then_some(true),
                    ..Default::default()
                };
                core.create_invite(channel, new).await.map(|i| i.code)
            };
            let _ = this.update(cx, |this, cx| {
                if made.is_ok() {
                    signals::tell(Created(guild), cx);
                }
                this.code = Some(made.map_err(|e| errors::describe(&e, cx.lang())));
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// On a server by invitation only, the link of a guild may not be enough.
    fn ask_about_accounts(&mut self, cx: &mut Context<Self>) {
        let (core, instance) = (cx.core().clone(), self.guild.instance);
        if core.read(|s| s.instance(instance).is_none_or(|i| i.config.endpoints.quirks.official)) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let Ok(info) = core.instance_info(instance).await else { return };
            let _ = this.update(cx, |this, cx| {
                this.needs_account = info.registration.invite_only && !info.registration.guild_invites;
                cx.notify();
            });
        })
        .detach();
    }

    fn administers(&self, cx: &App) -> bool {
        cx.core().read(|s| s.instance(self.guild.instance).is_some_and(|i| i.me.admin == Some(true)))
    }

    fn address(&self, cx: &App) -> Option<String> {
        let code = self.code.as_ref()?.as_ref().ok()?;
        Some(link(self.guild.instance, code, cx))
    }

    fn send(&mut self, user: Snowflake, cx: &mut Context<Self>) {
        let Some(address) = self.address(cx) else { return };
        self.sent.insert(user);
        cx.notify();
        let (core, instance) = (cx.core().clone(), self.guild.instance);
        cx.spawn(async move |this, cx| {
            let result = async {
                let channel = core.private_channel(instance, vec![user]).await.map_err(Some)?;
                // A message that fails stays in the conversation, with a way to retry.
                core.send(channel, Outgoing::text(address)).await.map(drop).map_err(|_| None)
            };
            if let Err(e) = result.await {
                let _ = this.update(cx, |this, cx| {
                    this.sent.remove(&user);
                    let text = e.map_or_else(|| cx.tr(Label::SendFailed), |e| errors::describe(&e, cx.lang()));
                    overlay::toast(text, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Friends on this server who are not in the guild, as far as is known.
    fn friends(&self, cx: &App) -> Vec<(Snowflake, SharedString)> {
        let query = self.query.read(cx).value().trim().to_lowercase();
        cx.core().read(|s| {
            let Some(guild) = s.guild(self.guild) else { return Vec::new() };
            let named = |key: Key| {
                let user = s.user(key)?;
                let name = s.display_name(key, user).to_owned();
                let found = name.to_lowercase().contains(&query) || user.username.contains(&query);
                (found && !guild.members.contains_key(&key.id)).then(|| (key.id, name.into()))
            };
            s.friends(FriendList::All, Some(self.guild.instance)).iter().filter_map(|f| named(f.user)).collect()
        })
    }

    fn friend_rows(
        &self,
        friends: &[(Snowflake, SharedString)],
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let m = *cx.ui().metrics();
        let ready = matches!(self.code, Some(Ok(_)));
        let shown = friends.get(range).unwrap_or_default().iter();
        shown
            .map(|(id, name)| {
                let id = *id;
                let avatar = cx.core().read(|s| {
                    let instance = s.instance(self.guild.instance)?;
                    images::avatar(instance, instance.users.get(&id)?, m.avatar_list)
                });
                let sent = self.sent.contains(&id);
                let label = if sent { t::SENT } else { t::INVITE };
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .h(px(row_height(m.avatar_list, m.gap)))
                    .px(px(m.gap))
                    .gap(px(m.gap * 1.25))
                    .rounded(cx.ui().radius(12.0))
                    .hover(|s| s.bg(tint(ColorRole::ON_SURFACE, 0.06)))
                    .child(Avatar::new(("avatar", id.0), name.clone(), m.avatar_list).image(avatar))
                    .child(div().flex_1().min_w_0().truncate().type_scale(Type::Label).child(name.clone()))
                    .child(
                        button(("invite", id.0), cx.t(label), Emphasis::Tonal, cx)
                            .disabled(sent || !ready)
                            .on_click(cx.listener(move |this, _, _, cx| this.send(id, cx))),
                    )
            })
            .collect()
    }

    fn expiry(&self, cx: &App) -> String {
        let lang = cx.lang();
        let age = AGES.iter().find(|(_, s)| *s == self.age).map_or(t::NO_LIMIT, |(label, _)| *label);
        match (self.age, self.uses) {
            (0, 0) => t::NEVER_EXPIRES.get(lang).to_owned(),
            (0, uses) => t::never_uses(lang, uses),
            (_, 0) => t::expires_in(lang, age.get(lang)),
            (_, uses) => t::expires_in_uses(lang, age.get(lang), uses),
        }
    }

    fn link_settings(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let label = |text| div().type_scale(Type::Label).child(cx.t(text));
        let ages = AGES.iter().enumerate().map(|(i, (label, seconds))| {
            let seconds = *seconds;
            chip(
                ("age", i),
                cx.t(*label),
                self.age == seconds,
                cx.listener(move |this, _, _, cx| {
                    this.age = seconds;
                    cx.notify();
                }),
            )
        });
        let ages: Vec<_> = ages.collect();
        let uses = USES.into_iter().enumerate().map(|(i, count)| {
            let text = match count {
                0 => cx.t(t::NO_LIMIT),
                1 => cx.t(t::ONE_USE),
                _ => t::uses(lang, count).into(),
            };
            chip(
                ("uses", i),
                text,
                self.uses == count,
                cx.listener(move |this, _, _, cx| {
                    this.uses = count;
                    cx.notify();
                }),
            )
        });
        let uses: Vec<_> = uses.collect();
        let temporary = switch(
            "temporary",
            cx.t(t::TEMPORARY),
            self.temporary,
            cx.listener(|this, on: &bool, _, cx| {
                this.temporary = *on;
                cx.notify();
            }),
        );
        // Only Discord removes temporary members by itself.
        let official =
            cx.core().read(|s| s.instance(self.guild.instance).is_some_and(|i| i.config.endpoints.quirks.official));
        let body = dialog_body()
            .gap(field_gap(cx))
            .child(label(t::EXPIRE_AFTER))
            .child(div().flex().flex_wrap().gap(px(8.0)).children(ages))
            .child(label(t::MAX_USES))
            .child(div().flex().flex_wrap().gap(px(8.0)).children(uses))
            .when(official, |d| {
                d.child(SettingRow::new(cx.t(t::TEMPORARY)).detail(cx.t(t::TEMPORARY_D)).control(temporary))
            });
        dialog("invite", cx.t(t::LINK_SETTINGS), |window, cx| _ = overlay::close(window, cx))
            .content(body)
            .action(button("cancel", cx.tr(Label::Cancel), Emphasis::Text, cx).on_click(cx.listener(
                |this, _, _, cx| {
                    this.settings = false;
                    cx.notify();
                },
            )))
            .action(button("generate", cx.t(t::GENERATE), Emphasis::Filled, cx).on_click(cx.listener(
                |this, _, _, cx| {
                    this.settings = false;
                    this.create(cx);
                },
            )))
    }
}

fn row_height(avatar: f32, gap: f32) -> f32 {
    (avatar + gap * 1.5).max(40.0)
}

impl Render for Invite {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.settings {
            return self.link_settings(cx).into_any_element();
        }
        const ROWS: usize = 5;
        let m = *cx.ui().metrics();
        let lang = cx.lang();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let (name, channel, server) = cx.core().read(|s| {
            let guild = s.guild(self.guild).map(|g| g.info.name.clone()).unwrap_or_default();
            let server = s.instance(self.guild.instance).map(|i| i.config.name.clone()).unwrap_or_default();
            (guild, s.channel_name(self.channel), server)
        });
        let friends = self.friends(cx);
        let searched = !self.query.read(cx).value().trim().is_empty();
        let count = friends.len();
        let list = (count > 0 || searched).then(|| {
            let rows = uniform_list(
                "friends",
                count,
                cx.processor(move |this, range: Range<usize>, _, cx| this.friend_rows(&friends, range, cx)),
            )
            .h(px(row_height(m.avatar_list, m.gap) * count.clamp(1, ROWS) as f32));
            div()
                .flex()
                .flex_col()
                .gap(px(m.gap))
                .child(SearchBox::new("query", &self.query))
                .child(rows)
                .child(div().type_scale(Type::Label).child(cx.t(t::OR_LINK)))
        });
        let (ink, text): (_, SharedString) = match &self.code {
            None => (ColorRole::ON_SURFACE_VARIANT, cx.tr(Label::Loading)),
            Some(Ok(_)) => (ColorRole::ON_SURFACE, self.address(cx).unwrap_or_default().into()),
            Some(Err(e)) => (ColorRole::ERROR, e.clone()),
        };
        let address = self.address(cx);
        let field = div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(m.gap))
            .p(px(6.0))
            .pl(px(14.0))
            .rounded(cx.ui().radius(12.0))
            .bg(color(ColorRole::SURFACE_CONTAINER_HIGHEST))
            .child(div().flex_1().min_w_0().truncate().text_color(color(ink)).child(text))
            .child(
                button("copy", cx.t(t::COPY), Emphasis::Filled, cx)
                    .disabled(address.is_none())
                    .on_click(move |_, _, cx| _ = address.clone().map(|a| copy(a, cx))),
            );
        let accounts = (self.needs_account && self.administers(cx)).then(|| {
            let toggle = switch(
                "accounts",
                cx.t(t::WITH_ACCOUNT),
                self.accounts,
                cx.listener(|this, on: &bool, _, cx| {
                    this.accounts = *on;
                    this.create(cx);
                }),
            );
            SettingRow::new(cx.t(t::WITH_ACCOUNT)).detail(t::with_account_d(lang, &server)).control(toggle)
        });
        let warning = (self.needs_account && !self.accounts && accounts.is_none())
            .then(|| div().type_scale(Type::Small).text_color(muted).child(t::needs_account(lang, &server)));
        let expiry = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .type_scale(Type::Small)
            .text_color(muted)
            .child(self.expiry(cx))
            .child(
                div()
                    .id("edit")
                    .role(Role::Button)
                    .aria_label(cx.t(t::EDIT_LINK))
                    .tab_index(0)
                    .cursor_pointer()
                    .text_color(color(ColorRole::PRIMARY))
                    .hover(|s| s.underline())
                    .child(cx.t(t::EDIT_LINK))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings = true;
                        cx.notify();
                    })),
            );
        dialog("invite", t::invite_title(lang, &name), |window, cx| _ = overlay::close(window, cx))
            .content(
                dialog_body()
                    .gap(field_gap(cx))
                    .child(div().text_color(muted).child(t::to_channel(lang, &channel)))
                    .children(list)
                    .child(field)
                    .child(expiry)
                    .children(accounts)
                    .children(warning),
            )
            .action(
                button("close", cx.t(crate::i18n::manage::DONE), Emphasis::Text, cx)
                    .on_click(|_, window, cx| _ = overlay::close(window, cx)),
            )
            .into_any_element()
    }
}
