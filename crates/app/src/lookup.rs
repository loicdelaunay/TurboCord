//! Finding people, roles and channels by name, for whatever has to be chosen:
//! mentions, options of commands, menus of applications, filters of a search.

use crate::{images, shared::AppExt, shell::channel_icon};
use gpui_kit::{App, SharedString};
use turbocord_core::{
    Key, Snowflake, State,
    composer::{Query, QueryKind},
};
use turbocord_model::ChannelKind;
use turbocord_ui::{
    composer::{CompletionIcon, CompletionItem},
    icons::Glyph,
};

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    User,
    Role,
    /// People and roles.
    Mentionable,
    /// Those of these kinds, or all when empty.
    Channel(Vec<ChannelKind>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub id: Snowflake,
    pub name: SharedString,
    /// What designates it in a message.
    pub wire: String,
    pub icon: CompletionIcon,
    pub detail: Option<SharedString>,
    pub color: Option<u32>,
}

impl Found {
    pub fn item(&self) -> CompletionItem {
        CompletionItem {
            color: self.color,
            ..CompletionItem::new(self.icon.clone(), self.name.clone(), self.detail.clone())
        }
    }
}

const PICTURE: f32 = 24.0;

pub fn person(state: &State, place: Key, id: Snowflake) -> Option<Found> {
    let instance = state.instance(place.instance)?;
    let user = state.user(place.with(id))?;
    let guild = state.guild_of(place).map(|g| g.id);
    let name = state.display_name(place, user);
    Some(Found {
        id,
        name: name.to_owned().into(),
        wire: format!("<@{id}>"),
        icon: CompletionIcon::Avatar(images::member_avatar(instance, guild, user, PICTURE)),
        detail: (name != user.username).then(|| user.username.clone().into()),
        color: state.name_color(place, id),
    })
}

pub fn role(state: &State, place: Key, id: Snowflake) -> Option<Found> {
    let role = state.guild(state.guild_of(place)?)?.role(id)?;
    Some(Found {
        id,
        name: format!("@{}", role.name.trim_start_matches('@')).into(),
        wire: format!("<@&{id}>"),
        icon: CompletionIcon::Glyph(Glyph::At),
        detail: None,
        color: Some(role.color).filter(|c| *c != 0),
    })
}

pub fn channel(state: &State, key: Key) -> Option<Found> {
    let info = state.channel(key)?;
    let category = info.parent_id.map(|id| state.channel_name(key.with(id))).filter(|n| !n.is_empty());
    Some(Found {
        id: key.id,
        name: state.channel_name(key).into(),
        wire: format!("<#{}>", key.id),
        icon: CompletionIcon::Glyph(channel_icon(info.kind).glyph()),
        detail: category.map(Into::into),
        color: None,
    })
}

/// The best matches of a name, or the first ones of all when it is empty.
pub fn find(state: &State, place: Key, kind: &Kind, text: &str, limit: usize) -> Vec<Found> {
    let query = |kind| Query { kind, text: text.trim().to_owned(), range: 0..0 };
    match kind {
        Kind::Channel(kinds) => {
            let named = state.complete(place, &query(QueryKind::Channel), usize::MAX).into_iter();
            let found = named.filter_map(|c| channel(state, place.with(c.id?)));
            let wanted = |f: &Found| {
                let kind = state.channel(place.with(f.id)).map(|c| c.kind);
                kinds.is_empty() || kind.is_some_and(|k| kinds.contains(&k))
            };
            found.filter(wanted).take(limit).collect()
        }
        people => {
            // Only those that can be mentioned are among the completions of a message:
            // here every role can be chosen.
            let everyone = state.guild_of(place);
            let words = text.trim().trim_start_matches('@').to_lowercase();
            let roles = everyone.and_then(|g| state.guild(g)).into_iter().flat_map(|g| {
                let named = g.info.roles.iter().filter(move |r| r.id != g.info.id);
                let mut named: Vec<_> = named.filter(|r| r.name.to_lowercase().contains(&words)).collect();
                named.sort_by_key(|r| std::cmp::Reverse(r.position));
                named.into_iter().map(|r| r.id)
            });
            let users = || {
                let named = state.complete(place, &query(QueryKind::Mention), usize::MAX).into_iter();
                let id = |c: turbocord_core::state::Completion| c.id.filter(|_| !c.wire.starts_with("<@&"));
                named.filter_map(id).filter_map(|id| person(state, place, id)).take(limit)
            };
            let roles = roles.filter_map(|id| role(state, place, id)).take(limit);
            match people {
                Kind::User => users().collect(),
                Kind::Role => roles.collect(),
                _ => users().chain(roles).take(limit).collect(),
            }
        }
    }
}

/// Asks the server for the members whose name starts so; they come with a
/// change of the members of the guild.
pub fn ask(place: Key, text: &str, cx: &App) {
    if text.trim().is_empty() {
        return;
    }
    if let Some(guild) = cx.core().read(|s| s.guild_of(place)) {
        cx.core().search_members(guild, text.trim());
    }
}
