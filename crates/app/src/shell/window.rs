//! The only window: opened at the start, and again when it was closed.

use super::Shell;
use crate::{
    interface, look,
    overlay::Overlays,
    shared::{AppExt, Main, Shared},
};
use gpui_kit::{prelude::*, *};

/// Registered name of the application, which desktops use to find its icon.
pub const APP_ID: &str = "io.github.loicdelaunay.TurboCord";

/// Shows the window, opening it when there is none. `ready` runs once it is on screen.
pub fn show(cx: &mut App, ready: impl FnOnce(&mut App) + 'static) {
    if let Some(window) = cx.shared().window.clone() {
        let _ = window.handle.update(cx, |_, window, _| window.activate_window());
        return ready(cx);
    }
    crate::background::with_display(cx, |cx| open(cx, ready));
}

fn open(cx: &mut App, ready: impl FnOnce(&mut App) + 'static) {
    if cx.shared().window.is_some() {
        return ready(cx);
    }
    let screens: Vec<_> = cx.displays().iter().map(|d| d.visible_bounds()).collect();
    let bare = super::chrome::decide(&cx.core().read(|s| s.settings.clone()));
    let frame = interface::frame(bare);
    let saved = interface::read(cx.core()).window.and_then(|w| w.restore(&screens, frame));
    let bounds =
        saved.unwrap_or_else(|| interface::first_place(cx.primary_display().map(|d| d.visible_bounds()), frame));
    let options = WindowOptions {
        window_bounds: Some(bounds),
        titlebar: Some(TitlebarOptions {
            title: Some("TurboCord".into()),
            appears_transparent: bare && super::chrome::AVAILABLE,
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        window_min_size: Some(size(px(320.0), px(320.0))),
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        let overlays = cx.new(|_| Overlays::default());
        cx.global_mut::<Shared>().window =
            Some(Main { handle: window.window_handle(), shell: WeakEntity::new_invalid(), overlays: overlays.clone() });
        look::apply(window, cx);
        window.on_window_should_close(cx, |window, cx| {
            remember(window, cx);
            let shell = cx.shared().window.as_ref().map(|main| main.shell.clone());
            let closes = crate::background::closing(window, cx);
            // A page with a view of the system has to go before the window that holds it.
            if let Some(shell) = shell.filter(|_| closes) {
                let _ = shell.update(cx, |shell, _| shell.page = None);
            }
            closes
        });
        let shell = cx.new(|cx| Shell::new(overlays, window, cx));
        if let Some(main) = &mut cx.global_mut::<Shared>().window {
            main.shell = shell.downgrade();
        }
        window.on_next_frame(|_, cx| {
            crate::background::seen(cx);
            ready(cx);
        });
        shell
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Err(e) = opened.await {
            tracing::error!("cannot open the window: {e:#}");
            eprintln!("TurboCord cannot open its window: {e:#}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

/// Keeps the position of the window for the next start.
pub fn remember(window: &Window, cx: &App) {
    let bounds = window.window_bounds();
    interface::update(cx, |i| i.window = Some(bounds.into()));
}
