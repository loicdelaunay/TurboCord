//! The active invitations of a guild, or of one channel.

use super::{
    vanity::{self, Vanity},
    widgets::{Loaded, card, hint, person},
};
use crate::{
    dialogs, format,
    i18n::{Translate, manage as t, menus as mt},
    overlay::{self, Confirm},
    shared::{AppExt, act_then, copy},
    signals,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{Key, Location, clock};
use turbocord_model::{Invite, Permissions};
use turbocord_ui::{
    UiExt,
    base::{IconBtn, Tone},
    controls::{Emphasis, button},
    icons::Glyph,
    page::EmptyState,
    theme::{ColorRole, Type, TypeExt, color},
};

pub struct Invites {
    guild: Key,
    /// All the channels when absent.
    channel: Option<Key>,
    invites: Loaded<Vec<Invite>>,
    /// The address of its own, for a whole guild.
    vanity: Option<Entity<Vanity>>,
    _created: Subscription,
}

impl Invites {
    pub fn new(guild: Key, channel: Option<Key>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let created = signals::follow(cx, move |this: &mut Self, made: &dialogs::invite::Created, cx| {
            if made.0 == guild {
                this.load(cx);
            }
        });
        let vanity =
            (channel.is_none() && vanity::applies(guild, cx)).then(|| cx.new(|cx| Vanity::new(guild, window, cx)));
        let this = Self { guild, channel, invites: Loaded::Waiting, vanity, _created: created };
        this.load(cx);
        this
    }

    fn load(&self, cx: &mut Context<Self>) {
        let (core, guild, channel) = (cx.core().clone(), self.guild, self.channel);
        cx.spawn(async move |this, cx| {
            let result = match channel {
                Some(channel) => core.channel_invites(channel).await,
                None => core.guild_invites(guild).await,
            };
            let _ = this.update(cx, |this, cx| {
                this.invites = Loaded::from(result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn revoke(&mut self, code: String, window: &mut Window, cx: &mut Context<Self>) {
        let question =
            Confirm { title: cx.t(t::REVOKE_TITLE), text: cx.t(t::REVOKE_TEXT), action: cx.t(t::REVOKE), danger: true };
        let (instance, this) = (self.guild.instance, cx.weak_entity());
        overlay::confirm(question, window, cx, move |_, cx| {
            let (this, gone, sent) = (this.clone(), code.clone(), code.clone());
            act_then(
                cx,
                |core| async move { core.revoke_invite(instance, sent).await },
                move |(), cx| {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(invites) = this.invites.ready_mut() {
                            invites.retain(|i| i.code != gone);
                        }
                        cx.notify();
                    });
                },
            );
        });
    }

    fn row(&self, invite: &Invite, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let m = *cx.ui().metrics();
        let muted = color(ColorRole::ON_SURFACE_VARIANT);
        let uses = invite.uses.unwrap_or(0);
        let uses = match invite.max_uses.filter(|m| *m > 0) {
            Some(max) => t::uses_of(lang, uses, max),
            None => t::uses(lang, uses),
        };
        let expires = match invite.expires_at.as_deref().and_then(clock::parse_iso) {
            Some(at) => t::expires(lang, format::relative(lang, (at as i64 - clock::now_ms() as i64) / 1000)),
            None => cx.t(t::NEVER_EXPIRES).to_string(),
        };
        let channel = invite.channel.as_ref().and_then(|c| c.name.clone()).map(|name| format!("#{name}"));
        let place = [Some(invite.code.clone()), channel].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let inviter = invite.inviter.clone().unwrap_or_default();
        let link = dialogs::invite::link(self.guild.instance, &invite.code, cx);
        let code = invite.code.clone();
        let facts = div()
            .flex_none()
            .text_right()
            .type_scale(Type::Small)
            .text_color(muted)
            .child(div().child(uses))
            .child(div().child(expires));
        let key = ElementId::Name(format!("revoke-{code}").into());
        let copied = ElementId::Name(format!("copy-{code}").into());
        card(cx)
            .child(person(
                self.guild.instance,
                None,
                &inviter,
                inviter.display_name().to_owned(),
                None,
                Some(place.into()),
                cx,
            ))
            .child(facts)
            .child(
                IconBtn::new(copied, Glyph::Link, cx.t(mt::COPY_LINK))
                    .icon_size(m.icon_small + 2.0)
                    .on_click(move |_, _, cx| copy(link.clone(), cx)),
            )
            .child(
                IconBtn::new(key, Glyph::Close, cx.t(t::REVOKE))
                    .tone(Tone::Danger)
                    .icon_size(m.icon_small + 2.0)
                    .on_click(cx.listener(move |this, _, window, cx| this.revoke(code.clone(), window, cx))),
            )
            .into_any_element()
    }
}

impl Render for Invites {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let channel = self.channel.or_else(|| {
            cx.core().read(|s| match s.entrance(self.guild) {
                Location::Channel(channel) => Some(channel),
                _ => None,
            })
        });
        let allowed =
            channel.filter(|c| cx.core().read(|s| s.permissions(*c).contains(Permissions::CREATE_INSTANT_INVITE)));
        let create = allowed.map(|channel| {
            div().flex().child(
                button("create", cx.t(t::CREATE_INVITE), Emphasis::Filled, cx)
                    .on_click(move |_, window, cx| dialogs::invite::open(channel, window, cx)),
            )
        });
        let intro = if self.channel.is_some() { t::CHANNEL_INVITES_INTRO } else { t::INVITES_INTRO };
        let waiting = self.invites.placeholder(cx.listener(|this, _, _, cx| this.load(cx)), cx);
        let rows: Vec<_> = self.invites.ready().into_iter().flatten().map(|i| self.row(i, cx)).collect();
        let empty = self
            .invites
            .ready()
            .is_some_and(Vec::is_empty)
            .then(|| EmptyState::new(Glyph::PersonAdd, cx.t(t::NO_INVITES)).detail(cx.t(t::NO_INVITES_D)));
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(m.padding))
            .children(self.vanity.clone())
            .child(hint(cx.t(intro)))
            .children(create)
            .children(waiting)
            .child(div().flex().flex_col().gap(px(m.gap)).children(rows))
            .children(empty)
    }
}
