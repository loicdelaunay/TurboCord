use crate::{
    i18n::{Translate, menus as t, people, shell},
    overlay,
    shared::AppExt,
};
use gpui_kit::{App, Pixels, Point, Window};
use turbocord_core::{Location, PaneId, Side, TabId};
use turbocord_ui::{icons::Glyph, overlay::MenuEntry};

pub fn open(tab: TabId, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| {
        // The menu can be the one of a tab that just closed.
        let known = cx.core().read(|s| {
            let tabs = s.tabs();
            let (pane, shown) = (tabs.pane_of(tab)?, tabs.get(tab)?);
            let others = tabs.pane(pane)?.list().iter().any(|t| t.id != tab && !t.pinned);
            Some((pane, shown.location.clone(), shown.pinned, others, tabs.other_pane(pane), tabs.can_reopen()))
        });
        let Some((pane, location, pinned, others, other, reopen)) = known else { return Vec::new() };
        let split = |label, side: Side, glyph: Glyph| {
            let entry = MenuEntry::new(cx.t(label), move |_, cx| {
                cx.core().tabs(|t| _ = t.split_tab(tab, pane, side, true));
            });
            entry.icon(glyph).disabled(crate::shell::may_split(side, cx).is_err())
        };
        let mut panes = vec![
            super::open_beside(location, cx).separated(),
            split(t::SPLIT_RIGHT, Side::Right, Glyph::SplitRight),
            split(t::SPLIT_DOWN, Side::Bottom, Glyph::SplitDown),
        ];
        if let Some(other) = other {
            let to_other = MenuEntry::new(cx.t(t::MOVE_TO_OTHER), move |_, cx| {
                cx.core().tabs(|t| _ = t.move_tab(tab, other, usize::MAX, false));
            });
            panes.push(to_other.icon(Glyph::ArrowForward));
        }
        let close_pane = other.map(|_| {
            MenuEntry::new(cx.t(t::CLOSE_PANE), move |_, cx| cx.core().tabs(|t| t.close_pane(pane)))
                .icon(Glyph::Close)
                .detail(cx.t(t::KEY_CLOSE_PANE))
        });
        let mut entries = vec![
            MenuEntry::new(cx.t(if pinned { t::UNPIN_TAB } else { t::PIN_TAB }), move |_, cx| {
                cx.core().tabs(|t| t.set_pinned(tab, !pinned));
            })
            .icon(Glyph::Pin),
            MenuEntry::new(cx.t(t::DUPLICATE_TAB), move |_, cx| _ = cx.core().tabs(|t| t.duplicate(tab)))
                .icon(Glyph::Copy),
        ];
        entries.extend(panes);
        entries.extend([
            MenuEntry::new(cx.t(t::CLOSE_TAB), move |_, cx| cx.core().tabs(|t| t.close(tab)))
                .icon(Glyph::Close)
                .detail(cx.t(t::KEY_CLOSE))
                .separated(),
            MenuEntry::new(cx.t(t::CLOSE_OTHERS), move |_, cx| cx.core().tabs(|t| t.close_others(tab)))
                .disabled(!others),
        ]);
        entries.extend(close_pane);
        entries.push(
            MenuEntry::new(cx.t(t::REOPEN_TAB), |_, cx| _ = cx.core().tabs(|t| t.reopen()))
                .icon(Glyph::Undo)
                .detail(cx.t(t::KEY_REOPEN))
                .disabled(!reopen)
                .separated(),
        );
        entries
    });
}

/// Every tab of a pane, for when they do not all fit.
pub fn open_list(pane: PaneId, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    overlay::menu(at, window, cx, move |_, cx| {
        let (friends, requests) = (cx.t(shell::FRIENDS), cx.t(people::REQUESTS));
        let tabs: Vec<_> = cx.core().read(|s| {
            let Some(pane) = s.tabs().pane(pane) else { return Vec::new() };
            let active = pane.active().id;
            let title = |tab: &turbocord_core::Tab| match &tab.location {
                Location::Friends => friends.to_string(),
                page if page.is_requests() => requests.to_string(),
                _ => tab.title.clone(),
            };
            pane.list().iter().map(|tab| (tab.id, title(tab), tab.id == active)).collect()
        });
        tabs.into_iter()
            .map(|(id, title, active)| {
                MenuEntry::new(title, move |_, cx| cx.core().tabs(|t| t.activate(id))).checked(active)
            })
            .collect()
    });
}
