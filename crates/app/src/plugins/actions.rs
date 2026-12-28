//! What plugins ask for, handed from their thread to the interface.

use super::{Changed, host, web};
use crate::{overlay, shared::AppExt};
use gpui_kit::{App, AsyncApp, Global, SharedString};
use parking_lot::Mutex;
use std::{
    collections::HashSet,
    sync::{Arc, OnceLock},
};
use tokio::sync::Notify;
use turbocord_core::Outgoing;
use turbocord_plugin_host::{Action, Target};

/// Asked and not done yet. A plugin cannot make this grow: the rest is dropped.
const MAX_WAITING: usize = 512;

/// Like the changes of the core: however much happens, one batch is waiting.
#[derive(Default)]
pub struct Mail {
    waiting: Mutex<Waiting>,
    wake: Notify,
}

#[derive(Default)]
struct Waiting {
    shown: HashSet<Target>,
    status: bool,
    logged: bool,
    /// With the plugin asking.
    actions: Vec<(String, Action)>,
}

impl Mail {
    /// Called from the thread of the plugins.
    pub(super) fn put(&self, plugin: &str, action: Action) {
        let mut waiting = self.waiting.lock();
        match action {
            Action::Decorated(targets) => waiting.shown.extend(targets),
            Action::Status => waiting.status = true,
            Action::Logged => waiting.logged = true,
            action if waiting.actions.len() < MAX_WAITING => waiting.actions.push((plugin.to_owned(), action)),
            _ => tracing::warn!(plugin, "the extension asks for too much at once"),
        }
        drop(waiting);
        self.wake.notify_one();
    }
}

pub fn pump(mail: Arc<Mail>, cx: &App) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        loop {
            mail.wake.notified().await;
            let Waiting { shown, status, logged, actions } = std::mem::take(&mut *mail.waiting.lock());
            cx.update(|cx| {
                let hub = cx.hub();
                hub.update(cx, |_, cx| {
                    if !shown.is_empty() {
                        cx.emit(Changed::Shown(Arc::new(shown)));
                    }
                    if status {
                        cx.emit(Changed::Status);
                    }
                    if logged {
                        cx.emit(Changed::Logged);
                    }
                });
                for (plugin, action) in actions {
                    act(&plugin, action, cx);
                }
            });
        }
    })
    .detach();
}

/// Made when a plugin first asks for something on the web.
struct Client(OnceLock<reqwest::Client>);

impl Global for Client {}

fn act(plugin: &str, action: Action, cx: &mut App) {
    // Whatever it says is said in its name, never in ours.
    let name = || {
        let info = host(cx).and_then(|h| h.get(plugin));
        info.map_or_else(
            || plugin.to_owned(),
            |i| i.manifest.name.get(super::code(crate::i18n::Translate::lang(cx))).into(),
        )
    };
    match action {
        Action::ForgetMessage { message, channel } => cx.core().dismiss_message(channel, message.id),
        Action::LocalMessage { channel, text } => cx.core().show_local_message(channel, &name(), &text),
        Action::SendMessage { channel, text } => {
            let core = cx.core().clone();
            // A failure shows on the message itself.
            cx.spawn(async move |_| _ = core.send(channel, Outgoing::text(text)).await).detach();
        }
        Action::Toast(text) => {
            let text = format!("{} – {text}", name());
            overlay::toast(SharedString::from(text), cx);
        }
        Action::Notify { title, body } => {
            let title = format!("{} – {title}", name());
            crate::background::notify::plain(format!("plugin-{plugin}"), title, body, cx);
        }
        Action::Http { request, reply } => {
            if cx.try_global::<Client>().is_none() {
                cx.set_global(Client(OnceLock::new()));
            }
            let client = &cx.global::<Client>().0;
            let client = match client.get() {
                Some(client) => Ok(client.clone()),
                None => web::client().map(|made| client.get_or_init(|| made).clone()),
            };
            match client {
                Ok(client) => {
                    cx.core().runtime().spawn(async move { reply.send(web::run(client, request).await) });
                }
                Err(e) => reply.send(Err(e.to_string())),
            }
        }
        Action::Decorated(_) | Action::Status | Action::Logged => {}
    }
}
