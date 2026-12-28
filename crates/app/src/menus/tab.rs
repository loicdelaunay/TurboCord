use crate::{
    i18n::{Translate, menus as t, shell},
    overlay,
    shared::AppExt,
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::{Location, TabId};
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

pub fn open(tab: TabId, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| {
        let (pinned, others, reopen) = cx.core().read(|s| {
            let tabs = s.tabs();
            let others = tabs.list().iter().any(|t| t.id != tab && !t.pinned);
            (tabs.get(tab).is_some_and(|t| t.pinned), others, tabs.can_reopen())
        });
        vec![
            MenuEntry::new(cx.t(if pinned { t::UNPIN_TAB } else { t::PIN_TAB }), move |_, cx| {
                cx.core().tabs(|t| t.set_pinned(tab, !pinned));
            })
            .icon(Glyph::Pin),
            MenuEntry::new(cx.t(t::DUPLICATE_TAB), move |_, cx| _ = cx.core().tabs(|t| t.duplicate(tab)))
                .icon(Glyph::Copy),
            MenuEntry::new(cx.t(t::CLOSE_TAB), move |_, cx| cx.core().tabs(|t| t.close(tab)))
                .icon(Glyph::Close)
                .detail(cx.t(t::KEY_CLOSE))
                .separated(),
            MenuEntry::new(cx.t(t::CLOSE_OTHERS), move |_, cx| cx.core().tabs(|t| t.close_others(tab)))
                .disabled(!others),
            MenuEntry::new(cx.t(t::REOPEN_TAB), |_, cx| _ = cx.core().tabs(|t| t.reopen()))
                .icon(Glyph::Undo)
                .detail(cx.t(t::KEY_REOPEN))
                .disabled(!reopen)
                .separated(),
        ]
    });
}

/// Every open tab, for when they do not all fit.
pub fn open_list(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, |_, cx| {
        let friends = cx.t(shell::FRIENDS);
        let tabs: Vec<_> = cx.core().read(|s| {
            let active = s.tabs().active().id;
            let title = |tab: &turbocord_core::Tab| match &tab.location {
                Location::Friends => friends.to_string(),
                _ => tab.title.clone(),
            };
            s.tabs().list().iter().map(|tab| (tab.id, title(tab), tab.id == active)).collect()
        });
        tabs.into_iter()
            .map(|(id, title, active)| {
                MenuEntry::new(title, move |_, cx| cx.core().tabs(|t| t.activate(id))).checked(active)
            })
            .collect()
    });
}
