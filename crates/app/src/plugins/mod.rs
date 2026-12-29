//! Extensions in the application: what they are told, what they may do, and
//! what they show.
//!
//! - `hooks`: from the core to the plugins;
//! - `actions`, `web`: what plugins ask for;
//! - `shown`: their decorations, on the parts of the window;
//! - `store`: finding, installing and updating them.

mod actions;
pub mod consent;
mod hooks;
pub mod lists;
pub mod shown;
pub mod store;
mod web;

pub use actions::Mail;
pub use hooks::Bridge;

use crate::{
    bridge::{Batch, Hub},
    files,
    i18n::{Lang, Translate},
    shared::AppExt,
};

use gpui_kit::{App, AsyncApp, Entity, EventEmitter, Global, SharedString, prelude::*};
use std::{collections::HashSet, path::Path, sync::Arc};
use turbocord_core::{Change, Key};
use turbocord_plugin_host::{Command, Compiler, Event, HostConfig, Permission, PluginHost, PluginInfo, Target};

/// What plugins show or are changed. Goes through the [`Hub`].
#[derive(Clone)]
pub enum Changed {
    /// Decorations to read again.
    Shown(Arc<HashSet<Target>>),
    /// Installed, started, stopped, failed...
    Status,
    /// New lines in the console.
    Logged,
}

impl EventEmitter<Changed> for Hub {}

pub struct Plugins {
    pub host: Arc<PluginHost>,
    pub store: Entity<store::Store>,
    language: Lang,
    focus: (Option<Key>, Option<Key>),
}

impl Global for Plugins {}

/// The host, unless its folder could not be used.
pub fn host(cx: &App) -> Option<&Arc<PluginHost>> {
    cx.try_global::<Plugins>().map(|p| &p.host)
}

pub const fn code(lang: Lang) -> &'static str {
    match lang {
        Lang::English => "en",
        Lang::French => "fr",
    }
}

/// Reads the installed plugins, before the core starts and tells them things.
pub fn start(data_dir: &Path, lang: Lang) -> (Arc<Bridge>, Arc<Mail>) {
    let mail = Arc::<Mail>::default();
    let sender = mail.clone();
    let compiler = std::env::current_exe().map_or(Compiler::InProcess, Compiler::Child);
    let config = HostConfig { dir: data_dir.join("plugins"), compiler, language: code(lang).into() };
    let host = PluginHost::new(config, move |plugin: &str, action| sender.put(plugin, action))
        .inspect_err(|e| tracing::error!("extensions are not available: {e}"))
        .ok()
        .map(Arc::new);
    (Arc::new(Bridge::new(host)), mail)
}

pub fn init(bridge: &Bridge, mail: Arc<Mail>, cx: &mut App) {
    bridge.attach(cx.core().downgrade());
    let Some(host) = bridge.host().cloned() else { return };
    let store = cx.new(|cx| store::Store::new(host.clone(), cx));
    cx.set_global(Plugins { host, store, language: cx.lang(), focus: (None, None) });
    actions::pump(mail, cx);
    follow_core(cx);
    let hub = cx.hub();
    cx.subscribe(&hub, |_, batch: &Batch, cx| {
        if batch.has(Change::Settings) || batch.has(Change::Tabs) {
            follow_core(cx);
        }
    })
    .detach();
    cx.subscribe(&hub, |_, changed: &Changed, cx| {
        if matches!(changed, Changed::Status) {
            let wanted = host_wants(Permission::Typing, cx);
            cx.core().set_typing_everywhere(wanted);
        }
    })
    .detach();
}

fn host_wants(permission: Permission, cx: &App) -> bool {
    host(cx).is_some_and(|h| h.wants(&permission))
}

/// Tells the plugins what follows from the settings and the place on screen.
fn follow_core(cx: &mut App) {
    let (developer, focus) = cx.core().read(|s| {
        let channel = s.tabs().active().location.channel();
        (s.settings.developer_mode, (channel, s.shown_guild()))
    });
    let lang = cx.lang();
    let plugins = cx.global_mut::<Plugins>();
    if std::mem::replace(&mut plugins.language, lang) != lang {
        plugins.host.set_language(code(lang));
    }
    if std::mem::replace(&mut plugins.focus, focus) != focus {
        plugins.host.dispatch(Event::Focus { channel: focus.0, guild: focus.1 });
    }
    let host = plugins.host.clone();
    // Reads the folders followed: not from here.
    cx.background_spawn(async move {
        if let Err(e) = host.set_dev_mode(developer) {
            tracing::warn!("cannot follow the folders of the extensions: {e}");
        }
    })
    .detach();
}

/// Asks for the folder of an extension under development, then installs it.
pub fn choose_folder(cx: &App) {
    let chosen = files::choose(true, cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let Some(folder) = chosen.await else { return };
        cx.update(|cx| {
            if let Some(store) = cx.try_global::<Plugins>().map(|p| p.store.clone()) {
                store.update(cx, |store, cx| store.look_in_folder(folder, cx));
            }
        });
    })
    .detach();
}

/// The commands of the extensions that run, with the name of each extension.
pub fn commands(cx: &App) -> Vec<(SharedString, Command)> {
    let Some(host) = host(cx) else { return Vec::new() };
    let lang = code(cx.lang());
    let of = |p: PluginInfo| {
        let name = SharedString::from(p.manifest.name.get(lang).to_owned());
        p.manifest.commands.iter().map(|c| (name.clone(), c.clone())).collect::<Vec<_>>()
    };
    host.list().into_iter().filter(|p| p.enabled).flat_map(of).collect()
}

/// Runs `/name …` when an extension has such a command. Only for what the user
/// just typed: it lets the extension answer in the channel, once.
pub fn run_command(text: &str, channel: Key, cx: &App) -> bool {
    let Some((name, arguments)) = command(text) else { return false };
    let Some(host) = host(cx) else { return false };
    let guild = cx.core().read(|s| s.guild_of(channel));
    let owner = host.list().into_iter().find(|p| p.enabled && p.manifest.commands.iter().any(|c| c.name == name));
    owner.is_some_and(|p| host.invoke(&p.manifest.id, name, arguments, channel, guild).is_ok())
}

fn command(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_prefix('/')?;
    let (name, arguments) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (!name.is_empty()).then(|| (name, arguments.trim()))
}

#[cfg(test)]
mod tests {
    use super::command;

    #[test]
    fn commands_are_told_from_text() {
        assert_eq!(command("/hello  Ana Lee "), Some(("hello", "Ana Lee")));
        assert_eq!(command("/hello"), Some(("hello", "")));
        assert_eq!(command("hello"), None);
        assert_eq!(command("/ hello"), None);
    }
}
