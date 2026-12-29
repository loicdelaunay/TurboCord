//! A window for tests, with a core that knows nobody. Nothing is drawn nor sent.

use crate::{
    bridge::Hub,
    look,
    overlay::Overlays,
    shared::{Main, Shared},
};
use gpui_kit::{prelude::*, *};
use std::{cell::RefCell, sync::Arc};
use turbocord_core::{Core, CoreConfig, MemoryStore, NoHooks};

/// The page, under what opens over it.
pub struct Stage {
    pub page: Option<AnyView>,
    overlays: Entity<Overlays>,
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().children(self.page.clone()).child(self.overlays.clone())
    }
}

struct Folder(#[expect(dead_code, reason = "removed with the application")] tempfile::TempDir);
impl Global for Folder {}

type Waiting = Box<dyn FnOnce(&mut Window, &mut App)>;

thread_local! {
    /// Frames come from a screen, and nothing public stands for it in the tests of GPUI.
    static WAITING: RefCell<Vec<Waiting>> = RefCell::default();
}

pub fn on_next_frames(run: impl FnOnce(&mut Window, &mut App) + 'static) {
    WAITING.with_borrow_mut(|w| w.push(Box::new(run)));
}

/// Draws what changed, then runs what waited for that.
pub fn frames(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let waiting = WAITING.take();
    cx.update(|window, cx| waiting.into_iter().for_each(|run| run(window, cx)));
    cx.run_until_parked();
}

pub fn window(cx: &mut TestAppContext) -> &mut VisualTestContext {
    cx.update(|cx| {
        let folder = tempfile::tempdir().expect("a folder");
        let config = CoreConfig { secrets: Arc::new(MemoryStore::default()), ..CoreConfig::new(folder.path(), "en") };
        let (core, _) = futures::executor::block_on(Core::start(config, Arc::new(NoHooks))).expect("a core");
        let hub = cx.new(|_| Hub);
        cx.set_global(Shared { core, hub, data_dir: folder.path().into(), window: None });
        look::init(turbocord_theme::Library::load(&folder.path().join("themes")), cx);
        let nothing = gpui_kit::http_client::FakeHttpClient::with_404_response();
        turbocord_ui::Media::init(nothing, 1 << 20, look::animate(cx), cx);
        cx.set_global(Folder(folder));
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let overlays = cx.new(|_| Overlays::default());
        cx.global_mut::<Shared>().window =
            Some(Main { handle: window.window_handle(), shell: WeakEntity::new_invalid(), overlays: overlays.clone() });
        Stage { page: None, overlays }
    });
    cx.run_until_parked();
    cx
}

pub fn click(at: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}
