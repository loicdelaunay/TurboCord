//! Unread messages, mentions and notifications, by Discord's rules.

use super::{Fx, GuildState, Instance, Item, State};
use crate::{Change, clock, markup, tabs::Pane};
use turbocord_model::{
    Channel, ChannelNotificationSettings, GuildNotificationSettings, InstanceId, Key, Message, MessageFlags,
    MessageKind, MuteEnd, NotificationLevel, Permissions, RelationshipKind, Snowflake, Status,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Badge {
    pub unread: bool,
    pub mentions: u32,
}

impl Badge {
    pub(super) fn add(&mut self, other: Self) {
        self.unread |= other.unread;
        self.mentions += other.mentions;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotificationKind {
    Message,
    Mention,
    PrivateMessage,
    FriendRequest,
    /// Someone calls us now. It rings by itself: see [`State::incoming`].
    Call,
    /// They gave up.
    MissedCall,
}

/// A notification the user wants, ready to be displayed.
#[derive(Clone, PartialEq, Debug)]
pub struct Notification {
    pub kind: NotificationKind,
    pub instance: InstanceId,
    /// Where a click leads.
    pub channel: Option<Key>,
    pub message: Option<Snowflake>,
    pub user: Snowflake,
    /// As displayed where it was written.
    pub author: String,
    pub channel_name: Option<String>,
    pub guild_name: Option<String>,
    /// Without markup. Empty when the user does not want it shown.
    pub text: String,
    pub attachments: usize,
    pub stickers: usize,
    pub sound: bool,
}

const PRIVATE: Snowflake = Snowflake(0);

/// How a channel notifies, all inheritance resolved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ChannelSettings {
    /// The channel, its parent channel or its category is muted.
    pub muted: bool,
    /// The whole guild is.
    pub guild_muted: bool,
    pub level: NotificationLevel,
}

/// Lifts the mutes whose end has passed: servers leave it to clients to notice.
/// Returns whether there was one, and when the next one ends.
fn lapse(settings: &mut GuildNotificationSettings, now: u64) -> (bool, Option<u64>) {
    let (mut lifted, mut next) = (false, None);
    let channels = settings.channel_overrides.iter_mut().map(|o| (&mut o.muted, &mut o.mute_config));
    for (muted, end) in std::iter::once((&mut settings.muted, &mut settings.mute_config)).chain(channels) {
        match end.as_ref().filter(|_| *muted).and_then(until) {
            Some(until) if until <= now => {
                (*muted, *end) = (false, None);
                lifted = true;
            }
            Some(until) => next = Some(next.map_or(until, |n: u64| n.min(until))),
            None => {}
        }
    }
    (lifted, next)
}

fn until(end: &MuteEnd) -> Option<u64> {
    clock::parse_iso(end.end_time.as_deref()?)
}

impl Instance {
    /// What we chose for a guild, or for private conversations with `None`.
    pub fn guild_settings(&self, guild: Option<Snowflake>) -> Option<&GuildNotificationSettings> {
        self.notifications.get(&guild.unwrap_or(PRIVATE))
    }

    pub(crate) fn set_guild_settings(&mut self, mut settings: GuildNotificationSettings) {
        lapse(&mut settings, clock::now_ms());
        self.notifications.insert(settings.guild_id.unwrap_or(PRIVATE), settings);
    }

    /// What was chosen for this very channel or category, `Inherit` by default.
    pub fn own_level(&self, channel: Snowflake) -> NotificationLevel {
        self.own_settings(channel).map_or(NotificationLevel::Inherit, |o| o.message_notifications)
    }

    /// Whether this very channel or category was muted: turning that off has no
    /// effect on a channel whose category is.
    pub fn is_own_muted(&self, channel: Snowflake) -> bool {
        self.own_settings(channel).is_some_and(|o| o.muted)
    }

    fn own_settings(&self, channel: Snowflake) -> Option<&ChannelNotificationSettings> {
        let settings = self.guild_settings(self.homes.get(&channel).copied())?;
        settings.channel_overrides.iter().find(|o| o.channel_id == channel)
    }

    /// The level of a guild, its own default included.
    pub fn guild_level(&self, guild: Snowflake) -> NotificationLevel {
        let chosen = self.guild_settings(Some(guild)).map(|s| s.message_notifications);
        chosen.filter(|l| *l != NotificationLevel::Inherit).unwrap_or_else(|| {
            let default = self.guilds.get(&guild).and_then(|g| g.info.default_message_notifications);
            default.unwrap_or(NotificationLevel::All)
        })
    }

    pub fn is_guild_muted(&self, guild: Snowflake) -> bool {
        self.guild_settings(Some(guild)).is_some_and(|s| s.muted)
    }

    pub fn channel_settings(&self, channel: Snowflake) -> ChannelSettings {
        let guild = self.homes.get(&channel).copied();
        let settings = self.guild_settings(guild);
        let mut found = ChannelSettings {
            muted: false,
            guild_muted: settings.is_some_and(|s| s.muted),
            level: NotificationLevel::Inherit,
        };
        // A thread inherits from its channel, which inherits from its category.
        let mut next = Some(channel);
        for _ in 0..3 {
            let Some(id) = next else { break };
            if let Some(o) = settings.and_then(|s| s.channel_overrides.iter().find(|o| o.channel_id == id)) {
                found.muted |= o.muted;
                if found.level == NotificationLevel::Inherit {
                    found.level = o.message_notifications;
                }
            }
            next = self.channel(id).and_then(|c| c.parent_id);
        }
        for level in [
            settings.map(|s| s.message_notifications),
            guild.and_then(|g| self.guilds.get(&g)).and_then(|g| g.info.default_message_notifications),
        ] {
            if found.level == NotificationLevel::Inherit {
                found.level = level.unwrap_or(NotificationLevel::Inherit);
            }
        }
        if found.level == NotificationLevel::Inherit {
            found.level = NotificationLevel::All;
        }
        found
    }

    /// The last message read in a channel. Older messages than our arrival
    /// count as read.
    pub fn read_state(&self, channel: Snowflake) -> Snowflake {
        if let Some(state) = self.read_states.get(&channel) {
            return state.last_message_id;
        }
        let joined = self.guild_of(channel).and_then(|g| g.info.joined_at.as_deref()).and_then(clock::parse_iso);
        joined.map_or(Snowflake(0), Snowflake::from_timestamp_ms)
    }

    /// Whether something was written since, muted or not.
    pub fn is_unread(&self, channel: Snowflake) -> bool {
        let Some(info) = self.channel(channel) else { return false };
        if info.kind.is_thread() && !self.follows(channel) {
            return false;
        }
        info.last_message_id.is_some_and(|last| last > self.read_state(channel))
    }

    /// Whether we take part in a thread.
    pub fn follows(&self, thread: Snowflake) -> bool {
        self.guild_of(thread).is_some_and(|g| g.followed.contains(&thread))
    }

    pub fn mentions(&self, channel: Snowflake) -> u32 {
        self.read_states.get(&channel).map_or(0, |r| r.mention_count)
    }

    /// What a channel shows in the lists, whether it is muted or not.
    pub fn channel_badge(&self, channel: Snowflake) -> Badge {
        if self.private_channels.get(&channel).is_some_and(|c| self.is_quiet(c)) {
            return Badge::default();
        }
        Badge { unread: self.is_unread(channel), mentions: self.mentions(channel) }
    }

    pub(crate) fn guild_badge(&self, guild: &GuildState) -> Badge {
        let base = guild.base_permissions(self.me.id);
        let mut badge = Badge::default();
        for channel in guild.channels.values().chain(guild.threads.values()) {
            let mut own = self.channel_badge(channel.id);
            own.unread &= !badge.unread && !channel.kind.is_voice() && !channel.kind.is_forum();
            // The cheap tests first: most channels are read.
            if own == Badge::default() {
                continue;
            }
            if !guild.permissions_from(base, channel.id, self.me.id).contains(Permissions::VIEW_CHANNEL) {
                continue;
            }
            let settings = self.channel_settings(channel.id);
            own.unread &= !settings.muted && !settings.guild_muted;
            badge.add(own);
        }
        badge
    }

    /// Counts a private conversation as many times as it has unread messages.
    pub(crate) fn private_badge(&self) -> Badge {
        let mut badge = Badge::default();
        for id in self.private_channels.keys() {
            let mut own = self.channel_badge(*id);
            own.unread &= !self.channel_settings(*id).muted;
            badge.add(own);
        }
        let asked =
            self.relationships.values().filter(|r| r.kind == RelationshipKind::Incoming && !r.user_ignored).count();
        badge.add(Badge { unread: asked > 0, mentions: asked as u32 });
        badge
    }

    /// Whether a message calls us by name, by role or with everyone.
    pub fn mentions_us(&self, channel: Snowflake, message: &Message) -> bool {
        let guild = self.homes.get(&channel).copied();
        let settings = self.guild_settings(guild);
        message.mentions.iter().any(|u| u.id == self.me.id)
            || (message.mention_everyone && !settings.is_some_and(|s| s.suppress_everyone))
            || (!message.mention_roles.is_empty()
                && !settings.is_some_and(|s| s.suppress_roles)
                && guild
                    .and_then(|g| self.guilds.get(&g)?.members.get(&self.me.id))
                    .is_some_and(|me| message.mention_roles.iter().any(|r| me.roles.contains(r))))
    }

    /// Whether a message received adds to the number on the channel's badge.
    pub(super) fn counts_as_mention(&self, channel: &Channel, message: &Message) -> bool {
        if self.is_silenced(message.author.id) || channel.is_request() {
            return false;
        }
        let mentioned = self.mentions_us(channel.id, message);
        if channel.kind.is_dm() {
            let muted = self.channel_settings(channel.id).muted;
            return message.kind != MessageKind::RecipientRemove && (mentioned || !muted);
        }
        mentioned
    }
}

impl State {
    /// The badge of a guild, or the sum of its private conversations and friend
    /// requests with `None`.
    pub fn badge(&self, instance: InstanceId, guild: Option<Snowflake>) -> Badge {
        let Some(instance) = self.instance(instance) else { return Badge::default() };
        match guild {
            Some(guild) => instance.guilds.get(&guild).map_or(Badge::default(), |g| g.badge),
            None => instance.private_badge(),
        }
    }

    /// Everything together, for the icon of the application.
    pub fn total_badge(&self) -> Badge {
        let mut total = Badge::default();
        for instance in &self.instances {
            instance.guilds.values().for_each(|g| total.add(g.badge));
            total.add(instance.private_badge());
        }
        total
    }

    /// When a mute ends, in Unix milliseconds.
    pub fn muted_until(&self, target: Key) -> Option<u64> {
        let instance = self.instance(target.instance)?;
        if instance.guilds.contains_key(&target.id) {
            return until(instance.guild_settings(Some(target.id))?.mute_config.as_ref()?);
        }
        let settings = instance.guild_settings(instance.homes.get(&target.id).copied())?;
        until(settings.channel_overrides.iter().find(|o| o.channel_id == target.id)?.mute_config.as_ref()?)
    }

    /// Ends the mutes whose time has come. Returns when to look again.
    pub(crate) fn expire_mutes(&mut self, fx: &mut Fx) -> Option<u64> {
        let now = clock::now_ms();
        let (mut ended, mut next) = (Vec::new(), None::<u64>);
        for instance in &mut self.instances {
            for (guild, settings) in &mut instance.notifications {
                let (lifted, end) = lapse(settings, now);
                next = next.into_iter().chain(end).min();
                if lifted {
                    ended.push((instance.config.id, settings.guild_id.filter(|_| *guild != PRIVATE)));
                }
            }
        }
        for (instance, guild) in ended {
            self.recount(instance, guild, fx);
        }
        next
    }

    /// Forgets the custom statuses whose end has passed: like mutes, servers leave
    /// it to clients. Returns the accounts concerned, and when to look again.
    pub(crate) fn expire_statuses(&mut self, fx: &mut Fx) -> (Vec<InstanceId>, Option<u64>) {
        let now = clock::now_ms();
        let (mut ended, mut next) = (Vec::new(), None::<u64>);
        for instance in &mut self.instances {
            let status = instance.account.custom_status.as_ref();
            let Some(end) = status.and_then(|s| clock::parse_iso(s.expires_at.as_deref()?)) else { continue };
            if end <= now {
                instance.account.custom_status = None;
                ended.push(instance.config.id);
                fx.changes.insert(Change::Instances);
            } else {
                next = next.into_iter().chain([end]).min();
            }
        }
        (ended, next)
    }

    /// Whether messages of this channel are read as they arrive.
    pub(crate) fn is_attended(&self, channel: Key) -> bool {
        let ends_here =
            |p: &Pane| p.active().location.channel() == Some(channel) && self.view.at_bottom.contains(&p.id);
        self.view.focused
            && !self.view.covered
            && self.on_screen().any(ends_here)
            && self.messages(channel).is_some_and(|w| w.is_live())
    }

    /// Whether someone reads the past of this channel: what is on screen must not
    /// leave the memory.
    pub(super) fn is_scrolled(&self, channel: Key) -> bool {
        let scrolled = |p: &Pane| !self.view.at_bottom.contains(&p.id);
        self.on_screen().any(|p| p.active().location.channel() == Some(channel) && scrolled(p))
    }

    /// Whether the user wants to hear about a message just received.
    pub fn notification(&self, channel: Key, message: &Message) -> Option<Notification> {
        let wanted = &self.settings.notifications;
        let instance = self.instance(channel.instance)?;
        let info = instance.channel(channel.id)?;
        let silent = !wanted.enabled
            || wanted.muted_instances.contains(&channel.instance)
            || message.author.id == instance.me.id
            || instance.is_silenced(message.author.id)
            || info.is_request()
            || instance.account.status == Some(Status::Dnd)
            || message.flags.intersects(MessageFlags::EPHEMERAL | MessageFlags::SUPPRESS_NOTIFICATIONS)
            || self.is_attended(channel);
        if silent {
            return None;
        }
        let private = info.kind.is_dm();
        // A call that is for us says so by itself.
        let ordinary = matches!(
            message.kind,
            MessageKind::Default | MessageKind::Reply | MessageKind::ChatInputCommand | MessageKind::ContextMenuCommand
        );
        let mentioned = instance.mentions_us(channel.id, message);
        let settings = instance.channel_settings(channel.id);
        let allowed = match settings.level {
            // Both let a direct mention through, as Discord does when muted.
            _ if settings.muted || settings.guild_muted => {
                settings.level != NotificationLevel::Nothing
                    && message.mentions.iter().any(|u| u.id == instance.me.id)
                    && !private
            }
            NotificationLevel::Nothing => false,
            NotificationLevel::Mentions => mentioned || private,
            _ => !info.kind.is_thread() || instance.follows(channel.id) || mentioned,
        };
        if !allowed || !ordinary {
            return None;
        }
        let guild = instance.guild_of(channel.id);
        let text = if wanted.show_content { markup::plain(self, channel, &message.content) } else { String::new() };
        Some(Notification {
            kind: match (private, mentioned) {
                (true, _) => NotificationKind::PrivateMessage,
                (_, true) => NotificationKind::Mention,
                _ => NotificationKind::Message,
            },
            instance: channel.instance,
            channel: Some(channel),
            message: Some(message.id),
            user: message.author.id,
            author: self.display_name(channel, &message.author).to_owned(),
            // A conversation with one person is named by its author already.
            channel_name: (info.kind != turbocord_model::ChannelKind::Dm).then(|| self.channel_name(channel)),
            guild_name: guild.map(|g| g.info.name.clone()),
            text: text.chars().take(300).collect(),
            attachments: message.attachments.len(),
            stickers: message.sticker_items.len(),
            sound: wanted.sound,
        })
    }

    /// The number of messages from `message` on that call us, to keep when
    /// marking a channel unread.
    pub(crate) fn mentions_since(&self, channel: Key, message: Snowflake) -> u32 {
        let Some(instance) = self.instance(channel.instance) else { return 0 };
        let (Some(info), Some(window)) = (instance.channel(channel.id), self.messages(channel)) else { return 0 };
        let counts = |item: &&std::sync::Arc<Item>| {
            let m = &item.message;
            m.id >= message && m.author.id != instance.me.id && instance.counts_as_mention(info, m)
        };
        window.iter().filter(counts).count() as u32
    }
}
