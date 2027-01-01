//! The settings of a guild, with the categories of Discord.

mod audit;
mod bans;
mod delete;
mod emojis;
mod members;
mod overview;
mod role;
mod roles;
mod safety;
mod sounds;
mod stickers;

pub use delete::{delete, give, transfer};
pub use roles::is_editable as is_editable_role;

use super::{draft, invites, screen, screen::Source, webhooks};
use crate::{
    i18n::{Text, Translate, live, manage as t},
    shared::AppExt,
};
use gpui_kit::{prelude::*, *};
use std::{cell::Cell, rc::Rc};
use turbocord_core::{Key, Snowflake};
use turbocord_model::Permissions as P;
use turbocord_ui::icons::Glyph;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Overview,
    Emojis,
    Stickers,
    Sounds,
    Members,
    Roles,
    Invites,
    Webhooks,
    Safety,
    Audit,
    Bans,
    Delete,
}

impl screen::Page for Page {
    fn key(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Emojis => "emojis",
            Self::Stickers => "stickers",
            Self::Sounds => "sounds",
            Self::Members => "members",
            Self::Roles => "roles",
            Self::Invites => "invites",
            Self::Webhooks => "webhooks",
            Self::Safety => "safety",
            Self::Audit => "audit",
            Self::Bans => "bans",
            Self::Delete => "delete",
        }
    }

    fn label(self) -> (Text, Glyph) {
        match self {
            Self::Overview => (t::OVERVIEW, Glyph::Info),
            Self::Emojis => (t::EMOJIS, Glyph::Emoji),
            Self::Stickers => (t::STICKERS, Glyph::Sticker),
            Self::Sounds => (live::SOUNDS, Glyph::Soundboard),
            Self::Members => (t::MEMBERS, Glyph::Members),
            Self::Roles => (t::ROLES, Glyph::Badge),
            Self::Invites => (t::INVITES, Glyph::PersonAdd),
            Self::Webhooks => (t::WEBHOOKS, Glyph::Webhook),
            Self::Safety => (t::SAFETY, Glyph::Shield),
            Self::Audit => (t::AUDIT, Glyph::History),
            Self::Bans => (t::BANS, Glyph::Gavel),
            Self::Delete => (t::DELETE_GUILD, Glyph::Delete),
        }
    }

    fn fills(self) -> bool {
        matches!(self, Self::Members | Self::Audit | Self::Bans)
    }

    fn is_danger(self) -> bool {
        self == Self::Delete
    }
}

/// What takes someone to the member page, as on the server.
const MANAGES_MEMBERS: P =
    P::MANAGE_ROLES.union(P::MANAGE_NICKNAMES).union(P::KICK_MEMBERS).union(P::BAN_MEMBERS).union(P::MODERATE_MEMBERS);

/// Ours, in the whole guild.
pub fn permissions(guild: Key, cx: &App) -> P {
    cx.core().read(|s| {
        let found = s.instance(guild.instance).and_then(|i| Some(i.guilds.get(&guild.id)?.base_permissions(i.me.id)));
        found.unwrap_or(P::empty())
    })
}

pub fn owns(guild: Key, cx: &App) -> bool {
    cx.core().read(|s| {
        let me = s.instance(guild.instance).map(|i| i.me.id);
        me.is_some() && s.guild(guild).and_then(|g| g.info.owner_id) == me
    })
}

pub fn is_official(guild: Key, cx: &App) -> bool {
    cx.core().read(|s| s.instance(guild.instance).is_some_and(|i| i.config.endpoints.quirks.official))
}

/// The pages someone with these permissions has something to do in.
fn pages(permissions: P, owns: bool, sounds: bool) -> Vec<(Option<Text>, Vec<Page>)> {
    let can = |p| permissions.contains(p);
    let page = |shown: bool, page| shown.then_some(page);
    let expressions = permissions.intersects(P::MANAGE_EXPRESSIONS | P::CREATE_EXPRESSIONS);
    let sections = [
        (None, vec![page(can(P::MANAGE_GUILD), Page::Overview)]),
        (
            Some(t::EXPRESSIONS),
            vec![
                page(expressions, Page::Emojis),
                page(expressions, Page::Stickers),
                page(expressions && sounds, Page::Sounds),
            ],
        ),
        (
            Some(t::PEOPLE),
            vec![
                page(permissions.intersects(MANAGES_MEMBERS.union(P::MANAGE_GUILD)), Page::Members),
                page(can(P::MANAGE_ROLES), Page::Roles),
                page(can(P::MANAGE_GUILD), Page::Invites),
            ],
        ),
        (Some(t::APPS), vec![page(can(P::MANAGE_WEBHOOKS), Page::Webhooks)]),
        (
            Some(t::MODERATION),
            vec![
                page(can(P::MANAGE_GUILD), Page::Safety),
                page(can(P::VIEW_AUDIT_LOG), Page::Audit),
                page(can(P::BAN_MEMBERS), Page::Bans),
            ],
        ),
        (None, vec![page(owns, Page::Delete)]),
    ];
    let filled = sections.map(|(title, pages)| (title, pages.into_iter().flatten().collect::<Vec<_>>()));
    filled.into_iter().filter(|(_, pages)| !pages.is_empty()).collect()
}

/// Whether there is anything to manage, for the entry of the menu.
pub fn applies(guild: Key, cx: &App) -> bool {
    !pages(permissions(guild, cx), owns(guild, cx), false).is_empty()
}

pub fn open(guild: Key, page: Option<Page>, window: &mut Window, cx: &mut App) {
    let shown = pages(permissions(guild, cx), owns(guild, cx), sounds::applies(guild, cx));
    let all: Vec<_> = shown.iter().flat_map(|(_, pages)| pages.clone()).collect();
    let Some(page) = page.filter(|p| all.contains(p)).or_else(|| all.first().copied()) else { return };
    show(guild, page, None, window, cx);
}

/// `ready` is the content of the first page, when it is not the usual one.
fn show(guild: Key, page: Page, ready: Option<AnyView>, window: &mut Window, cx: &mut App) {
    let ready = Cell::new(ready);
    let source = Source {
        sections: Rc::new(move |cx| {
            let name = cx.core().read(|s| s.guild(guild).map(|g| g.info.name.clone()));
            // The name of the guild is the title of its first section, as on Discord.
            let Some(name) = name else { return Vec::new() };
            let sounds = sounds::applies(guild, cx);
            let sections = pages(permissions(guild, cx), owns(guild, cx), sounds).into_iter().enumerate();
            sections
                .map(|(i, (title, pages))| match title {
                    Some(title) => (Some(cx.t(title)), pages),
                    None => ((i == 0).then(|| name.clone().into()), pages),
                })
                .collect()
        }),
        view: Rc::new(move |page, window, cx| ready.take().or_else(|| view(guild, page, window, cx))),
    };
    screen::open(source, page, window, cx);
}

/// The settings on the page of one role.
pub fn open_role(guild: Key, role: Snowflake, window: &mut Window, cx: &mut App) {
    if draft::keeps(window, cx) {
        return;
    }
    let roles = cx.new(|cx| {
        let mut roles = roles::Roles::new(guild, window, cx);
        roles.edit(role, window, cx);
        roles
    });
    show(guild, Page::Roles, Some(roles.into()), window, cx);
}

fn view(guild: Key, page: Page, window: &mut Window, cx: &mut App) -> Option<AnyView> {
    Some(match page {
        Page::Overview => cx.new(|cx| overview::Overview::new(guild, window, cx)).into(),
        Page::Emojis => cx.new(|cx| emojis::Emojis::new(guild, cx)).into(),
        Page::Stickers => cx.new(|cx| stickers::Stickers::new(guild, cx)).into(),
        Page::Sounds => cx.new(|cx| sounds::Sounds::new(guild, cx)).into(),
        Page::Members => cx.new(|cx| members::Members::new(guild, window, cx)).into(),
        Page::Roles => cx.new(|cx| roles::Roles::new(guild, window, cx)).into(),
        Page::Invites => cx.new(|cx| invites::Invites::new(guild, None, cx)).into(),
        Page::Webhooks => cx.new(|cx| webhooks::Webhooks::new(guild, None, cx)).into(),
        Page::Safety => cx.new(|cx| safety::Safety::new(guild, cx)).into(),
        Page::Audit => cx.new(|cx| audit::Audit::new(guild, cx)).into(),
        Page::Bans => cx.new(|cx| bans::Bans::new(guild, window, cx)).into(),
        Page::Delete => {
            delete(guild, window, cx);
            return None;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{P, Page, pages};

    #[test]
    fn only_what_is_allowed_is_shown() {
        let all = |permissions, owns| -> Vec<Page> {
            pages(permissions, owns, false).into_iter().flat_map(|(_, pages)| pages).collect()
        };
        assert!(all(P::SEND_MESSAGES | P::VIEW_CHANNEL, false).is_empty());
        assert_eq!(all(P::BAN_MEMBERS, false), [Page::Members, Page::Bans]);
        assert_eq!(all(P::MANAGE_ROLES, false), [Page::Members, Page::Roles]);
        assert_eq!(all(P::VIEW_AUDIT_LOG, false), [Page::Audit]);
        assert_eq!(all(P::all(), true).len(), 11);
        assert!(!all(P::all(), false).contains(&Page::Delete));
        let sounds = |allowed| pages(allowed, false, true).into_iter().any(|(_, all)| all.contains(&Page::Sounds));
        assert!(sounds(P::CREATE_EXPRESSIONS) && !sounds(P::MANAGE_GUILD));
    }
}
