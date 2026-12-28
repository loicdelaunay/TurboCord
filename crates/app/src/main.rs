#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! TurboCord's window: what `turbocord-core` knows, drawn with `turbocord-ui`.
//!
//! - `start`: arguments, folders, single instance, updates;
//! - `shared`, `bridge`: reaching the core, and hearing from it;
//! - `look`, `i18n`, `format`, `keys`: how everything looks, reads and is typed;
//! - `shell`: the parts around the messages; `chat`: the messages themselves;
//! - `menus`, `dialogs`, `popups`, `settings`, `pages`, `accounts`: one file for each.

mod accounts;
mod assets;
mod bridge;
mod cache;
mod chat;
mod dialogs;
mod errors;
mod files;
mod format;
mod http;
mod i18n;
mod images;
mod interactions;
mod interface;
mod keys;
mod look;
mod lookup;
mod menus;
mod notices;
mod overlay;
mod pages;
mod people;
mod popups;
mod settings;
mod shared;
mod shell;
mod start;

use futures::StreamExt;
use gpui_kit::{prelude::*, *};
use shared::{AppExt, Shared};
use start::{args::Args, single::Launch};
use std::{ffi::OsString, path::Path, process::ExitCode, sync::Arc};
use turbocord_core::{Change, ChangeReceiver, Core, CoreConfig, NoHooks};
use turbocord_update::Installation;

/// Decoded pictures kept in memory.
const PICTURES: usize = 48 << 20;

fn main() -> ExitCode {
    // Compiling a plugin happens in a process of its own, which this may be.
    turbocord_plugin_host::run_compiler();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match Args::parse(&args) {
        Args::Run => {}
        Args::Help => {
            println!("{}", start::args::HELP);
            return ExitCode::SUCCESS;
        }
        Args::Version => {
            println!("TurboCord {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Args::Unknown(option) => {
            eprintln!("turbocord: unknown option {option}\n\n{}", start::args::HELP);
            return ExitCode::from(2);
        }
    }
    start::logs::init();
    match launch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("TurboCord cannot start: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn launch(args: &[OsString]) -> anyhow::Result<()> {
    let data_dir: Arc<Path> =
        start::paths::data_dir().ok_or_else(|| anyhow::anyhow!("no folder for the data of the user"))?.into();
    let mut instance = match start::single::acquire(&data_dir)? {
        Launch::First(instance) => Some(instance),
        Launch::Second => return Ok(()),
    };
    let installation = start::update::installation(&data_dir);
    if start::update::on_start(&installation, args, || instance = None) {
        return Ok(());
    }
    let config = CoreConfig::new(&*data_dir, i18n::system_locale());
    let (core, changes) = futures::executor::block_on(Core::start(config, Arc::new(NoHooks)))?;
    let raised = instance.as_mut().map(|i| std::mem::replace(&mut i.raised, futures::channel::mpsc::unbounded().1));
    let closing = core.clone();
    gpui_kit::application()
        .with_assets(turbocord_ui::icons::Assets(assets::Own))
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| run(core, changes, data_dir, installation, raised, cx));
    // Read states and drafts still have to leave.
    futures::executor::block_on(closing.shutdown());
    drop(instance);
    Ok(())
}

fn run(
    core: Core,
    changes: ChangeReceiver,
    data_dir: Arc<Path>,
    installation: Installation,
    raised: Option<futures::channel::mpsc::UnboundedReceiver<()>>,
    cx: &mut App,
) {
    let themes = turbocord_theme::Library::load(&data_dir.join("themes"));
    let hub = cx.new(|_| bridge::Hub);
    let runtime = core.runtime().clone();
    cx.set_global(Shared { core, hub: hub.clone(), data_dir, window: None });
    look::init(themes, cx);
    keys::init(cx);
    interactions::init(cx);
    let pictures = cache::Cache::new(cx.shared().data_dir.join("cache").join("pictures"));
    match http::Downloads::new(runtime, pictures.clone()) {
        Ok(downloads) => {
            turbocord_ui::Media::init(Arc::new(downloads.clone()), PICTURES, cx);
            files::init(downloads, cx);
            cache::follow(pictures, &hub, cx);
        }
        Err(e) => {
            eprintln!("TurboCord cannot use the network: {e:#}");
            return cx.quit();
        }
    }
    follow_developer_mode(&hub, cx);
    bridge::pump(changes, cx);
    // The connections died while the computer slept: no need to wait to notice.
    cx.on_system_wake(|cx| cx.core().network_changed()).detach();
    shell::window::show(cx, move |_| {
        // The new version draws its window: it works.
        if let Err(e) = installation.confirm() {
            tracing::warn!("cannot confirm the update: {e}");
        }
    });
    #[cfg(debug_assertions)]
    accounts::dev::log_in(cx);
    if let Some(mut raised) = raised {
        cx.spawn(async move |cx: &mut AsyncApp| {
            while raised.next().await.is_some() {
                cx.update(|cx| shell::window::show(cx, |_| ()));
            }
        })
        .detach();
    }
}

/// The log file only exists in developer mode.
fn follow_developer_mode(hub: &Entity<bridge::Hub>, cx: &mut App) {
    fn update(cx: &App) {
        let on = cx.core().read(|s| s.settings.developer_mode);
        start::logs::write_file(&cx.shared().data_dir, on);
    }
    update(cx);
    cx.subscribe(hub, |_, batch: &bridge::Batch, cx| {
        if batch.has(Change::Settings) {
            update(cx);
        }
    })
    .detach();
}
