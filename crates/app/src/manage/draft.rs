//! Changes that wait to be saved, with Discord's bar at the bottom of the window.

use crate::{
    errors,
    i18n::{Translate, common, manage as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::future::Future;
use turbocord_core::Core;
use turbocord_ui::{
    UiExt,
    controls::{Emphasis, button},
    theme::{ColorRole, Type, TypeExt, color},
};

/// The page with unsaved changes, if there is one.
#[derive(Default)]
struct Unsaved {
    page: Option<AnyWeakEntity>,
    /// Someone tried to leave: the bar turns red.
    insists: bool,
}

impl Global for Unsaved {}

/// Whether unsaved changes keep the user here. The bar then draws attention.
pub fn keeps(window: &mut Window, cx: &mut App) -> bool {
    let unsaved = cx.default_global::<Unsaved>();
    let waits = unsaved.page.as_ref().is_some_and(AnyWeakEntity::is_upgradable);
    unsaved.insists = waits;
    if waits {
        window.refresh();
    }
    waits
}

pub fn forget(cx: &mut App) {
    *cx.default_global() = Unsaved::default();
}

/// The state of a page that is saved as a whole.
#[derive(Default)]
pub struct Draft {
    pub busy: bool,
    pub error: Option<SharedString>,
}

/// A page with a [`Draft`].
pub trait Drafted: Sized + 'static {
    fn draft(&mut self) -> &mut Draft;
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>);
    /// Goes back to what the server has.
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

/// Runs what saves a page, then `done`. The error is shown in the bar.
pub fn run<P: Drafted, T: 'static, F>(
    page: &mut P,
    window: &mut Window,
    cx: &mut Context<P>,
    action: impl FnOnce(Core) -> F,
    done: impl FnOnce(&mut P, T, &mut Window, &mut Context<P>) + 'static,
) where
    F: Future<Output = turbocord_core::Result<T>> + 'static,
{
    if page.draft().busy {
        return;
    }
    *page.draft() = Draft { busy: true, error: None };
    let action = action(cx.core().clone());
    cx.spawn_in(window, async move |this, cx| {
        let result = action.await;
        let _ = this.update_in(cx, |this, window, cx| {
            this.draft().busy = false;
            match result {
                Ok(value) => done(this, value, window, cx),
                Err(e) => this.draft().error = Some(errors::describe(&e, cx.lang())),
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

/// The bar of a page, while `dirty`. Give it as a child of the page, anywhere.
pub fn bar<P: Drafted>(page: &mut P, dirty: bool, window: &Window, cx: &mut Context<P>) -> Option<AnyElement> {
    let me = cx.entity().downgrade().into();
    let unsaved = cx.default_global::<Unsaved>();
    if !dirty {
        page.draft().error = None;
        if unsaved.page.as_ref() == Some(&me) {
            *unsaved = Unsaved::default();
        }
        return None;
    }
    unsaved.page = Some(me);
    let insists = unsaved.insists;
    let Draft { busy, error } = page.draft();
    let (busy, failed, text) = (*busy, error.is_some(), error.clone());
    let text = text.unwrap_or_else(|| cx.t(t::UNSAVED));
    let (container, content) = if insists || failed {
        (ColorRole::ERROR_CONTAINER, ColorRole::ON_ERROR_CONTAINER)
    } else {
        (ColorRole::SURFACE_CONTAINER_HIGHEST, ColorRole::ON_SURFACE)
    };
    let m = *cx.ui().metrics();
    let size = window.bounds().size;
    // The middle of the content, to the right of the categories.
    let nav = if size.width < px(700.0) { px(0.0) } else { px(m.sidebar_width) };
    let room = size.width - nav;
    let width = room.min(px(760.0)) - px(m.padding * 2.0);
    let at = point(nav + room / 2.0, size.height - px(m.padding));
    let bar = div()
        .id("unsaved")
        .occlude()
        .flex()
        .items_center()
        .w(width)
        .min_h(px(52.0))
        .pl(px(20.0))
        .pr(px(10.0))
        .py(px(8.0))
        .gap(px(m.gap))
        .rounded(cx.ui().radius(16.0))
        .shadow_lg()
        .bg(color(container))
        .text_color(color(content))
        .type_scale(Type::Label)
        .child(div().flex_1().min_w_0().child(text))
        .child(
            button("reset", cx.t(t::RESET), Emphasis::Text, cx)
                // Its usual colour is meant for surfaces, and cannot be read on red.
                .when(insists || failed, |b| b.text_color(color(content)))
                .disabled(busy)
                .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx))),
        )
        .child(
            button("save", cx.t(common::SAVE), Emphasis::Filled, cx)
                .disabled(busy)
                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
        );
    let bar = anchored().position(at).anchor(Anchor::BottomCenter).child(bar);
    Some(deferred(bar).with_priority(1).into_any_element())
}
