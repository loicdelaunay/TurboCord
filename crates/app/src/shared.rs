//! What every part of the window needs: the core, and a way to run its actions.

use crate::{bridge::Hub, i18n::Translate, overlay::Overlays, shell::Shell};
use gpui_kit::{AnyWindowHandle, App, AsyncApp, Entity, Global, SharedString, WeakEntity, Window};
use std::{future::Future, path::Path, sync::Arc};
use turbocord_core::Core;

pub struct Shared {
    pub core: Core,
    pub hub: Entity<Hub>,
    pub data_dir: Arc<Path>,
    /// Absent while there is no window.
    pub window: Option<Main>,
}

/// The parts of the open window that others talk to.
#[derive(Clone)]
pub struct Main {
    pub handle: AnyWindowHandle,
    pub shell: WeakEntity<Shell>,
    pub overlays: Entity<Overlays>,
}

impl Global for Shared {}

pub trait AppExt {
    fn shared(&self) -> &Shared;

    /// Cheap to clone. Never hold [`Core::read`] while calling anything else.
    fn core(&self) -> &Core {
        &self.shared().core
    }

    fn hub(&self) -> Entity<Hub> {
        self.shared().hub.clone()
    }
}

impl AppExt for App {
    fn shared(&self) -> &Shared {
        self.global()
    }
}

/// Runs an action, then `done` with what it gives. A failure is told to the user.
pub fn act_then<T, F>(cx: &mut App, action: impl FnOnce(Core) -> F, done: impl FnOnce(T, &mut App) + 'static)
where
    T: 'static,
    F: Future<Output = turbocord_core::Result<T>> + 'static,
{
    let action = action(cx.core().clone());
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = action.await;
        cx.update(|cx| match result {
            Ok(value) => done(value, cx),
            Err(e) => {
                let text = crate::errors::describe(&e, cx.lang());
                crate::overlay::toast(text, cx);
            }
        });
    })
    .detach();
}

/// Same as [`act_then`] when nothing follows.
pub fn act<T, F>(cx: &mut App, action: impl FnOnce(Core) -> F)
where
    T: 'static,
    F: Future<Output = turbocord_core::Result<T>> + 'static,
{
    act_then(cx, action, |_, _| ());
}

/// Same as [`act`], confirming with a message once it is done.
pub fn act_and_say<T, F>(cx: &mut App, said: SharedString, action: impl FnOnce(Core) -> F)
where
    T: 'static,
    F: Future<Output = turbocord_core::Result<T>> + 'static,
{
    act_then(cx, action, |_, cx| crate::overlay::toast(said, cx));
}

/// Does something with the window, from where only the application is at hand.
pub fn with_window(cx: &mut App, f: impl FnOnce(&mut Window, &mut App) + 'static) {
    let Some(handle) = cx.shared().window.as_ref().map(|w| w.handle) else { return };
    // Later: the window may be the one being updated right now.
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, cx| f(window, cx));
    });
}

pub fn copy(text: impl Into<String>, cx: &mut App) {
    crate::clipboard::text_was_copied();
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.into()));
    crate::overlay::toast(cx.t(crate::i18n::common::COPIED), cx);
}

/// Runs something on the network runtime, which the clients of the web need. It
/// goes on when nobody waits for it any more.
pub fn on_network<T, F>(cx: &App, work: F) -> impl Future<Output = anyhow::Result<T>> + use<T, F>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let running = cx.core().runtime().spawn(work);
    async move { Ok(running.await?) }
}

/// Waits on the timer of the network runtime, from any executor.
pub async fn sleep(core: &Core, duration: std::time::Duration) {
    let _ = core.runtime().spawn(async move { tokio::time::sleep(duration).await }).await;
}
