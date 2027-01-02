//! What is wrong with the connections, and what to do about it.

use crate::{
    accounts::Accounts,
    bridge::follow,
    i18n::Translate,
    i18n::{Lang, Text, shell as t},
    shared::{AppExt, act},
};
use gpui_kit::{prelude::*, *};
use turbocord_core::{
    Change, InstanceId, Location, State,
    client::CloseReason,
    state::{Connection, Instance},
};
use turbocord_ui::overlay::{Banner, BannerKind};

/// The user knows that nothing keeps the passwords here: said once, however often the window opens.
struct KeyringSeen;

impl Global for KeyringSeen {}

pub struct Banners {
    /// A new version waits for the end of a call.
    calling: bool,
    _follow: Subscription,
}

#[derive(Clone, Copy)]
enum Remedy {
    LogIn,
    Reconnect(Text),
}

fn trouble(instance: &Instance, lang: Lang) -> Option<(BannerKind, String, Option<Remedy>)> {
    let name = &instance.config.name;
    let again = Remedy::Reconnect(t::RECONNECT);
    Some(match instance.connection {
        Connection::Online => return None,
        // The first connection shows empty lists already.
        Connection::Connecting if instance.ready => return None,
        Connection::Connecting => (BannerKind::Info, t::connecting(lang, name), None),
        // A short cut is not worth a word.
        Connection::Waiting { failures: 0..=1, .. } => return None,
        Connection::Waiting { .. } => {
            (BannerKind::Warning, t::waiting(lang, name), Some(Remedy::Reconnect(t::TRY_NOW)))
        }
        Connection::LoggedOut => (BannerKind::Error, t::logged_out(lang, name), Some(Remedy::LogIn)),
        Connection::Off => (BannerKind::Info, t::disconnected(lang, name), Some(again)),
        Connection::Refused(CloseReason::TooManySessions) => (BannerKind::Error, t::too_many(lang, name), Some(again)),
        Connection::Refused(_) => (BannerKind::Error, t::refused(lang, name), Some(again)),
    })
}

/// The instances on screen, or all of them when a pane is about none.
fn shown(state: &State) -> impl Iterator<Item = &Instance> {
    let here: Vec<_> = state
        .laid_out()
        .map(|pane| match &pane.active().location {
            Location::Channel(key) | Location::Guild(key) => Some(key.instance),
            _ => None,
        })
        .collect();
    state.instances.iter().filter(move |i| here.contains(&None) || here.contains(&Some(i.id())))
}

impl Banners {
    /// Whether there is one, as [`Render`] finds them.
    pub fn is_shown(&self, cx: &App) -> bool {
        let lang = cx.lang();
        cx.core().read(|s| {
            shown(s).any(|i| trouble(i, lang).is_some())
                || (s.secrets_for_session_only && !s.instances.is_empty() && !cx.has_global::<KeyringSeen>())
        })
    }

    pub fn new(cx: &mut Context<Self>) -> Self {
        let follow = follow(cx, |this: &mut Self, batch, cx| {
            let calling = crate::updates::in_call(cx);
            let call = std::mem::replace(&mut this.calling, calling) != calling;
            if batch.instances() || batch.has(Change::Tabs) || batch.has(Change::Secrets) || call {
                cx.notify();
            }
        });
        let follow = match crate::updates::updater(cx) {
            Some(updater) => Subscription::join(follow, cx.observe(&updater, |_, _, cx| cx.notify())),
            None => follow,
        };
        Self { calling: crate::updates::in_call(cx), _follow: follow }
    }
}

fn remedy(instance: InstanceId, remedy: Remedy, window: &mut Window, cx: &mut App) {
    match remedy {
        Remedy::LogIn => Accounts::open_again(instance, window, cx),
        Remedy::Reconnect(_) => act(cx, |core| async move { core.reconnect(instance).await }),
    }
}

impl Render for Banners {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let (troubles, no_keyring) = cx.core().read(|s| {
            let found: Vec<_> = shown(s).filter_map(|i| Some((i.id(), trouble(i, lang)?))).collect();
            (found, s.secrets_for_session_only && !s.instances.is_empty())
        });
        let banners = troubles.into_iter().map(|(id, (kind, text, action))| {
            let banner = Banner::new(("instance", id.0 as usize), kind, text);
            match action {
                Some(action) => {
                    let label = if let Remedy::Reconnect(label) = action { label } else { t::LOG_IN };
                    banner.action(label.get(lang), move |_, window, cx| remedy(id, action, window, cx))
                }
                None => banner,
            }
        });
        let banners: Vec<_> = banners.collect();
        let keyring = (no_keyring && !cx.has_global::<KeyringSeen>()).then(|| {
            Banner::new("keyring", BannerKind::Info, cx.t(t::KEYRING)).on_dismiss(cx.listener(|_, _, _, cx| {
                cx.set_global(KeyringSeen);
                cx.notify();
            }))
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .children(banners)
            .children(keyring)
            .children(crate::updates::banner(cx))
    }
}
