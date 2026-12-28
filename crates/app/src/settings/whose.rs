//! Which of our accounts a page is about, when there are several.

use crate::{
    i18n::{Translate, account as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use turbocord_core::InstanceId;
use turbocord_ui::{UiExt, controls::chip, icons::Glyph, page::EmptyState};

/// Kept from one page to the next.
#[derive(Default)]
struct Chosen(Option<InstanceId>);

impl Global for Chosen {}

/// The account chosen, else that of the place on screen.
pub fn account(cx: &mut App) -> Option<InstanceId> {
    let chosen = cx.default_global::<Chosen>().0;
    cx.core().read(|s| chosen.filter(|id| s.instance(*id).is_some()).or_else(|| crate::shell::account(s)))
}

pub fn choose(account: InstanceId, cx: &mut App) {
    cx.default_global::<Chosen>().0 = Some(account);
}

pub fn is_official(account: InstanceId, cx: &App) -> bool {
    cx.core().read(|s| s.instance(account).is_some_and(|i| i.config.endpoints.quirks.official))
}

/// The accounts, to go from one to another. Nothing when there is only one.
pub fn picker<T: 'static>(
    current: Option<InstanceId>,
    cx: &mut Context<T>,
    chosen: impl Fn(&mut T, InstanceId, &mut Window, &mut Context<T>) + Clone + 'static,
) -> Option<Div> {
    let known: Vec<_> = cx.core().read(|s| {
        let named =
            |i: &turbocord_core::state::Instance| (i.id(), format!("{} · {}", i.me.display_name(), i.config.name));
        s.instances.iter().map(named).collect()
    });
    if known.len() < 2 {
        return None;
    }
    let gap = cx.ui().metrics().gap;
    let chips = known.into_iter().map(|(id, name)| {
        let chosen = chosen.clone();
        chip(
            ("account", id.0 as usize),
            name,
            Some(id) == current,
            cx.listener(move |this, _, window, cx| {
                choose(id, cx);
                chosen(this, id, window, cx);
                cx.notify();
            }),
        )
    });
    let chips: Vec<_> = chips.collect();
    Some(div().flex().flex_wrap().gap(px(gap)).children(chips))
}

/// Without any account, there is nothing to show.
pub fn none(cx: &App) -> AnyElement {
    EmptyState::new(Glyph::Person, cx.t(t::NO_ACCOUNT)).into_any_element()
}
