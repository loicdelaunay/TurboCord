//! What people show with their name, whom we ignore, and the strangers who write to us.

use super::{Conversation, Instance, Locked, State};
use std::cmp::Reverse;
use turbocord_model::{
    AvatarDecoration, Channel, ChannelKind, Guild, InstanceId, Key, Message, Nameplate, RoleColors,
    Snowflake, User,
};

/// The tag of a guild that someone shows beside their name.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GuildTag {
    pub guild: Key,
    pub tag: String,
    /// Its picture, in the address of [`turbocord_client::Cdn::tag_badge`].
    pub badge: Option<String>,
    /// The name of the guild, when we are in it: nothing else tells it.
    pub name: Option<String>,
}

impl Instance {
    pub fn is_ignored(&self, user: Snowflake) -> bool {
        self.relationships.get(&user).is_some_and(|r| r.user_ignored)
    }

    /// Whether what someone writes is folded, and says nothing: blocked or ignored.
    pub fn is_silenced(&self, user: Snowflake) -> bool {
        self.is_blocked(user) || self.is_ignored(user)
    }

    /// Whether a private conversation shows nothing new: a request, or someone ignored.
    pub(super) fn is_quiet(&self, channel: &Channel) -> bool {
        channel.is_request()
            || channel.kind == ChannelKind::Dm && channel.recipient_ids.iter().any(|user| self.is_ignored(*user))
    }

    /// Someone as they are now. Messages carry their author as they were.
    fn current<'a>(&'a self, user: &'a User) -> &'a User {
        let known = if user.id == self.me.id { Some(&self.me) } else { self.users.get(&user.id) };
        known.unwrap_or(user)
    }

    fn tag(&self, guild: Snowflake, tag: &str, badge: Option<&String>) -> GuildTag {
        GuildTag {
            guild: self.key(guild),
            tag: tag.trim().chars().take(8).collect(),
            badge: badge.cloned(),
            name: self.guilds.get(&guild).map(|g| g.info.name.clone()),
        }
    }

    /// The tag someone shows, wherever they are.
    pub fn guild_tag(&self, user: &User) -> Option<GuildTag> {
        let chosen = self.current(user).primary_guild.as_deref()?;
        let (guild, tag) = chosen.shown()?;
        Some(self.tag(guild, tag, chosen.badge.as_ref()))
    }

    /// The tags that we may show: those of the guilds we are in.
    pub fn own_tags(&self) -> Vec<GuildTag> {
        let tag = |info: &Guild| {
            let identity = info.profile.as_ref()?;
            let tag = identity.tag.as_deref().filter(|t| !t.trim().is_empty())?;
            Some(self.tag(info.id, tag, identity.badge.as_ref()))
        };
        let mut tags: Vec<_> = self.guilds.values().filter_map(|g| tag(&g.info)).collect();
        tags.sort_by_cached_key(|t| t.name.as_ref().map(|n| n.to_lowercase()));
        tags
    }

    /// The picture around someone's avatar: the one of the guild first.
    pub fn avatar_decoration<'a>(&'a self, guild: Option<Snowflake>, user: &'a User) -> Option<&'a AvatarDecoration> {
        let member = guild.and_then(|g| self.guilds.get(&g)?.members.get(&user.id));
        let own = member.and_then(|m| m.avatar_decoration_data.as_deref());
        own.or_else(|| self.current(user).avatar_decoration_data.as_deref()).filter(|d| !d.asset.is_empty())
    }

    /// The picture behind someone in the lists.
    pub fn nameplate<'a>(&'a self, guild: Option<Snowflake>, user: &'a User) -> Option<&'a Nameplate> {
        let member = guild.and_then(|g| self.guilds.get(&g)?.members.get(&user.id));
        let own = member.and_then(|m| m.collectibles.as_deref()?.nameplate.as_ref());
        own.or_else(|| self.current(user).collectibles.as_deref()?.nameplate.as_ref())
    }

    /// Whether a private conversation waits for our answer.
    pub fn is_request(&self, channel: Snowflake) -> bool {
        self.private_channels.get(&channel).is_some_and(Channel::is_request)
    }
}

impl State {
    /// The colours of someone's name as seen from a channel or a guild, when their highest
    /// coloured role has several. [`Self::name_color`] is the first one.
    pub fn name_gradient(&self, place: Key, user: Snowflake) -> Option<RoleColors> {
        let instance = self.instance(place.instance)?;
        let guild = instance.homes.get(&place.id).copied().unwrap_or(place.id);
        instance.guilds.get(&guild)?.gradient(user)
    }

    /// The conversations that strangers started, most recent first. Spam comes last.
    pub fn message_requests(&self, only: Option<InstanceId>) -> Vec<Conversation> {
        let mut all: Vec<_> = self
            .instances
            .iter()
            .filter(|i| only.is_none_or(|id| id == i.id()))
            .flat_map(|i| i.private_channels.values().filter(|c| c.is_request()).map(move |c| (i, c)))
            .collect();
        all.sort_unstable_by_key(|(i, c)| (c.is_spam, Reverse((super::tree::activity(c), i.id(), c.id))));
        all.into_iter()
            .map(|(i, c)| Conversation { key: i.key(c.id), badge: Default::default(), muted: false })
            .collect()
    }

    /// Whether super reactions can be given to a message, and why not when they exist there.
    /// How many are left this week is only known by the server.
    pub fn super_reactions(&self, channel: Key, message: &Message) -> Option<Result<(), Locked>> {
        let instance = self.instance(channel.instance)?;
        let official = instance.config.endpoints.quirks.official;
        if !official && !message.reactions.iter().any(|r| r.count_details.is_some()) {
            return None;
        }
        let paid = !official || instance.me.premium_type.unwrap_or(0) > 0;
        Some(if paid { Ok(()) } else { Err(Locked::Nitro) })
    }
}
