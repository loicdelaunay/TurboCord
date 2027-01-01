//! How people and places are named and coloured.

use super::{GuildState, Instance, State};
use turbocord_model::{Channel, ChannelKind, Key, Role, RoleColors, Snowflake, User};

impl GuildState {
    pub fn role(&self, id: Snowflake) -> Option<&Role> {
        self.info.roles.iter().find(|r| r.id == id)
    }

    fn top_role(&self, user: Snowflake, wanted: impl Fn(&Role) -> bool) -> Option<&Role> {
        let member = self.members.get(&user)?;
        let roles = self.info.roles.iter().filter(|r| member.roles.contains(&r.id) && wanted(r));
        // At equal positions the older role wins.
        roles.max_by_key(|r| (r.position, std::cmp::Reverse(r.id)))
    }

    /// Colour of someone's name, `None` for the default one.
    pub fn color(&self, user: Snowflake) -> Option<u32> {
        self.top_role(user, |r| r.color != 0).map(|r| r.color)
    }

    /// The colours of that same role, when it has several.
    pub(super) fn gradient(&self, user: Snowflake) -> Option<RoleColors> {
        self.top_role(user, |r| r.color != 0).and_then(Role::gradient)
    }

    /// The role whose icon stands next to someone's name.
    pub fn icon_role(&self, user: Snowflake) -> Option<&Role> {
        self.top_role(user, |r| r.icon.is_some() || r.unicode_emoji.is_some())
    }
}

impl Instance {
    /// The name to show in a guild, or outside any with `None`.
    pub fn name_of<'a>(&'a self, guild: Option<Snowflake>, user: &'a User) -> &'a str {
        let nick = guild.and_then(|g| self.guilds.get(&g)?.members.get(&user.id)?.nick.as_deref());
        let friend = || self.relationships.get(&user.id).and_then(|r| r.nickname.as_deref());
        nick.or_else(friend).filter(|n| !n.is_empty()).unwrap_or_else(|| {
            // Messages carry their author as it was when they were read.
            let known = if user.id == self.me.id { Some(&self.me) } else { self.users.get(&user.id) };
            known.unwrap_or(user).display_name()
        })
    }

    pub fn private_channel_name(&self, channel: &Channel) -> String {
        if let Some(name) = channel.name.as_deref().filter(|n| !n.is_empty() && channel.kind == ChannelKind::GroupDm) {
            return name.to_owned();
        }
        let names: Vec<_> = self.recipients(channel).map(|u| self.name_of(None, u)).collect();
        names.join(", ")
    }
}

impl State {
    /// The name of someone as seen from a channel or a guild.
    pub fn display_name<'a>(&'a self, place: Key, user: &'a User) -> &'a str {
        let Some(instance) = self.instance(place.instance) else { return user.display_name() };
        let group = instance.private_channels.get(&place.id);
        if let Some(named) = group.and_then(|c| c.nicks.iter().find(|n| n.id == user.id && !n.nick.is_empty())) {
            return &named.nick;
        }
        let guild = instance.homes.get(&place.id).copied().or(Some(place.id));
        instance.name_of(guild, user)
    }

    /// Colour of someone's name as seen from a channel or a guild.
    pub fn name_color(&self, place: Key, user: Snowflake) -> Option<u32> {
        let instance = self.instance(place.instance)?;
        let guild = instance.homes.get(&place.id).copied().unwrap_or(place.id);
        instance.guilds.get(&guild)?.color(user)
    }

    /// Empty when nothing is known, such as a group whose people were not received.
    pub fn channel_name(&self, channel: Key) -> String {
        let Some(instance) = self.instance(channel.instance) else { return String::new() };
        match instance.channel(channel.id) {
            Some(c) if c.kind.is_dm() => instance.private_channel_name(c),
            Some(c) => c.name.clone().unwrap_or_default(),
            None => String::new(),
        }
    }
}
