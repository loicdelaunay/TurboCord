//! Who may create an account on a server that we administer.

use super::whose;
use crate::{
    dialogs, format,
    i18n::{Translate, account as t, manage as mt, menus},
    manage::widgets::{Loaded, card, hint},
    shared::{AppExt, act_then, copy},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    InstanceId, Key,
    client::{InstanceInvite, NewInstanceInvite},
    clock,
};
use turbocord_ui::{
    UiExt,
    base::{IconBtn, Tone},
    controls::{Emphasis, button},
    icons::Glyph,
    page::EmptyState,
    theme::{Type, TypeExt},
};

pub struct ServerInvites {
    account: Option<InstanceId>,
    invites: Loaded<Vec<InstanceInvite>>,
}

/// The servers we administer.
fn administered(cx: &App) -> Vec<InstanceId> {
    cx.core().read(|s| s.instances.iter().filter(|i| i.me.admin == Some(true)).map(|i| i.id()).collect())
}

pub fn applies(cx: &App) -> bool {
    !administered(cx).is_empty()
}

impl ServerInvites {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mine = administered(cx);
        let account = whose::account(cx).filter(|a| mine.contains(a)).or_else(|| mine.first().copied());
        let this = Self { account, invites: Loaded::Waiting };
        this.load(cx);
        this
    }

    fn load(&self, cx: &mut Context<Self>) {
        let (Some(account), core) = (self.account, cx.core().clone()) else { return };
        cx.spawn(async move |this, cx| {
            let result = core.instance_invites(account).await;
            let _ = this.update(cx, |this, cx| {
                this.invites = Loaded::from(result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let (Some(account), this) = (self.account, cx.weak_entity()) else { return };
        // For one person, for a week: what the server does when nothing is said.
        act_then(
            cx,
            |core| async move { core.create_instance_invite(account, NewInstanceInvite::default()).await },
            move |_, cx| _ = this.update(cx, |this, cx| this.load(cx)),
        );
    }

    fn row(&self, account: InstanceId, invite: &InstanceInvite, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let uses = match invite.max_uses {
            0 => mt::uses(lang, invite.uses),
            max => mt::uses_of(lang, invite.uses, max),
        };
        let expires = match invite.expires_at.as_deref().and_then(clock::parse_iso) {
            Some(at) if at <= clock::now_ms() => cx.t(mt::EXPIRED).to_string(),
            Some(at) => mt::expires(lang, format::relative(lang, (at as i64 - clock::now_ms() as i64) / 1000)),
            None => cx.t(mt::NEVER_EXPIRES).to_string(),
        };
        let guild = invite
            .guild_id
            .and_then(|g| cx.core().read(|s| s.guild(Key::new(account, g)).map(|g| g.info.name.clone())));
        let detail = [guild, Some(uses), Some(expires)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let link = dialogs::invite::link(account, &invite.code, cx);
        let code = invite.code.clone();
        card(cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().type_scale(Type::Label).child(invite.code.clone()))
                    .child(hint(detail).type_scale(Type::Small)),
            )
            .child(
                IconBtn::new(ElementId::Name(format!("copy-{code}").into()), Glyph::Link, cx.t(menus::COPY_LINK))
                    .on_click(move |_, _, cx| copy(link.clone(), cx)),
            )
            .child(
                IconBtn::new(ElementId::Name(format!("end-{code}").into()), Glyph::Close, cx.t(mt::REVOKE))
                    .tone(Tone::Danger)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let (code, this) = (code.clone(), cx.weak_entity());
                        act_then(
                            cx,
                            |core| async move { core.delete_instance_invite(account, code).await },
                            move |(), cx| _ = this.update(cx, |this, cx| this.load(cx)),
                        );
                    })),
            )
            .into_any_element()
    }
}

impl Render for ServerInvites {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = *cx.ui().metrics();
        let page = div().flex().flex_col().w_full().gap(px(m.padding));
        let Some(account) = self.account else { return page.child(whose::none(cx)) };
        let name = cx.core().read(|s| s.instance(account).map(|i| i.config.name.clone())).unwrap_or_default();
        let waiting = self.invites.placeholder(cx.listener(|this, _, _, cx| this.load(cx)), cx);
        let rows: Vec<_> = self.invites.ready().into_iter().flatten().map(|i| self.row(account, i, cx)).collect();
        let empty =
            self.invites.ready().is_some_and(Vec::is_empty).then(|| EmptyState::new(Glyph::Mail, cx.t(mt::NO_INVITES)));
        page.child(hint(t::server_invites_d(cx.lang(), name)))
            .child(
                div().flex().child(
                    button("new", cx.t(t::NEW_SERVER_INVITE), Emphasis::Filled, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                ),
            )
            .children(waiting)
            .child(div().flex().flex_col().gap(px(m.gap)).children(rows))
            .children(empty)
    }
}
