//! Lists of the sidebar and the guild rail, in display order.

use super::{Badge, Instance, State};
use crate::config::{RailEntry, RailFolder};
use std::cmp::Reverse;
use turbocord_client::GuildFolder;
use turbocord_model::{
    Channel, ChannelFlags, ChannelKind, InstanceId, Key, Permissions, RelationshipKind, Snowflake, Status,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowKind {
    Category {
        open: bool,
    },
    Channel,
    /// Under its channel.
    Thread,
}

/// A line of the channel tree. The rest is read from the channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ChannelRow {
    pub key: Key,
    pub kind: RowKind,
    pub badge: Badge,
    pub muted: bool,
    /// Not open to everyone in the guild.
    pub private: bool,
}

/// What everybody can do in a channel without a lock. Of a voice channel, seeing it is not enough.
fn open_to_all(kind: ChannelKind) -> Permissions {
    if kind.is_voice() { Permissions::VIEW_CHANNEL | Permissions::CONNECT } else { Permissions::VIEW_CHANNEL }
}

/// A private conversation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Conversation {
    pub key: Key,
    pub badge: Badge,
    pub muted: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FriendList {
    Online,
    All,
    /// Requests, received first.
    Pending,
    Blocked,
    /// Whatever they are to us besides.
    Ignored,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Friend {
    pub user: Key,
    pub kind: RelationshipKind,
    pub status: Status,
}

#[derive(Clone, PartialEq, Debug)]
pub enum RailItem {
    Guild { key: Key, badge: Badge, available: bool },
    Folder { folder: RailFolder, badge: Badge, guilds: Vec<RailItem> },
}

/// The guilds of one instance.
#[derive(Clone, PartialEq, Debug)]
pub struct RailView {
    pub instance: InstanceId,
    pub items: Vec<RailItem>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PostOrder {
    #[default]
    LastActivity,
    Creation,
}

/// Seconds between two messages, and when the next one is allowed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SlowMode {
    pub interval: u32,
    /// In Unix milliseconds. In the past when writing is allowed.
    pub until: u64,
}

pub(super) fn activity(channel: &Channel) -> Snowflake {
    channel.last_message_id.unwrap_or_default().max(channel.id)
}

impl State {
    /// The channels of a guild that we may see, as Discord sorts them. With
    /// `everything`, closed categories and hidden channels are included.
    pub fn channel_rows(&self, guild: Key, everything: bool) -> Vec<ChannelRow> {
        let (Some(instance), Some(state)) = (self.instance(guild.instance), self.guild(guild)) else {
            return Vec::new();
        };
        let me = instance.me.id;
        let base = state.base_permissions(me);
        let nobody = Snowflake(0);
        let everyone = state.base_permissions(nobody);
        let allowed = |c: &Channel| state.permissions_from(base, c.id, me);
        let shown = |key: Key| self.laid_out().any(|p| p.active().location.channel() == Some(key));
        let hide_muted = !everything && self.saved.hide_muted.contains(&guild);

        let mut threads: Vec<&Channel> = state
            .threads
            .values()
            .filter(|t| {
                let archived = t.thread_metadata.as_ref().is_some_and(|m| m.archived);
                (instance.follows(t.id) && !archived) || shown(guild.with(t.id))
            })
            .collect();
        threads.sort_unstable_by_key(|t| Reverse(t.id));

        let mut channels: Vec<_> = state
            .channels
            .values()
            .filter(|c| c.kind != ChannelKind::Category && allowed(c).contains(Permissions::VIEW_CHANNEL))
            .collect();
        channels.sort_unstable_by_key(|c| (c.kind.is_voice(), c.position, c.id));
        let mut categories: Vec<_> = state.channels.values().filter(|c| c.kind == ChannelKind::Category).collect();
        categories.sort_unstable_by_key(|c| (c.position, c.id));

        let mut rows = Vec::with_capacity(channels.len() + categories.len());
        let row = |c: &Channel, kind| ChannelRow {
            key: guild.with(c.id),
            kind,
            badge: instance.channel_badge(c.id),
            muted: instance.channel_settings(c.id).muted,
            private: !state.permissions_from(everyone, c.id, nobody).contains(open_to_all(c.kind)),
        };
        let known = |id: Option<Snowflake>| {
            id.filter(|id| state.channels.get(id).is_some_and(|c| c.kind == ChannelKind::Category))
        };
        for category in std::iter::once(None).chain(categories.into_iter().map(Some)) {
            let header = rows.len();
            let open = everything || category.is_none_or(|c| !self.saved.collapsed.contains(&guild.with(c.id)));
            if let Some(category) = category {
                rows.push(row(category, RowKind::Category { open }));
            }
            let mut children = 0;
            for channel in channels.iter().filter(|c| known(c.parent_id) == category.map(|c| c.id)) {
                children += 1;
                let line = row(channel, RowKind::Channel);
                let current = shown(line.key);
                let calling = line.badge.mentions > 0 || (line.badge.unread && !line.muted);
                if current || ((open || calling) && !(hide_muted && line.muted && line.badge.mentions == 0)) {
                    rows.push(line);
                }
                for thread in threads.iter().filter(|t| t.parent_id == Some(channel.id)) {
                    let line = row(thread, RowKind::Thread);
                    if open || shown(line.key) || line.badge.mentions > 0 {
                        rows.push(line);
                    }
                }
            }
            let empty = children == 0 && !category.is_some_and(|c| allowed(c).contains(Permissions::MANAGE_CHANNELS));
            if category.is_some() && empty {
                rows.truncate(header);
            }
        }
        rows
    }

    /// The posts of a forum or the active threads of a channel that are in
    /// memory. Keeps those having one of `tags`, unless it is empty.
    pub fn posts(&self, channel: Key, order: PostOrder, tags: &[Snowflake]) -> Vec<Key> {
        let Some(guild) = self.instance(channel.instance).and_then(|i| i.guild_of(channel.id)) else {
            return Vec::new();
        };
        let wanted = |t: &&Channel| {
            t.parent_id == Some(channel.id) && (tags.is_empty() || t.applied_tags.iter().any(|tag| tags.contains(tag)))
        };
        let mut posts: Vec<_> = guild.threads.values().filter(wanted).collect();
        posts.sort_unstable_by_key(|t| {
            let archived = t.thread_metadata.as_ref().is_some_and(|m| m.archived);
            let pinned = t.flags.contains(ChannelFlags::PINNED);
            (!pinned, archived, Reverse(if order == PostOrder::Creation { t.id } else { activity(t) }))
        });
        posts.into_iter().map(|t| channel.with(t.id)).collect()
    }

    /// Private conversations of every instance, or of one, most recent first. Without those of
    /// [`Self::message_requests`].
    pub fn conversations(&self, only: Option<InstanceId>) -> Vec<Conversation> {
        let mut all: Vec<_> = self
            .instances
            .iter()
            .filter(|i| only.is_none_or(|id| id == i.id()))
            .flat_map(|i| i.private_channels.values().map(move |c| (activity(c), i, c)))
            .filter(|(.., c)| !c.is_request())
            .collect();
        // Every server counts time from the same day, so the dates compare.
        all.sort_unstable_by_key(|(at, i, c)| Reverse((*at, i.id(), c.id)));
        all.into_iter()
            .map(|(_, i, c)| Conversation {
                key: i.key(c.id),
                badge: i.channel_badge(c.id),
                muted: i.channel_settings(c.id).muted,
            })
            .collect()
    }

    pub fn friends(&self, list: FriendList, only: Option<InstanceId>) -> Vec<Friend> {
        let mut all = Vec::new();
        for instance in self.instances.iter().filter(|i| only.is_none_or(|id| id == i.id())) {
            for relationship in instance.relationships.values() {
                let status = instance.presences.get(&relationship.id).map_or(Status::Offline, |p| p.status);
                let wanted = match list {
                    FriendList::Online => relationship.kind == RelationshipKind::Friend && status != Status::Offline,
                    FriendList::All => relationship.kind == RelationshipKind::Friend,
                    FriendList::Pending => {
                        matches!(relationship.kind, RelationshipKind::Incoming | RelationshipKind::Outgoing)
                    }
                    FriendList::Blocked => relationship.kind == RelationshipKind::Blocked,
                    FriendList::Ignored => relationship.user_ignored && relationship.kind != RelationshipKind::Blocked,
                };
                if wanted {
                    let friend = Friend { user: instance.key(relationship.id), kind: relationship.kind, status };
                    let user = instance.users.get(&relationship.id);
                    let name = user.map(|u| instance.name_of(None, u).to_lowercase()).unwrap_or_default();
                    all.push((relationship.kind == RelationshipKind::Outgoing, name, friend));
                }
            }
        }
        all.sort_by(|a, b| (a.0, &a.1, a.2.user).cmp(&(b.0, &b.1, b.2.user)));
        all.into_iter().map(|(.., friend)| friend).collect()
    }

    /// The guild rail, one section by instance.
    pub fn rail(&self) -> Vec<RailView> {
        self.instances.iter().map(|i| RailView { instance: i.id(), items: self.rail_section(i) }).collect()
    }

    fn rail_section(&self, instance: &Instance) -> Vec<RailItem> {
        let guild = |id: &Snowflake| {
            instance.guilds.get(id).map(|g| RailItem::Guild {
                key: instance.key(*id),
                badge: g.badge,
                available: !g.info.unavailable,
            })
        };
        self.rail_entries(instance)
            .into_iter()
            .filter_map(|entry| match entry {
                RailEntry::Guild(id) => guild(&id),
                RailEntry::Folder(folder) => {
                    let guilds: Vec<_> = folder.guilds.iter().filter_map(guild).collect();
                    let mut badge = Badge::default();
                    for item in &guilds {
                        if let RailItem::Guild { badge: own, .. } = item {
                            badge.add(*own);
                        }
                    }
                    (!guilds.is_empty()).then_some(RailItem::Folder { folder, badge, guilds })
                }
            })
            .collect()
    }

    /// The order chosen here, else the one of the account. Guilds in neither
    /// come first, the last joined on top.
    pub(crate) fn rail_entries(&self, instance: &Instance) -> Vec<RailEntry> {
        let saved = self.saved.rail.iter().find(|s| s.instance == instance.id());
        let mut entries = match saved {
            Some(section) if section.custom || instance.account.guild_folders.is_empty() => section.entries.clone(),
            _ => {
                let was_open = |id: u64| {
                    let same = |e: &RailEntry| matches!(e, RailEntry::Folder(f) if f.id == id && f.open);
                    saved.is_some_and(|s| s.entries.iter().any(same))
                };
                let folders = instance.account.guild_folders.iter();
                folders
                    .filter_map(|f| {
                        // Sent as a number or as text, depending on the server.
                        let id = f.id.as_ref().and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()));
                        match (id, f.guild_ids.as_slice()) {
                            (None, [guild]) => Some(RailEntry::Guild(*guild)),
                            (None, []) => None,
                            (id, guilds) => Some(RailEntry::Folder(RailFolder {
                                id: id.unwrap_or(guilds[0].0),
                                name: f.name.clone(),
                                color: f.color,
                                open: was_open(id.unwrap_or(guilds[0].0)),
                                guilds: guilds.to_vec(),
                            })),
                        }
                    })
                    .collect()
            }
        };
        let placed = |id: &Snowflake| {
            entries.iter().any(|e| match e {
                RailEntry::Guild(g) => g == id,
                RailEntry::Folder(f) => f.guilds.contains(id),
            })
        };
        let mut new: Vec<_> = instance.guilds.values().filter(|g| !placed(&g.info.id)).collect();
        new.sort_unstable_by(|a, b| (&b.info.joined_at, b.info.id).cmp(&(&a.info.joined_at, a.info.id)));
        entries.splice(0..0, new.into_iter().map(|g| RailEntry::Guild(g.info.id)));
        entries
    }

    /// The same order, as the account keeps it.
    pub(crate) fn folders(&self, instance: &Instance) -> Vec<GuildFolder> {
        let entries = self.rail_entries(instance).into_iter();
        entries
            .map(|entry| match entry {
                RailEntry::Guild(id) => GuildFolder { guild_ids: vec![id], ..Default::default() },
                RailEntry::Folder(f) => {
                    GuildFolder { id: Some(f.id.into()), name: f.name, color: f.color, guild_ids: f.guilds }
                }
            })
            .collect()
    }

    /// `None` where we may write at will.
    pub fn slow_mode(&self, channel: Key) -> Option<SlowMode> {
        let instance = self.instance(channel.instance)?;
        let interval = instance.channel(channel.id)?.rate_limit_per_user;
        let exempt = Permissions::MANAGE_MESSAGES | Permissions::MANAGE_CHANNELS | Permissions::BYPASS_SLOWMODE;
        if interval == 0 || instance.permissions(channel.id).intersects(exempt) {
            return None;
        }
        let last = instance.wrote_at.get(&channel.id).copied();
        Some(SlowMode { interval, until: last.map_or(0, |at| at + u64::from(interval) * 1000) })
    }

    /// Bytes a file may weigh in this channel, `None` when only the server knows.
    pub fn upload_limit(&self, channel: Key) -> Option<u64> {
        let instance = self.instance(channel.instance)?;
        if !instance.config.endpoints.quirks.official {
            return None;
        }
        let own = match instance.me.premium_type {
            // "1 GB uploads", says discord.com/nitro.
            Some(2) => 1024,
            Some(1 | 3) => 50,
            _ => 10,
        };
        let guild = match instance.guild_of(channel.id).map(|g| g.info.premium_tier) {
            Some(2) => 50,
            Some(3..) => 100,
            _ => 10,
        };
        Some(own.max(guild) * 1024 * 1024)
    }

    /// Characters a message may have.
    pub fn message_limit(&self, instance: InstanceId) -> usize {
        let nitro = self.instance(instance).is_some_and(|i| i.me.premium_type == Some(2));
        if nitro { 4000 } else { 2000 }
    }
}
