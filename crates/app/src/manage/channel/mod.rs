//! The settings of a channel or of a category.

mod overview;
mod overwrites;
mod permissions;
mod tags;

pub use overwrites::{Access, private_overwrites};

use super::{invites, screen, screen::Source, webhooks};
use crate::{
    i18n::{Text, manage as t},
    menus,
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use turbocord_core::Key;
use turbocord_model::{ChannelKind, Permissions as P};
use turbocord_ui::icons::Glyph;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Overview,
    Permissions,
    Invites,
    Webhooks,
    Delete,
    DeleteCategory,
}

impl screen::Page for Page {
    fn key(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Permissions => "permissions",
            Self::Invites => "invites",
            Self::Webhooks => "webhooks",
            Self::Delete | Self::DeleteCategory => "delete",
        }
    }

    fn label(self) -> (Text, Glyph) {
        match self {
            Self::Overview => (t::OVERVIEW, Glyph::Info),
            Self::Permissions => (t::PERMISSIONS, Glyph::Shield),
            Self::Invites => (t::INVITES, Glyph::PersonAdd),
            Self::Webhooks => (t::WEBHOOKS, Glyph::Webhook),
            Self::Delete => (t::DELETE_CHANNEL, Glyph::Delete),
            Self::DeleteCategory => (t::DELETE_CATEGORY, Glyph::Delete),
        }
    }

    fn is_danger(self) -> bool {
        matches!(self, Self::Delete | Self::DeleteCategory)
    }
}

/// The pages someone with these permissions has something to do in.
fn pages(kind: ChannelKind, permissions: P) -> Vec<Vec<Page>> {
    let can = |p| permissions.contains(p);
    let category = kind == ChannelKind::Category;
    let page = |shown: bool, page| shown.then_some(page);
    let delete = if category { Page::DeleteCategory } else { Page::Delete };
    let sections = [
        vec![
            page(can(P::MANAGE_CHANNELS), Page::Overview),
            page(can(P::MANAGE_ROLES), Page::Permissions),
            page(can(P::MANAGE_CHANNELS) && !category, Page::Invites),
            page(can(P::MANAGE_WEBHOOKS) && !category && !kind.is_voice(), Page::Webhooks),
        ],
        vec![page(can(P::MANAGE_CHANNELS), delete)],
    ];
    let filled = sections.map(|pages| pages.into_iter().flatten().collect::<Vec<_>>());
    filled.into_iter().filter(|pages| !pages.is_empty()).collect()
}

/// Kind, name and what we may do.
fn known(channel: Key, cx: &App) -> Option<(ChannelKind, String, P)> {
    cx.core().read(|s| Some((s.channel(channel)?.kind, s.channel_name(channel), s.permissions(channel))))
}

/// Whether there is anything to change, for menus and buttons.
pub fn applies(channel: Key, cx: &App) -> bool {
    known(channel, cx).is_some_and(|(kind, _, permissions)| !kind.is_thread() && !pages(kind, permissions).is_empty())
}

pub fn open(channel: Key, page: Option<Page>, window: &mut Window, cx: &mut App) {
    let Some((kind, _, permissions)) = known(channel, cx) else { return };
    let all: Vec<_> = pages(kind, permissions).into_iter().flatten().collect();
    let Some(page) = page.filter(|p| all.contains(p)).or_else(|| all.first().copied()) else { return };
    let source = Source {
        sections: Rc::new(move |cx| {
            let Some((kind, name, permissions)) = known(channel, cx) else { return Vec::new() };
            let title = if kind == ChannelKind::Category { name } else { format!("#{name}") };
            let sections = pages(kind, permissions).into_iter().enumerate();
            sections.map(|(i, pages)| ((i == 0).then(|| title.clone().into()), pages)).collect()
        }),
        view: Rc::new(move |page, window, cx| view(channel, page, window, cx)),
    };
    screen::open(source, page, window, cx);
}

fn view(channel: Key, page: Page, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    let guild = cx.core().read(|s| s.guild_of(channel))?;
    Some(match page {
        Page::Overview => cx.new(|cx| overview::Overview::new(channel, window, cx)).into(),
        Page::Permissions => cx.new(|cx| permissions::ChannelPermissions::new(channel, guild, cx)).into(),
        Page::Invites => cx.new(|cx| invites::Invites::new(guild, Some(channel), window, cx)).into(),
        Page::Webhooks => cx.new(|cx| webhooks::Webhooks::new(guild, Some(channel), cx)).into(),
        Page::Delete | Page::DeleteCategory => {
            let (_, name, _) = known(channel, cx)?;
            menus::channel::delete(channel, &name, window, cx);
            return None;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{ChannelKind, P, Page, pages};

    #[test]
    fn only_what_is_allowed_is_shown() {
        let all = |kind, permissions| -> Vec<Page> { pages(kind, permissions).into_iter().flatten().collect() };
        assert!(all(ChannelKind::Text, P::SEND_MESSAGES).is_empty());
        assert_eq!(all(ChannelKind::Text, P::MANAGE_ROLES), [Page::Permissions]);
        assert_eq!(all(ChannelKind::Text, P::MANAGE_WEBHOOKS), [Page::Webhooks]);
        assert_eq!(all(ChannelKind::Category, P::all()), [Page::Overview, Page::Permissions, Page::DeleteCategory]);
        assert_eq!(all(ChannelKind::Forum, P::all()).len(), 5);
    }
}
