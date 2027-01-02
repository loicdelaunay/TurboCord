#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! TurboCord's window: what `turbocord-core` knows, drawn with `turbocord-ui`.
//!
//! - `start`: arguments, folders, single instance, updates;
//! - `shared`, `bridge`: reaching the core, and hearing from it;
//! - `look`, `i18n`, `format`, `keys`: how everything looks, reads and is typed;
//! - `shell`: the parts around the messages; `chat`: the messages themselves;
//! - `plugins`, `updates`, `background`: extensions, new versions, and what goes on
//!   without a window;
//! - `player`: what plays on this computer;
//! - `voice`: the key held to talk, and a computer awake during a call;
//! - `translate`: translations, made on this computer;
//! - `dev`: what the developer mode adds;
//! - `menus`, `dialogs`, `popups`, `settings`, `pages`, `accounts`: one file for each.

mod accounts;
mod arrival;
mod assets;
mod background;
mod bridge;
mod cache;
mod calls;
mod chat;
mod clipboard;
mod dev;
mod dialogs;
mod errors;
mod files;
mod flair;
mod format;
mod games;
mod graphics;
mod http;
mod i18n;
mod images;
mod interactions;
mod interface;
mod keys;
mod lighten;
mod look;
mod lookup;
mod manage;
mod menus;
mod net;
mod notes;
mod notices;
mod overlay;
mod pages;
mod people;
mod player;
mod plugins;
mod popups;
mod settings;
mod shared;
mod shell;
mod signals;
mod speech;
mod start;
#[cfg(test)]
mod testing;
mod themes;
mod translate;
mod updates;
mod voice;

use futures::StreamExt;
use gpui_kit::{prelude::*, *};
use shared::{AppExt, Shared};
use start::{args::Args, single::Launch};
use std::{
    cell::RefCell,
    ffi::OsString,
    path::Path,
    process::ExitCode,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use turbocord_core::{Change, ChangeReceiver, Core, CoreConfig};
use turbocord_update::Installation;

/// Decoded pictures kept in memory.
const PICTURES: usize = 48 << 20;

fn main() -> ExitCode {
    // Decoding the video of a stranger, and compiling a plugin, happen in processes of their own,
    // which this may be.
    turbocord_core::video::run_decoder();
    turbocord_plugin_host::run_compiler();
    background::share_free_memory();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let hidden = match Args::parse(&args) {
        Args::Run => false,
        Args::Hidden => true,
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
    };
    start::logs::init();
    match launch(&args, hidden) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("TurboCord cannot start: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn launch(args: &[OsString], hidden: bool) -> anyhow::Result<()> {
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
    #[cfg_attr(not(debug_assertions), expect(unused_mut, reason = "only developers change it"))]
    let mut config = CoreConfig::new(&*data_dir, i18n::system_locale());
    #[cfg(debug_assertions)]
    {
        accounts::dev::microphone(&mut config);
        accounts::dev::camera(&mut config);
    }
    let (bridge, mail) = plugins::start(&data_dir, i18n::choose(Default::default(), &i18n::system_locale()));
    let (core, changes) = futures::executor::block_on(Core::start(config, bridge.clone()))?;
    let raised = instance.as_mut().map(|i| std::mem::replace(&mut i.raised, futures::channel::mpsc::unbounded().1));
    let restart = Arc::<AtomicBool>::default();
    let end = Ending {
        core: core.clone(),
        installation: installation.clone(),
        args: args.to_vec(),
        restart: restart.clone(),
        instance,
    };
    let end = Rc::new(RefCell::new(Some(end)));
    let quitting = end.clone();
    let application = gpui_kit::application()
        .with_assets(turbocord_ui::icons::Assets(assets::Own))
        // The window can close without us: `background` decides when to quit.
        .with_quit_mode(QuitMode::Explicit);
    let application = if hidden { application.with_windowing(WindowingRequest::Headless) } else { application };
    // On macOS, opening the application again comes here rather than to a second one.
    application.on_reopen(|cx| shell::window::show(cx, |_| ()));
    application.run(move |cx| {
        if cfg!(target_os = "macos") {
            // The system ends the process there, without coming back from `run`.
            cx.on_app_quit(move |_| {
                let end = quitting.take();
                // Once everything else that waits for this moment was called.
                async move { end.into_iter().for_each(Ending::finish) }
            })
            .detach();
        }
        run(core, changes, data_dir, installation, raised, (bridge, mail), restart, hidden, cx);
    });
    end.take().into_iter().for_each(Ending::finish);
    Ok(())
}

/// What is left to do once the application quits.
struct Ending {
    core: Core,
    installation: Installation,
    args: Vec<OsString>,
    /// The user wants the new version now.
    restart: Arc<AtomicBool>,
    instance: Option<start::single::Instance>,
}

impl Ending {
    fn finish(self) {
        // Read states and drafts still have to leave.
        futures::executor::block_on(self.core.shutdown());
        let instance = self.instance;
        if self.restart.load(Ordering::Acquire) {
            start::update::on_start(&self.installation, &self.args, || drop(instance));
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "called once, with everything made before the window")]
fn run(
    core: Core,
    changes: ChangeReceiver,
    data_dir: Arc<Path>,
    installation: Installation,
    raised: Option<futures::channel::mpsc::UnboundedReceiver<()>>,
    (bridge, mail): (Arc<plugins::Bridge>, Arc<plugins::Mail>),
    restart: Arc<AtomicBool>,
    hidden: bool,
    cx: &mut App,
) {
    cx.set_app_identity(shell::window::APP_ID, "TurboCord");
    let themes = turbocord_theme::Library::load(&data_dir.join("themes"));
    let hub = cx.new(|_| bridge::Hub);
    let cache = data_dir.join("cache");
    cx.set_global(Shared { core, hub: hub.clone(), data_dir, window: None });
    look::init(themes, cx);
    keys::init(cx);
    interactions::init(cx);
    themes::follow_accent(cx);
    let pictures = cache::Cache::new(cx.shared().data_dir.join("cache").join("pictures"));
    match http::Downloads::new(cx.core(), pictures.clone()) {
        Ok(downloads) => {
            turbocord_ui::Media::init(Arc::new(downloads.clone()), PICTURES, look::animate(cx), cx);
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
    plugins::init(&bridge, mail, cx);
    updates::init(installation.clone(), restart, &cache, cx);
    translate::init(cx);
    background::init(hidden, cx);
    voice::init(cx);
    games::init(cx);
    speech::init(cx);
    lighten::init(cx);
    notes::init(cx);
    dialogs::switcher::twice::init(cx);
    calls::init_previews(cx);
    // The new version draws its window, or runs without one: it works.
    let confirm = move |_: &mut App| {
        if let Err(e) = installation.confirm() {
            tracing::warn!("cannot confirm the update: {e}");
        }
    };
    if hidden {
        confirm(cx);
    } else {
        shell::window::show(cx, confirm);
    }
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
