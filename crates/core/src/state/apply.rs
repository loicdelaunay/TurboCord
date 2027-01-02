//! Turns gateway events into state, and tells what has to be drawn again.

use super::{
    Connection, GuildState, Instance, Item, LoadFailure, MemberRow, Shown, State, Typist, badge::Badge,
    badge::Notification, badge::NotificationKind, members, window::Delivery,
};
use crate::{Change, DeleteDecision, Form, Notice, clock, tabs::Pane};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};
use turbocord_client::Page;
use turbocord_model::{
    gateway::{
        ChannelUnread, GuildDelete, MemberListItem, MemberListUpdate, ReactionEvent, Ready, ReadySupplemental, Session,
        Suggestions, SupplementalGuild, ThreadListSync, TypingStart, VideoLimits,
    },
    *,
};

/// How long someone is shown as typing after the last sign of it.
const TYPING: Duration = Duration::from_secs(10);
/// People kept beyond those the state refers to.
const SPARE_USERS: usize = 2000;

/// Consequences of an event.
#[derive(Debug, Default)]
pub(crate) struct Fx {
    pub changes: HashSet<Change>,
    pub notices: Vec<Notice>,
    pub work: Vec<Work>,
    /// People who stopped typing, for the hooks.
    pub stopped: Vec<(Key, Snowflake)>,
    /// Guilds whose badge has to be counted again.
    dirty: HashSet<Snowflake>,
}

/// What an event asks from the network side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Work {
    /// Tell the server that a message was read.
    Ack(Key, Snowflake),
    /// Someone wrote in a conversation that was closed.
    FetchChannel(Key),
    /// Someone started typing: arm the timer.
    Typing,
    /// The displayed channel or the subscriptions may have to be loaded again.
    Sync,
    /// Read the settings of the account.
    Account(InstanceId),
    /// Mutes changed: look at when the next one ends.
    Mutes,
}

/// An answer to a request for messages.
#[derive(Debug)]
pub(crate) enum History {
    Page(Vec<Message>),
    /// Reading what was written before is not allowed there: nothing was asked.
    Hidden,
}

/// The content of `READY`, sorted out without holding any lock.
pub(crate) struct Prepared {
    me: User,
    guilds: HashMap<Snowflake, GuildState>,
    homes: HashMap<Snowflake, Snowflake>,
    private_channels: HashMap<Snowflake, Channel>,
    users: HashMap<Snowflake, User>,
    presences: HashMap<Snowflake, Presence>,
    relationships: HashMap<Snowflake, Relationship>,
    read_states: HashMap<Snowflake, ReadState>,
    notifications: Vec<GuildNotificationSettings>,
    required_action: Option<String>,
    account: Option<UserSettings>,
    sessions: Vec<Session>,
    video_limits: Option<VideoLimits>,
    order: Vec<Snowflake>,
}

impl Prepared {
    pub fn new(ready: Ready, official: bool) -> Self {
        let guilds = ready.guilds;
        let read_states: HashMap<_, _> = ready
            .read_state
            .into_inner()
            .into_iter()
            .filter(|r| r.read_state_type.unwrap_or(0) == 0)
            .map(|r| (r.id, r))
            .collect();
        let mut out = Self {
            guilds: HashMap::with_capacity(guilds.len()),
            order: Vec::with_capacity(guilds.len()),
            homes: HashMap::new(),
            private_channels: HashMap::with_capacity(ready.private_channels.len()),
            users: ready.users.into_iter().map(|u| (u.id, u)).collect(),
            presences: HashMap::new(),
            relationships: HashMap::with_capacity(ready.relationships.len()),
            read_states: HashMap::new(),
            notifications: ready.user_guild_settings.into_inner(),
            required_action: ready.required_action,
            account: ready.user_settings,
            sessions: ready.sessions,
            video_limits: ready.video_limits,
            me: ready.user,
        };
        let mut own = ready.merged_members.into_iter();
        for guild in guilds {
            let members = own.next().unwrap_or_default();
            let Some(guild) = guild else {
                // Its place counts in the lists of the supplement.
                out.order.push(Snowflake(0));
                continue;
            };
            let mut state = GuildState::from_guild(guild, &mut out.users);
            for member in members {
                state.learn_member(member, &mut out.users);
            }
            let me = out.me.id;
            // Few servers say which threads we joined, but reading one leaves a trace.
            let followed = |t: &&Channel| official || read_states.contains_key(&t.id) || t.owner_id == Some(me);
            state.followed.extend(state.threads.values().filter(followed).map(|t| t.id));
            let id = state.info.id;
            out.order.push(id);
            out.homes.extend(state.channels.keys().chain(state.threads.keys()).map(|c| (*c, id)));
            out.guilds.insert(id, state);
        }
        for channel in ready.private_channels {
            let channel = private(channel, &mut out.users, out.me.id);
            out.private_channels.insert(channel.id, channel);
        }
        for relationship in ready.relationships {
            let relationship = related(relationship, &mut out.users);
            out.relationships.insert(relationship.id, relationship);
        }
        for request in ready.guild_join_requests {
            if let Some(guild) = out.guilds.get_mut(&request.guild_id) {
                guild.join_request = Some(request);
            }
        }
        out.presences = ready.presences.into_iter().filter_map(|p| Some((p.id()?, p))).collect();
        out.read_states = read_states;
        out
    }
}

/// Moves the people out of a conversation, leaving their identifiers.
fn private(mut channel: Channel, users: &mut HashMap<Snowflake, User>, me: Snowflake) -> Channel {
    for user in std::mem::take(&mut channel.recipients) {
        if !channel.recipient_ids.contains(&user.id) {
            channel.recipient_ids.push(user.id);
        }
        users.insert(user.id, user);
    }
    channel.recipient_ids.retain(|id| *id != me);
    channel
}

fn related(mut relationship: Relationship, users: &mut HashMap<Snowflake, User>) -> Relationship {
    if let Some(user) = relationship.user.take() {
        relationship.id = user.id;
        users.insert(user.id, user);
    }
    relationship
}

/// Lists read from the network keep room to grow that will never be used.
fn compact(mut channel: Channel) -> Channel {
    channel.permission_overwrites.shrink_to_fit();
    channel.available_tags.shrink_to_fit();
    channel
}

impl GuildState {
    fn from_guild(mut info: Guild, users: &mut HashMap<Snowflake, User>) -> Self {
        let index = |list: Vec<Channel>, guild: Snowflake| {
            let with_guild = |c: Channel| (c.id, compact(Channel { guild_id: Some(guild), ..c }));
            list.into_iter().map(with_guild).collect::<HashMap<_, _>>()
        };
        let channels = index(std::mem::take(&mut info.channels), info.id);
        let threads = index(std::mem::take(&mut info.threads), info.id);
        let members = std::mem::take(&mut info.members);
        let voice = std::mem::take(&mut info.voice_states).into_iter().map(|v| (v.user_id, v)).collect();
        let followed = threads.values().filter(|t| t.member.is_some()).map(|t| t.id).collect();
        info.presences = Vec::new();
        for sound in &mut info.soundboard_sounds {
            sound.guild_id = Some(info.id);
        }
        for stage in &mut info.stage_instances {
            stage.guild_id = info.id;
        }
        info.roles.shrink_to_fit();
        info.emojis.shrink_to_fit();
        // What Discord applies to new guilds, unless the server says otherwise.
        let usual = if info.large { NotificationLevel::Mentions } else { NotificationLevel::All };
        info.default_message_notifications.get_or_insert(usual);
        let mut guild = Self { info, channels, threads, voice, followed, ..Self::default() };
        for member in members {
            guild.learn_member(member, users);
        }
        guild
    }

    fn learn_member(&mut self, mut member: Member, users: &mut HashMap<Snowflake, User>) -> Option<Snowflake> {
        let id = member.id()?;
        if let Some(user) = member.user.take() {
            users.insert(id, user);
        }
        member.user_id = None;
        // Few lists say these two: what was known still holds.
        if let Some(former) = self.members.get(&id) {
            member.pending = member.pending.or(former.pending);
            member.flags = member.flags.or(former.flags);
        }
        self.members.insert(id, member);
        Some(id)
    }
}

impl Fx {
    pub(super) fn change(&mut self, change: Change) {
        self.changes.insert(change);
    }
}

fn next_id(id: Snowflake) -> Snowflake {
    Snowflake(id.0.saturating_add(1))
}

impl State {
    /// Replaces what is known of an instance after a new session.
    pub(crate) fn apply_ready(&mut self, id: InstanceId, ready: Prepared, fx: &mut Fx) {
        let Some(instance) = self.instance_mut(id) else { return };
        instance.config.username.clone_from(&ready.me.username);
        instance.me = ready.me;
        for (guild_id, mut guild) in ready.guilds {
            // An outage says nothing about the content.
            if guild.info.unavailable
                && let Some(former) = instance.guilds.remove(&guild_id)
            {
                guild = former;
                guild.info.unavailable = true;
                let ids = guild.channels.keys().chain(guild.threads.keys());
                instance.homes.extend(ids.map(|c| (*c, guild_id)));
            } else if let Some(former) = instance.guilds.remove(&guild_id) {
                // People already met keep their name until the server says more.
                for (user, member) in former.members {
                    guild.members.entry(user).or_insert(member);
                }
                // Few servers say them here. They are asked again when they are needed.
                if guild.info.soundboard_sounds.is_empty() {
                    guild.info.soundboard_sounds = former.info.soundboard_sounds;
                }
            }
            fx.dirty.insert(guild_id);
            instance.guilds.insert(guild_id, guild);
        }
        let known: HashSet<_> = fx.dirty.iter().copied().collect();
        instance.guilds.retain(|id, _| known.contains(id));
        instance.homes.retain(|_, guild| known.contains(guild));
        instance.homes.extend(ready.homes);
        let kept: HashSet<_> =
            instance.guilds.values().flat_map(|g| g.channels.keys().chain(g.threads.keys())).copied().collect();
        instance.homes.retain(|channel, _| kept.contains(channel));
        instance.private_channels = ready.private_channels;
        // Those that go on are told again.
        if !std::mem::take(&mut instance.calls).is_empty() {
            fx.change(Change::Call);
        }
        instance.users.extend(ready.users);
        instance.presences = ready.presences;
        instance.video_limits = ready.video_limits;
        instance.relationships = ready.relationships;
        instance.read_states = ready.read_states;
        instance.notifications.clear();
        for settings in ready.notifications {
            instance.set_guild_settings(settings);
        }
        instance.typing.clear();
        instance.order = ready.order;
        instance.sessions = ready.sessions;
        instance.ready = true;
        match ready.account {
            Some(account) => instance.account = account,
            None => fx.work.push(Work::Account(id)),
        }
        // Whatever happened while we were away is unknown.
        for window in instance.windows.values_mut() {
            window.lose_track(instance.me.id);
            window.failure = None;
        }
        let (homes, private) = (&instance.homes, &instance.private_channels);
        instance.windows.retain(|id, _| homes.contains_key(id) || private.contains_key(id));
        instance.forget_strangers();
        // An archived thread is in no `READY`, and what was refused may be allowed now.
        self.sought.retain(|k, _| k.instance != id);
        if let Some(action) = ready.required_action {
            fx.notices.push(Notice::ActionRequired(id, action));
        }
        fx.work.extend([Work::Sync, Work::Mutes]);
        fx.changes.extend([Change::Instances, Change::Guilds, Change::PrivateChannels, Change::Relationships]);
        fx.changes.extend([Change::Presence, Change::Tabs]);
        let shown = self.shown(id);
        fx.changes.extend(shown.guilds.iter().map(|g| Change::Channels(Key::new(id, *g))));
        fx.changes.extend(shown.channels.iter().map(|c| Change::Messages(Key::new(id, *c))));
        self.settle(id, fx);
    }

    pub(crate) fn set_connection(&mut self, id: InstanceId, connection: Connection, fx: &mut Fx) {
        let shown = self.shown(id);
        let Some(instance) = self.instance_mut(id) else { return };
        if instance.connection == connection {
            return;
        }
        instance.connection = connection;
        fx.change(Change::Connection(id));
        let gone = matches!(connection, Connection::LoggedOut | Connection::Off | Connection::Refused(_));
        if !instance.calls.is_empty() {
            // Nothing rings meanwhile. Without a connection to come back, nothing is known any more.
            if gone {
                instance.calls.clear();
            }
            fx.change(Change::Call);
        }
        if connection != Connection::Online && !instance.typing.is_empty() {
            let typing = instance.typing.drain().flat_map(|(c, list)| list.into_iter().map(move |t| (c, t.user)));
            fx.stopped.extend(typing.map(|(channel, user)| (Key::new(id, channel), user)));
            fx.changes.extend(shown.channels.iter().map(|c| Change::Typing(Key::new(id, *c))));
        }
    }

    /// What to do of a message about to be deleted, asked without the lock.
    pub(crate) fn known_message(&self, channel: Key, id: Snowflake) -> Option<Arc<Item>> {
        self.message(channel, id).filter(|i| i.deleted_at.is_none()).cloned()
    }

    /// Applies an event other than `READY` and those needing a decision:
    /// [`Self::delete_message`] and [`Self::edit_message`].
    pub(crate) fn apply(&mut self, id: InstanceId, event: Event, fx: &mut Fx) {
        let shown = self.shown(id);
        let visible = self.view.visible;
        let Some(instance) = self.instance_mut(id) else { return };
        let key = |of: Snowflake| Key::new(id, of);
        match event {
            Event::ReadySupplemental(s) => instance.supplement(*s, fx),
            // The first one goes through [`Prepared`]. Notes are read when a
            // profile opens; the answers of applications are messages; members
            // that were refused keep the name of their account.
            Event::Ready(_)
            | Event::Resumed
            | Event::Unknown(_)
            | Event::UserNoteUpdate(_)
            | Event::InteractionCreate(_)
            | Event::CommandsChanged(_)
            | Event::RateLimited(_)
            | Event::WebhooksUpdate(_)
            // For `core::call`.
            | Event::VoiceServerUpdate(_)
            | Event::StreamCreate(_)
            | Event::StreamServerUpdate(_)
            | Event::StreamUpdate(_)
            | Event::StreamDelete(_)
            // For `core::live`.
            | Event::VoiceEffect(_)
            | Event::AuditLogEntryCreate(_) => return,

            // ---- Guilds ----
            Event::GuildCreate(guild) => {
                let guild_id = guild.id;
                let mut state = GuildState::from_guild(*guild, &mut instance.users);
                let former = instance.guilds.remove(&guild_id);
                let new = former.is_none();
                if let Some(former) = former {
                    state.followed.extend(former.followed);
                    state.join_request = former.join_request;
                    if state.info.soundboard_sounds.is_empty() {
                        state.info.soundboard_sounds = former.info.soundboard_sounds;
                    }
                    for (user, member) in former.members {
                        state.members.entry(user).or_insert(member);
                    }
                }
                instance.homes.retain(|_, g| *g != guild_id);
                instance.homes.extend(state.channels.keys().chain(state.threads.keys()).map(|c| (*c, guild_id)));
                instance.guilds.insert(guild_id, state);
                fx.changes.extend([Change::Guilds, Change::Guild(key(guild_id))]);
                if shown.guild(guild_id) || new {
                    fx.change(Change::Channels(key(guild_id)));
                    fx.work.push(Work::Sync);
                }
                fx.dirty.insert(guild_id);
            }
            Event::GuildUpdate(update) => {
                let Some(guild) = instance.guilds.get_mut(&update.id) else { return };
                let former = std::mem::replace(&mut guild.info, *update);
                let info = &mut guild.info;
                // The event only describes the guild itself.
                for list in [&mut info.channels, &mut info.threads] {
                    *list = Vec::new();
                }
                info.members = Vec::new();
                info.presences = Vec::new();
                if info.roles.is_empty() {
                    info.roles = former.roles;
                }
                if info.emojis.is_empty() {
                    info.emojis = former.emojis;
                }
                if info.stickers.is_empty() {
                    info.stickers = former.stickers;
                }
                if info.guild_scheduled_events.is_empty() {
                    info.guild_scheduled_events = former.guild_scheduled_events;
                }
                if info.soundboard_sounds.is_empty() {
                    info.soundboard_sounds = former.soundboard_sounds;
                }
                if info.stage_instances.is_empty() {
                    info.stage_instances = former.stage_instances;
                }
                info.voice_states = Vec::new();
                info.default_message_notifications =
                    info.default_message_notifications.or(former.default_message_notifications);
                info.member_count = info.member_count.max(former.member_count);
                info.joined_at = info.joined_at.take().or(former.joined_at);
                info.large |= former.large;
                let guild_id = info.id;
                fx.changes.extend([Change::Guilds, Change::Guild(key(guild_id))]);
                fx.dirty.insert(guild_id);
                if shown.guild(guild_id) {
                    fx.change(Change::Channels(key(guild_id)));
                }
            }
            Event::GuildDelete(GuildDelete { id: guild_id, unavailable }) => {
                if unavailable {
                    let Some(guild) = instance.guilds.get_mut(&guild_id) else { return };
                    guild.info.unavailable = true;
                } else {
                    instance.guilds.remove(&guild_id);
                    instance.homes.retain(|_, g| *g != guild_id);
                    let (homes, private) = (&instance.homes, &instance.private_channels);
                    instance.windows.retain(|c, _| homes.contains_key(c) || private.contains_key(c));
                    fx.change(Change::Channels(key(guild_id)));
                    fx.work.push(Work::Sync);
                }
                fx.changes.extend([Change::Guilds, Change::Guild(key(guild_id))]);
            }
            Event::GuildRoleCreate(r) | Event::GuildRoleUpdate(r) => {
                let Some(guild) = instance.guilds.get_mut(&r.guild_id) else { return };
                match guild.info.roles.iter_mut().find(|own| own.id == r.role.id) {
                    Some(own) => *own = r.role,
                    None => guild.info.roles.push(r.role),
                }
                instance.permissions_changed(r.guild_id, &shown, fx);
            }
            Event::GuildRoleDelete(r) => {
                let Some(guild) = instance.guilds.get_mut(&r.guild_id) else { return };
                guild.info.roles.retain(|own| own.id != r.role_id);
                guild.members.values_mut().for_each(|m| m.roles.retain(|id| *id != r.role_id));
                instance.permissions_changed(r.guild_id, &shown, fx);
            }
            Event::GuildEmojisUpdate(e) => {
                let Some(guild) = instance.guilds.get_mut(&e.guild_id) else { return };
                guild.info.emojis = e.emojis;
                fx.change(Change::Guild(key(e.guild_id)));
            }
            Event::GuildStickersUpdate(s) => {
                let Some(guild) = instance.guilds.get_mut(&s.guild_id) else { return };
                guild.info.stickers = s.stickers;
                fx.change(Change::Guild(key(s.guild_id)));
            }

            // ---- In voice channels ----
            Event::VoiceStatusUpdate(new) => instance.status_changed(new, fx),
            Event::ChannelInfo(all) | Event::ChannelStatuses(all) => instance.statuses_told(all, fx),
            Event::SoundboardSounds(all) => {
                let Some(guild) = instance.guilds.get_mut(&all.guild_id) else { return };
                let known = |mut sound: SoundboardSound| {
                    sound.guild_id = Some(all.guild_id);
                    sound
                };
                guild.info.soundboard_sounds = all.soundboard_sounds.into_iter().map(known).collect();
                fx.change(Change::Guild(key(all.guild_id)));
            }
            Event::SoundsUpdate(some) => {
                for sound in some.soundboard_sounds {
                    instance.sound_changed(SoundboardSound { guild_id: Some(some.guild_id), ..sound }, fx);
                }
            }
            Event::SoundCreate(sound) | Event::SoundUpdate(sound) => instance.sound_changed(*sound, fx),
            Event::SoundDelete(gone) => {
                let Some(guild) = instance.guilds.get_mut(&gone.guild_id) else { return };
                guild.info.soundboard_sounds.retain(|sound| sound.sound_id != gone.sound_id);
                fx.change(Change::Guild(key(gone.guild_id)));
            }
            Event::StageInstanceCreate(stage) | Event::StageInstanceUpdate(stage) => {
                instance.stage_changed(stage, false, fx);
            }
            Event::StageInstanceDelete(stage) => instance.stage_changed(stage, true, fx),

            Event::ScheduledEventCreate(e) | Event::ScheduledEventUpdate(e) => {
                let Some(guild) = instance.guilds.get_mut(&e.guild_id) else { return };
                fx.change(Change::Guild(key(e.guild_id)));
                let events = &mut guild.info.guild_scheduled_events;
                match events.iter().position(|own| own.id == e.id) {
                    // Completed or cancelled.
                    Some(i) if e.status > 2 => _ = events.remove(i),
                    Some(i) => {
                        // Updates do not count the interested people.
                        let user_count = e.user_count.max(events[i].user_count);
                        events[i] = ScheduledEvent { user_count, ..*e };
                    }
                    None if e.status <= 2 => events.push(*e),
                    None => {}
                }
            }
            Event::ScheduledEventDelete(e) => {
                let Some(guild) = instance.guilds.get_mut(&e.guild_id) else { return };
                guild.info.guild_scheduled_events.retain(|own| own.id != e.id);
                fx.change(Change::Guild(key(e.guild_id)));
            }
            Event::ScheduledEventUserAdd(e) => instance.interest_changed(&e, true, fx),
            Event::ScheduledEventUserRemove(e) => instance.interest_changed(&e, false, fx),

            // ---- Members ----
            Event::GuildMemberAdd(m) => {
                let Some(guild) = instance.guilds.get_mut(&m.guild_id) else { return };
                guild.info.member_count += 1;
                guild.learn_member(m.member, &mut instance.users);
            }
            Event::GuildMemberUpdate(m) => {
                let Some(guild) = instance.guilds.get_mut(&m.guild_id) else { return };
                let who = m.member.id();
                // People we never met are of no use here.
                if who != Some(instance.me.id) && !who.is_some_and(|id| guild.members.contains_key(&id)) {
                    return;
                }
                let before = guild.members.get(&instance.me.id).map(|m| (m.roles.clone(), m.pending));
                guild.learn_member(m.member, &mut instance.users);
                if who == Some(instance.me.id)
                    && guild.members.get(&instance.me.id).map(|m| (m.roles.clone(), m.pending)) != before
                {
                    instance.permissions_changed(m.guild_id, &shown, fx);
                    // The message field opens once the rules are accepted.
                    fx.changes.extend(shown.channels.iter().map(|c| Change::Messages(key(*c))));
                } else if shown.guild(m.guild_id) {
                    fx.change(Change::Members(key(m.guild_id)));
                    fx.changes.extend(shown.channels.iter().map(|c| Change::Messages(key(*c))));
                }
            }
            Event::GuildMemberRemove(m) => {
                let Some(guild) = instance.guilds.get_mut(&m.guild_id) else { return };
                guild.info.member_count = guild.info.member_count.saturating_sub(1);
                guild.members.remove(&m.user.id);
            }
            Event::GuildMembersChunk(chunk) => {
                let Some(guild) = instance.guilds.get_mut(&chunk.guild_id) else { return };
                for member in chunk.members {
                    guild.learn_member(member, &mut instance.users);
                }
                let presences = chunk.presences.into_iter().filter_map(|p| Some((p.id()?, p)));
                instance.presences.extend(presences);
                if shown.guild(chunk.guild_id) {
                    // Names and colours of the authors, and suggestions.
                    fx.change(Change::Members(key(chunk.guild_id)));
                    fx.changes.extend(shown.channels.iter().map(|c| Change::Messages(key(*c))));
                }
            }
            Event::GuildMemberListUpdate(update) => {
                let guild_id = update.guild_id;
                if instance.member_list(update, shown.active) {
                    fx.change(Change::Members(key(guild_id)));
                }
            }
            Event::GuildBanAdd(_) | Event::GuildBanRemove(_) => return,
            Event::JoinRequestCreate(e) | Event::JoinRequestUpdate(e) => {
                let mut request = e.request;
                // Those of the others are for who decides of them.
                if request.user_id != instance.me.id {
                    return;
                }
                if let Some(status) = e.status {
                    request.application_status = status;
                }
                return self.join_request(id, e.guild_id, Some(request), fx);
            }
            Event::JoinRequestDelete(e) => {
                if e.user_id == instance.me.id {
                    self.join_request(id, e.guild_id, None, fx);
                }
                return;
            }

            // ---- What only the settings of a guild show ----
            Event::AutoModRuleCreate(r) | Event::AutoModRuleUpdate(r) | Event::AutoModRuleDelete(r) => {
                fx.change(Change::AutoMod(key(r.guild_id)));
                return;
            }
            Event::IntegrationsUpdate(i) => {
                fx.change(Change::Integrations(key(i.guild_id)));
                return;
            }

            // ---- Channels ----
            Event::ChannelCreate(c) | Event::ChannelUpdate(c) => {
                if shown.channel(c.id) && instance.channel(c.id).is_none() {
                    // It was not there a moment ago: nothing was loaded for it.
                    fx.work.push(Work::Sync);
                    fx.change(Change::Tabs);
                }
                let channel = c.id;
                instance.channel_changed(*c, &shown, fx);
                if instance.calls.contains_key(&channel) {
                    self.heed(key(channel), fx);
                }
            }
            Event::ChannelDelete(c) => {
                let mut gone = vec![c.id];
                match instance.homes.remove(&c.id) {
                    Some(guild_id) => {
                        if let Some(guild) = instance.guilds.get_mut(&guild_id) {
                            guild.channels.remove(&c.id);
                            let orphans: Vec<_> =
                                guild.threads.extract_if(|_, t| t.parent_id == Some(c.id)).map(|(id, _)| id).collect();
                            for thread in &orphans {
                                instance.homes.remove(thread);
                                instance.windows.remove(thread);
                            }
                            gone.extend(orphans);
                        }
                        fx.dirty.insert(guild_id);
                        if shown.guild(guild_id) {
                            fx.change(Change::Channels(key(guild_id)));
                        }
                    }
                    None => {
                        instance.private_channels.remove(&c.id);
                        if instance.calls.remove(&c.id).is_some() {
                            fx.change(Change::Call);
                        }
                        fx.change(Change::PrivateChannels);
                    }
                }
                instance.windows.remove(&c.id);
                instance.typing.remove(&c.id);
                gone.retain(|c| shown.channel(*c));
                self.vanished(id, gone, fx);
            }
            Event::ChannelPinsUpdate(pins) => {
                if shown.channel(pins.channel_id) {
                    fx.change(Change::Messages(key(pins.channel_id)));
                }
            }
            Event::ChannelRecipientAdd(r) => {
                let Some(channel) = instance.private_channels.get_mut(&r.channel_id) else { return };
                if r.user.id != instance.me.id && !channel.recipient_ids.contains(&r.user.id) {
                    channel.recipient_ids.push(r.user.id);
                }
                instance.users.insert(r.user.id, r.user);
                fx.change(Change::PrivateChannels);
            }
            Event::ChannelRecipientRemove(r) => {
                let Some(channel) = instance.private_channels.get_mut(&r.channel_id) else { return };
                channel.recipient_ids.retain(|id| *id != r.user.id);
                fx.change(Change::PrivateChannels);
            }

            // ---- Threads ----
            Event::ThreadUpdate(t) => {
                // Written by us or not, whether we follow it only depends on our membership.
                if t.member.is_some()
                    && let Some(guild) = t.guild_id.and_then(|g| instance.guilds.get_mut(&g))
                {
                    guild.followed.insert(t.id);
                }
                instance.thread_changed(*t, &shown, fx);
            }
            Event::ThreadCreate(t) => {
                let new = !instance.homes.contains_key(&t.id);
                if shown.channel(t.id) && new {
                    fx.work.push(Work::Sync);
                    fx.change(Change::Tabs);
                }
                let ours = new && t.owner_id == Some(instance.me.id);
                if (ours || t.member.is_some())
                    && let Some(guild) = t.guild_id.and_then(|g| instance.guilds.get_mut(&g))
                {
                    guild.followed.insert(t.id);
                    // Our own post does not make its forum unread.
                    if let Some(forum) = t.parent_id.filter(|_| ours) {
                        instance.read_states.entry(forum).or_insert(ReadState { id: forum, ..Default::default() });
                        if let Some(read) = instance.read_states.get_mut(&forum) {
                            read.last_message_id = read.last_message_id.max(t.id);
                        }
                    }
                }
                instance.thread_changed(*t, &shown, fx);
            }
            Event::ThreadDelete(t) => {
                if let Some(guild_id) = instance.homes.remove(&t.id) {
                    if let Some(guild) = instance.guilds.get_mut(&guild_id) {
                        guild.threads.remove(&t.id);
                        guild.followed.remove(&t.id);
                    }
                    instance.windows.remove(&t.id);
                    fx.dirty.insert(guild_id);
                    if shown.guild(guild_id) {
                        fx.change(Change::Channels(key(guild_id)));
                    }
                }
                // Started from a message, it has its identifier: the card below it leads nowhere.
                let unlink = |m: &mut Message| {
                    m.thread = None;
                    m.flags.remove(MessageFlags::HAS_THREAD);
                };
                if let Some(parent) = t.parent_id {
                    instance.change_message(parent, t.id, &shown, fx, unlink);
                    if let Some(item) = self.recent.get_mut(key(parent), t.id) {
                        unlink(&mut item.message);
                    }
                }
                if shown.channel(t.id) {
                    self.vanished(id, vec![t.id], fx);
                }
            }
            Event::ThreadListSync(sync) => {
                let guild_id = sync.guild_id;
                instance.sync_threads(sync, &shown);
                fx.dirty.insert(guild_id);
                if shown.guild(guild_id) {
                    fx.change(Change::Channels(key(guild_id)));
                }
            }

            Event::ThreadMemberUpdate(u) => {
                let thread = u.member.id.unwrap_or_default();
                instance.membership_changed(u.guild_id, thread, Some(u.member), &shown, fx);
            }
            Event::ThreadMembersUpdate(u) => {
                if let Some(thread) = instance.channel_mut(u.id) {
                    thread.member_count = u.member_count;
                }
                let me = Some(instance.me.id);
                if u.removed_member_ids.iter().any(|id| Some(*id) == me) {
                    instance.membership_changed(u.guild_id, u.id, None, &shown, fx);
                } else if let Some(own) = u.added_members.into_iter().find(|m| m.user_id == me) {
                    instance.membership_changed(u.guild_id, u.id, Some(own), &shown, fx);
                }
            }
            Event::ChannelUnreadUpdate(u) => {
                return self.channels_moved(id, u.guild_id, u.channel_unread_updates, fx);
            }
            Event::PassiveUpdate(u) => {
                let guild_id = Some(u.guild_id);
                let left =
                    u.removed_voice_states.into_iter().map(|user_id| VoiceState { user_id, ..Default::default() });
                for state in u.updated_voice_states.into_iter().chain(left) {
                    self.apply(id, Event::VoiceStateUpdate(VoiceState { guild_id, ..state }), fx);
                }
                return self.channels_moved(id, u.guild_id, u.updated_channels, fx);
            }

            // ---- Messages ----
            Event::MessageCreate(message) => return self.message_received(id, *message, false, fx),
            Event::MessageUpdate(patch) => {
                let channel = key(patch.channel_id);
                return self.edit_message(channel, *patch, false, fx);
            }
            Event::MessageDelete(m) => {
                return self.delete_message(key(m.channel_id), m.id, DeleteDecision::Remove, fx);
            }
            Event::MessageDeleteBulk(m) => {
                for one in m.ids {
                    self.delete_message(key(m.channel_id), one, DeleteDecision::Remove, fx);
                }
                return;
            }
            Event::MessageAck(ack) => {
                let before = instance.channel_badge(ack.channel_id);
                let last = instance.channel(ack.channel_id).and_then(|c| c.last_message_id);
                let state = instance.read_states.entry(ack.channel_id).or_default();
                state.id = ack.channel_id;
                state.last_message_id = ack.message_id;
                // Not said means unchanged, unless everything was read.
                let left = if last <= Some(ack.message_id) { 0 } else { state.mention_count };
                state.mention_count = ack.mention_count.unwrap_or(left);
                instance.unread_changed(ack.channel_id, before, visible, fx);
            }
            Event::MessageReactionAdd(r) => instance.react(&r, true, &shown, fx),
            Event::MessageReactionAddMany(many) => {
                for group in many.reactions {
                    for user_id in group.users {
                        let one = ReactionEvent {
                            user_id,
                            channel_id: many.channel_id,
                            message_id: many.message_id,
                            guild_id: many.guild_id,
                            emoji: group.emoji.clone(),
                            ..Default::default()
                        };
                        instance.react(&one, true, &shown, fx);
                    }
                }
            }
            Event::MessageReactionRemove(r) => instance.react(&r, false, &shown, fx),
            Event::MessageReactionRemoveAll(r) => {
                instance.change_message(r.channel_id, r.message_id, &shown, fx, |m| m.reactions.clear());
            }
            Event::MessageReactionRemoveEmoji(r) => {
                instance.change_message(r.channel_id, r.message_id, &shown, fx, |m| {
                    m.reactions.retain(|own| !own.emoji.same(&r.emoji));
                });
            }
            Event::MessagePollVoteAdd(v) => instance.vote(&v, true, &shown, fx),
            Event::MessagePollVoteRemove(v) => instance.vote(&v, false, &shown, fx),

            // ---- People ----
            Event::TypingStart(t) => return self.typing_started(id, *t, fx),
            Event::PresenceUpdate(p) => return self.presence_changed(id, p, fx),
            Event::UserUpdate(mut user) => {
                if user.id == instance.me.id {
                    // Without what did not change: the plan decides which emoji can be used.
                    user.premium_type = user.premium_type.or(instance.me.premium_type);
                    user.mfa_enabled = user.mfa_enabled.or(instance.me.mfa_enabled);
                    user.email = user.email.take().or(instance.me.email.take());
                    instance.me = *user;
                    fx.change(Change::Instances);
                } else if instance.users.contains_key(&user.id) {
                    instance.users.insert(user.id, *user);
                }
            }
            Event::RelationshipAdd(r) | Event::RelationshipUpdate(r) => {
                let mut new = related(*r, &mut instance.users);
                let former = instance.relationships.get(&new.id);
                let asked = new.kind == RelationshipKind::Incoming && former.is_none_or(|f| f.kind != new.kind);
                // Updates may only carry what changed.
                new.nickname = new.nickname.or_else(|| former.and_then(|f| f.nickname.clone()));
                let user = new.id;
                // Their conversation has nothing new any more, or has again.
                if former.is_some_and(|f| f.user_ignored) != new.user_ignored {
                    fx.change(Change::PrivateChannels);
                }
                instance.relationships.insert(user, new);
                fx.change(Change::Relationships);
                if asked && let Some(notice) = self.friend_request(id, user) {
                    fx.notices.push(Notice::Notify(notice));
                }
            }
            Event::RelationshipRemove(r) => {
                if instance.relationships.remove(&r.id).is_some_and(|former| former.user_ignored) {
                    fx.change(Change::PrivateChannels);
                }
                fx.change(Change::Relationships);
            }
            Event::UserGuildSettingsUpdate(settings) => {
                let guild = settings.guild_id;
                instance.set_guild_settings(settings);
                instance.settings_changed(guild, &shown, fx);
                fx.work.push(Work::Mutes);
            }
            Event::UserSettingsUpdate(patch) => {
                patch.apply(&mut instance.account);
                fx.changes.extend([Change::Guilds, Change::Instances]);
                // A custom status may have an end.
                fx.work.push(Work::Mutes);
            }
            Event::SessionsReplace(sessions) => {
                instance.sessions = sessions;
                fx.change(Change::Instances);
            }

            // ---- Applications ----
            Event::AutocompleteResponse(Suggestions { nonce, choices }) => {
                return fx.notices.push(Notice::Autocomplete { instance: id, nonce, choices });
            }
            Event::InteractionModalCreate(modal) => {
                return fx.notices.push(Notice::Form(Box::new(Form::new(id, *modal))));
            }
            Event::InteractionSuccess(done) => {
                return fx.notices.push(Notice::InteractionDone { instance: id, nonce: done.nonce });
            }
            Event::InteractionFailure(failed) => {
                return fx.notices.push(Notice::InteractionFailed { instance: id, nonce: failed.nonce });
            }
            Event::CallCreate(call) | Event::CallUpdate(call) => return self.call_told(id, call, fx),
            Event::CallDelete(call) => return self.call_over(id, call.channel_id, fx),
            Event::VoiceStateUpdate(mut voice) => {
                let elsewhere = voice.channel_id.is_some() && !instance.calls.is_empty();
                let Some(guild_id) = voice.guild_id else { return self.private_voice(id, voice, fx) };
                if elsewhere {
                    self.private_voice(id, voice.clone(), fx);
                }
                let Some(instance) = self.instance_mut(id) else { return };
                let Some(guild) = instance.guilds.get_mut(&guild_id) else { return };
                // Nothing else names someone who never wrote.
                if let Some(member) = voice.member.take().filter(|_| voice.channel_id.is_some()) {
                    guild.learn_member(*member, &mut instance.users);
                }
                // What a moderator does to us shows wherever we look.
                if visible && voice.user_id == instance.me.id {
                    fx.change(Change::Call);
                }
                let before = guild.voice.get(&voice.user_id).and_then(|v| v.channel_id);
                if visible && before != voice.channel_id {
                    fx.change(Change::Voice);
                }
                match voice.channel_id {
                    Some(_) => _ = guild.voice.insert(voice.user_id, voice),
                    None => _ = guild.voice.remove(&voice.user_id),
                }
                if shown.guild(guild_id) {
                    fx.change(Change::Channels(key(guild_id)));
                }
            }
        }
        self.settle(id, fx);
    }

    /// The server just said that channels on screen exist no more: no need to ask.
    fn vanished(&mut self, id: InstanceId, shown: Vec<Snowflake>, fx: &mut Fx) {
        for channel in shown.into_iter().map(|c| Key::new(id, c)) {
            self.sought.insert(channel, true);
            fx.changes.extend([Change::Tabs, Change::Messages(channel)]);
        }
    }

    /// Counts again the badges that may have changed, and tidies up.
    pub(crate) fn settle(&mut self, id: InstanceId, fx: &mut Fx) {
        let Some(instance) = self.instance_mut(id) else { return };
        if instance.users.len() > instance.referred() + 2 * SPARE_USERS {
            instance.forget_strangers();
        }
        for guild_id in fx.dirty.drain() {
            let Some(guild) = instance.guilds.get(&guild_id) else { continue };
            let badge = instance.guild_badge(guild);
            if badge != guild.badge
                && let Some(guild) = instance.guilds.get_mut(&guild_id)
            {
                guild.badge = badge;
                fx.changes.insert(Change::Unread(Key::new(id, guild_id)));
            }
        }
    }

    // ---- Messages ----

    /// A message of the gateway, or the answer to one of ours.
    pub(crate) fn message_received(&mut self, id: InstanceId, message: Message, remember: bool, fx: &mut Fx) {
        let channel = Key::new(id, message.channel_id);
        let attended = self.is_attended(channel);
        let on_screen = self.shown(id);
        let shown = on_screen.channel(channel.id);
        let anchored = self.is_scrolled(channel);
        let visible = self.view.visible;
        // Decided before the read state moves.
        let notification = self.notification(channel, &message);
        let Some(instance) = self.instance_mut(id) else { return };
        let ours = message.author.id == instance.me.id;
        let ephemeral = message.flags.contains(MessageFlags::EPHEMERAL);
        instance.learn_author(&message);
        let Some(info) = instance.channel(channel.id) else {
            if message.guild_id.is_none() && !ephemeral {
                fx.work.push(Work::FetchChannel(channel));
            }
            return;
        };
        // Received twice: as an answer to us and as an event.
        let known = (ours && info.last_message_id >= Some(message.id))
            || instance.windows.get(&channel.id).is_some_and(|w| w.index_of(message.id).is_some());
        let counts = !ours && !ephemeral && !known && instance.counts_as_mention(info, &message);
        let slow = info.rate_limit_per_user > 0;
        let thread = info.kind.is_thread();
        // A forum on screen shows when each of its posts last moved, followed or not.
        let forum = info.parent_id.filter(|p| thread && on_screen.channel(*p));
        let in_forum = forum.and_then(|p| instance.channel(p)).is_some_and(|c| c.kind.is_forum());
        let before = instance.channel_badge(channel.id);
        // A guild without subscription only announces that its channels moved on.
        // Once this one is received the window would look up to date.
        let last = info.last_message_id;
        // Nor does the answer to a message of ours say what came before it, when it was
        // forwarded there or left while events do not come.
        let deaf = instance.connection != Connection::Online;
        let alone = ours && (deaf || !shown && instance.homes.contains_key(&channel.id));
        if !ephemeral
            && !known
            && let Some(window) = instance
                .windows
                .get_mut(&channel.id)
                .filter(|w| (w.ready || w.loading.all) && (alone || w.is_behind(last)))
        {
            window.lose_track(instance.me.id);
            window.checked = last;
            if shown {
                fx.work.push(Work::Sync);
            }
        }
        if !ephemeral && let Some(info) = instance.channel_mut(channel.id) {
            info.last_message_id = info.last_message_id.max(Some(message.id));
        }
        if let Some(typists) = instance.typing.get_mut(&channel.id) {
            let before = typists.len();
            typists.retain(|t| t.user != message.author.id);
            if typists.len() < before {
                fx.stopped.push((channel, message.author.id));
            }
            if typists.is_empty() {
                instance.typing.remove(&channel.id);
            }
            if shown || self.typing_everywhere {
                fx.change(Change::Typing(channel));
            }
        }
        let Some(instance) = self.instance_mut(id) else { return };
        if ours && !ephemeral {
            if slow {
                let last = instance.wrote_at.entry(channel.id).or_default();
                *last = (*last).max(message.id.timestamp_ms());
            }
            if thread && let Some(guild) = instance.homes.get(&channel.id).and_then(|g| instance.guilds.get_mut(g)) {
                guild.followed.insert(channel.id);
            }
        }
        if (attended || (ours && message.kind != MessageKind::PollResult)) && !ephemeral {
            let read = instance.read_states.entry(channel.id).or_default();
            read.id = channel.id;
            read.last_message_id = read.last_message_id.max(message.id);
            read.mention_count = 0;
            // The server knows that we read what we write.
            if !ours && !known {
                fx.work.push(Work::Ack(channel, message.id));
            }
        } else if counts {
            if !instance.read_states.contains_key(&channel.id) {
                let last_message_id = instance.read_state(channel.id);
                let state = ReadState { id: channel.id, last_message_id, ..Default::default() };
                instance.read_states.insert(channel.id, state);
            }
            if let Some(read) = instance.read_states.get_mut(&channel.id) {
                read.mention_count += 1;
            }
        }
        if !known || ours {
            instance.unread_changed(channel.id, before, visible, fx);
        }
        if in_forum && !known {
            fx.change(Change::Unread(channel));
        }
        let private = !instance.homes.contains_key(&channel.id);
        if private && on_screen.private {
            fx.change(Change::PrivateChannels);
        }
        let item = Item::new(message);
        if let Some(window) = instance.windows.get_mut(&channel.id) {
            window.push(item.clone(), anchored);
            if shown {
                fx.change(Change::Messages(channel));
            }
        }
        if remember && !ephemeral && !known {
            self.recent.add(channel, item);
        }
        if !known {
            fx.notices.extend(notification.map(Notice::Notify));
        }
        self.settle(id, fx);
    }

    /// Applies an edit, `keep` being whether to remember the former text.
    pub(crate) fn edit_message(&mut self, channel: Key, patch: MessagePatch, keep: bool, fx: &mut Fx) {
        let now = clock::now_ms();
        if let Some(item) = self.recent.get_mut(channel, patch.id) {
            item.edit(patch.clone(), keep, now);
        }
        let shown = self.shows(channel);
        let Some(instance) = self.instance_mut(channel.instance) else { return };
        if let Some(item) = instance.windows.get_mut(&channel.id).and_then(|w| w.get_mut(patch.id)) {
            item.edit(patch, keep, now);
            if shown {
                fx.change(Change::Messages(channel));
            }
        }
    }

    pub(crate) fn delete_message(&mut self, channel: Key, id: Snowflake, decision: DeleteDecision, fx: &mut Fx) {
        let shown = self.shows(channel);
        let known = self.known_message(channel, id);
        if decision == DeleteDecision::Keep
            && let Some(item) = known
        {
            let ghost = Arc::new(Item { deleted_at: Some(clock::now_ms()), ..(*item).clone() });
            let evicted = self.ghosts.add(channel, ghost.clone(), self.settings.features.keep_most as usize);
            if let Some(window) = self.instance_mut(channel.instance).and_then(|i| i.window_mut(channel.id)) {
                window.restore(std::iter::once(ghost));
            }
            if let Some((other, old)) = evicted
                && let Some(window) = self.instance_mut(other.instance).and_then(|i| i.window_mut(other.id))
            {
                window.remove(old);
            }
        } else if let Some(window) = self.instance_mut(channel.instance).and_then(|i| i.window_mut(channel.id)) {
            window.remove(id);
        }
        self.recent.remove(channel, id);
        if shown {
            fx.change(Change::Messages(channel));
        }
    }

    /// A page of history. Returns the messages that turn out to be deleted, for
    /// the hooks to decide.
    pub(crate) fn history_received(
        &mut self,
        channel: Key,
        epoch: u32,
        page: Page,
        answer: Result<History, LoadFailure>,
        fx: &mut Fx,
    ) -> Vec<Snowflake> {
        let ghosts: Vec<_> = self.ghosts.of(channel).collect();
        let shown = self.shows(channel);
        let Some(instance) = self.instance_mut(channel.instance) else { return Vec::new() };
        if let Ok(History::Page(messages)) = &answer {
            messages.iter().for_each(|m| instance.learn_author(m));
        }
        let Some(window) = instance.windows.get_mut(&channel.id).filter(|w| w.epoch == epoch) else {
            return Vec::new();
        };
        let missing = match answer {
            Ok(History::Page(messages)) => {
                let missing = window.merge(page, messages);
                window.restore(ghosts.into_iter());
                missing
            }
            Ok(History::Hidden) => {
                window.without_history();
                Vec::new()
            }
            Err(failure) => {
                window.fail(page, failure);
                Vec::new()
            }
        };
        if shown {
            fx.change(Change::Messages(channel));
        }
        missing
    }

    /// Moves the read marker back, and keeps it there although the channel may
    /// be on screen.
    pub(crate) fn unread_from(&mut self, channel: Key, last_read: Snowflake, mentions: Option<u32>, fx: &mut Fx) {
        let there = |p: &&Pane| p.active().location.channel() == Some(channel);
        let panes: Vec<_> = self.tabs().panes().iter().filter(there).map(|p| p.id).collect();
        self.view.at_bottom.retain(|p| !panes.contains(p));
        if let Some(window) = self.instance_mut(channel.instance).and_then(|i| i.window_mut(channel.id)) {
            window.divider = Some(last_read);
        }
        let ack = gateway::MessageAck {
            channel_id: channel.id,
            message_id: last_read,
            mention_count: mentions,
            manual: true,
        };
        self.apply(channel.instance, Event::MessageAck(ack), fx);
        fx.change(Change::Messages(channel));
    }

    /// Marks a channel read, up to its last message. Returns that message when
    /// the server has to be told.
    pub(crate) fn read(&mut self, channel: Key, fx: &mut Fx) -> Option<Snowflake> {
        let last = self.read_one(channel, fx)?;
        self.settle(channel.instance, fx);
        Some(last)
    }

    /// The same, leaving the badges of the guilds to [`Self::settle`].
    pub(super) fn read_one(&mut self, channel: Key, fx: &mut Fx) -> Option<Snowflake> {
        let visible = self.view.visible;
        let instance = self.instance_mut(channel.instance)?;
        let last = instance.channel(channel.id)?.last_message_id?;
        if instance.read_state(channel.id) >= last && instance.mentions(channel.id) == 0 {
            return None;
        }
        let before = instance.channel_badge(channel.id);
        let read = ReadState { id: channel.id, last_message_id: last, ..Default::default() };
        instance.read_states.insert(channel.id, read);
        instance.unread_changed(channel.id, before, visible, fx);
        Some(last)
    }

    /// Channels moved on in a guild whose messages we do not receive.
    pub(crate) fn channels_moved(&mut self, id: InstanceId, guild: Snowflake, moved: Vec<ChannelUnread>, fx: &mut Fx) {
        let shown = self.shown(id);
        let visible = self.view.visible;
        let Some(instance) = self.instance_mut(id) else { return };
        for unread in moved {
            let before = instance.channel_badge(unread.id);
            if let Some(channel) = instance.channel_mut(unread.id) {
                channel.last_message_id = channel.last_message_id.max(unread.last_message_id);
                instance.unread_changed(unread.id, before, visible, fx);
            }
            if shown.channel(unread.id) {
                fx.work.push(Work::Sync);
            }
        }
        fx.dirty.insert(guild);
        self.settle(id, fx);
    }

    // ---- People ----

    fn typing_started(&mut self, id: InstanceId, typing: TypingStart, fx: &mut Fx) {
        let channel = Key::new(id, typing.channel_id);
        let displayed = self.shows(channel) || (self.typing_everywhere && self.view.visible);
        let Some(instance) = self.instance_mut(id) else { return };
        if typing.user_id == instance.me.id
            || instance.is_silenced(typing.user_id)
            || instance.channel(channel.id).is_none()
        {
            return;
        }
        if let (Some(member), Some(guild)) = (typing.member, typing.guild_id.and_then(|g| instance.guilds.get_mut(&g)))
        {
            guild.learn_member(member, &mut instance.users);
        }
        let until = Instant::now() + TYPING;
        let list = instance.typing.entry(channel.id).or_default();
        match list.iter_mut().find(|t| t.user == typing.user_id) {
            // Still typing: nothing to draw.
            Some(known) => known.until = until,
            None => {
                list.push(Typist { user: typing.user_id, until });
                if displayed {
                    fx.change(Change::Typing(channel));
                }
            }
        }
        fx.work.push(Work::Typing);
    }

    /// Forgets who stopped typing. Returns when to look again.
    pub(crate) fn expire_typing(&mut self, fx: &mut Fx) -> Option<Instant> {
        let now = Instant::now();
        let shown = self.shown_channels();
        let everywhere = self.typing_everywhere && self.view.visible;
        let mut next: Option<Instant> = None;
        for instance in &mut self.instances {
            let id = instance.config.id;
            instance.typing.retain(|channel, list| {
                let before = list.len();
                let key = Key::new(id, *channel);
                fx.stopped.extend(list.extract_if(.., |t| t.until <= now).map(|t| (key, t.user)));
                next = list.iter().map(|t| t.until).chain(next).min();
                if list.len() != before && (everywhere || shown.contains(&key)) {
                    fx.change(Change::Typing(key));
                }
                !list.is_empty()
            });
        }
        next
    }

    fn presence_changed(&mut self, id: InstanceId, presence: Presence, fx: &mut Fx) {
        let Some(user) = presence.id() else { return };
        let private_shown = self.shown(id).private;
        let shown_guild = self.shown_guild().filter(|g| g.instance == id);
        let watched = self.view.visible && self.view.watched.contains(&Key::new(id, user));
        let Some(instance) = self.instance_mut(id) else { return };
        let friend = instance.relationships.contains_key(&user)
            || instance.private_channels.values().any(|c| c.recipient_ids.contains(&user));
        // Servers also tell about people nobody looks at.
        if !friend && !watched && !instance.presences.contains_key(&user) {
            return;
        }
        let same = instance
            .presences
            .insert(user, presence.clone())
            .is_some_and(|former| (former.status, former.activities) == (presence.status, presence.activities));
        if same {
            return;
        }
        if watched || (friend && private_shown) {
            fx.change(Change::Presence);
        }
        let list = shown_guild.and_then(|g| instance.guilds.get(&g.id)?.member_list.as_ref());
        if let Some(guild) = shown_guild
            && list.is_some_and(|l| l.members().any(|m| m == user))
        {
            fx.change(Change::Members(guild));
        }
    }

    fn friend_request(&self, id: InstanceId, user: Snowflake) -> Option<Notification> {
        let wanted = &self.settings.notifications;
        let instance = self.instance(id)?;
        let silent =
            !wanted.enabled || wanted.muted_instances.contains(&id) || instance.account.status == Some(Status::Dnd);
        let user = instance.users.get(&user).filter(|u| !silent && !instance.is_ignored(u.id))?;
        Some(Notification {
            kind: NotificationKind::FriendRequest,
            instance: id,
            channel: None,
            message: None,
            user: user.id,
            author: user.display_name().to_owned(),
            channel_name: None,
            guild_name: None,
            text: String::new(),
            attachments: 0,
            stickers: 0,
            sound: wanted.sound,
        })
    }

    // ---- Our own messages ----

    /// Shows a message at once, before the server has it.
    pub(crate) fn add_pending(&mut self, channel: Key, mut message: Message, fx: &mut Fx) -> bool {
        let shown = self.shows(channel);
        let Some(instance) = self.instance_mut(channel.instance) else { return false };
        message.author = instance.me.clone();
        if instance.channel(channel.id).is_none() {
            return false;
        }
        // Never opened, or not for long: it is where a message that does not leave is
        // found again. Its history is loaded when it opens.
        let window = instance.windows.entry(channel.id).or_default();
        // Its place is at the end, whatever the clock of this computer says.
        let last = window.iter().next_back().map(|i| i.message.id).unwrap_or_default();
        message.id = Snowflake::from_timestamp_ms(clock::now_ms()).max(next_id(last));
        window.add_pending(Item { message, delivery: Delivery::Sending(Default::default()), ..Item::default() });
        if shown {
            fx.change(Change::Messages(channel));
        }
        true
    }

    pub(crate) fn set_delivery(&mut self, channel: Key, nonce: &str, delivery: Delivery, fx: &mut Fx) {
        let shown = self.shows(channel);
        let window = self.instance_mut(channel.instance).and_then(|i| i.window_mut(channel.id));
        if window.is_some_and(|w| w.set_delivery(nonce, delivery)) && shown {
            fx.change(Change::Messages(channel));
        }
    }

    pub(crate) fn drop_pending(&mut self, channel: Key, nonce: &str, fx: &mut Fx) -> bool {
        let shown = self.shows(channel);
        let window = self.instance_mut(channel.instance).and_then(|i| i.window_mut(channel.id));
        let found = window.is_some_and(|w| w.drop_pending(nonce));
        if found && shown {
            fx.change(Change::Messages(channel));
        }
        found
    }

    /// Counts everything again after the user changed something here.
    pub(crate) fn recount(&mut self, id: InstanceId, guild: Option<Snowflake>, fx: &mut Fx) {
        let shown = self.shown(id);
        if let Some(instance) = self.instance_mut(id) {
            instance.settings_changed(guild, &shown, fx);
        }
        self.settle(id, fx);
    }
}

impl Instance {
    fn supplement(&mut self, supplement: ReadySupplemental, fx: &mut Fx) {
        for (guild, members) in std::mem::take(&mut self.order).into_iter().zip(supplement.merged_members) {
            let Some(guild) = self.guilds.get_mut(&guild) else { continue };
            for member in members {
                guild.learn_member(member, &mut self.users);
            }
        }
        for SupplementalGuild { id, voice_states } in supplement.guilds {
            let key = self.key(id);
            let Some(guild) = self.guilds.get_mut(&id) else { continue };
            if voice_states.is_empty() {
                continue;
            }
            for voice in voice_states.into_iter().filter(|v| v.channel_id.is_some()) {
                // What came since then is newer.
                guild.voice.entry(voice.user_id).or_insert(VoiceState { guild_id: Some(id), ..voice });
            }
            fx.changes.extend([Change::Channels(key), Change::Voice]);
            // Some of them may have to be asked about.
            fx.work.push(Work::Sync);
        }
        for channel in supplement.lazy_private_channels {
            let channel = private(channel, &mut self.users, self.me.id);
            self.private_channels.insert(channel.id, channel);
        }
        let presences = supplement.merged_presences;
        for presence in presences.friends.into_iter().chain(presences.guilds.into_iter().flatten()) {
            if let Some(id) = presence.id().filter(|id| self.users.contains_key(id)) {
                self.presences.insert(id, presence);
            }
        }
        fx.changes.extend([Change::Presence, Change::PrivateChannels]);
    }

    fn interest_changed(&mut self, e: &gateway::EventUser, added: bool, fx: &mut Fx) {
        let events = self.guilds.get_mut(&e.guild_id).map(|g| &mut g.info.guild_scheduled_events);
        if let Some(event) = events.and_then(|l| l.iter_mut().find(|own| own.id == e.guild_scheduled_event_id)) {
            let count = event.user_count;
            event.user_count = if added { count.saturating_add(1) } else { count.saturating_sub(1) };
            fx.change(Change::Guild(self.key(e.guild_id)));
        }
    }

    /// We joined a thread, or left it.
    pub(crate) fn membership_changed(
        &mut self,
        guild_id: Snowflake,
        thread: Snowflake,
        member: Option<ThreadMember>,
        shown: &Shown,
        fx: &mut Fx,
    ) {
        let Some(guild) = self.guilds.get_mut(&guild_id) else { return };
        if member.is_some() {
            _ = guild.followed.insert(thread)
        } else {
            _ = guild.followed.remove(&thread)
        }
        if let Some(thread) = guild.threads.get_mut(&thread) {
            thread.member = member.map(Box::new);
        }
        fx.dirty.insert(guild_id);
        if shown.guild(guild_id) {
            fx.change(Change::Channels(self.key(guild_id)));
        }
    }

    pub(super) fn permissions_changed(&mut self, guild: Snowflake, shown: &Shown, fx: &mut Fx) {
        fx.dirty.insert(guild);
        fx.change(Change::Guild(self.key(guild)));
        if shown.guild(guild) {
            fx.change(Change::Channels(self.key(guild)));
            fx.change(Change::Members(self.key(guild)));
        }
    }

    fn settings_changed(&mut self, guild: Option<Snowflake>, shown: &Shown, fx: &mut Fx) {
        match guild {
            Some(guild) => {
                fx.dirty.insert(guild);
                fx.change(Change::Guild(self.key(guild)));
                if shown.guild(guild) {
                    fx.change(Change::Channels(self.key(guild)));
                }
            }
            None => fx.change(Change::PrivateChannels),
        }
    }

    /// After the read state or the last message of a channel moved, `before` being
    /// its badge until then. Most messages change nothing: the channel was unread
    /// already, or is being read.
    pub(super) fn unread_changed(&self, channel: Snowflake, before: Badge, visible: bool, fx: &mut Fx) {
        if self.channel_badge(channel) == before {
            return;
        }
        let guild = self.homes.get(&channel);
        fx.dirty.extend(guild);
        // Tabs lead anywhere, and the inbox lists every guild. Without a window only
        // what is counted for the whole application matters.
        if visible || guild.is_none() {
            fx.change(Change::Unread(self.key(channel)));
        }
    }

    fn learn_author(&mut self, message: &Message) {
        if message.webhook_id.is_some() || message.author.id == self.me.id {
            return;
        }
        let author = &message.author;
        if self.users.get(&author.id) != Some(author) {
            self.users.insert(author.id, author.clone());
        }
        if let Some(member) = &message.member
            && let Some(guild) = self.homes.get(&message.channel_id).and_then(|g| self.guilds.get_mut(g))
        {
            guild.members.insert(author.id, Member { user: None, user_id: None, ..member.clone() });
        }
    }

    /// A lower bound of the people that have to stay.
    fn referred(&self) -> usize {
        self.relationships.len() + self.private_channels.len()
    }

    /// Drops the people nothing refers to any more, once there are many.
    fn forget_strangers(&mut self) {
        if self.users.len() <= self.referred() + SPARE_USERS {
            return;
        }
        let mut kept: HashSet<Snowflake> = self.relationships.keys().copied().collect();
        kept.insert(self.me.id);
        kept.extend(self.private_channels.values().flat_map(|c| &c.recipient_ids));
        kept.extend(self.windows.values().flat_map(|w| w.iter().map(|i| i.message.author.id)));
        kept.extend(self.guilds.values().filter_map(|g| g.member_list.as_ref()).flat_map(|l| l.members()));
        kept.extend(self.typing.values().flatten().map(|t| t.user));
        self.users.retain(|id, _| kept.contains(id));
        self.presences.retain(|id, _| kept.contains(id));
        for guild in self.guilds.values_mut() {
            guild.members.retain(|id, _| kept.contains(id));
        }
        let windows = &self.windows;
        for guild in self.guilds.values_mut() {
            let homes = &mut self.homes;
            guild.threads.retain(|id, thread| {
                let archived = thread.thread_metadata.as_ref().is_some_and(|m| m.archived);
                let keep = !archived || windows.contains_key(id);
                if !keep {
                    homes.remove(id);
                }
                keep
            });
        }
    }

    fn channel_changed(&mut self, channel: Channel, shown: &Shown, fx: &mut Fx) {
        if channel.kind.is_dm() {
            let mut channel = private(channel, &mut self.users, self.me.id);
            if let Some(former) = self.private_channels.get(&channel.id) {
                channel.last_message_id = channel.last_message_id.max(former.last_message_id);
                if channel.recipient_ids.is_empty() {
                    channel.recipient_ids.clone_from(&former.recipient_ids);
                }
            }
            self.private_channels.insert(channel.id, channel);
            return fx.change(Change::PrivateChannels);
        }
        let home = channel.guild_id.or_else(|| self.homes.get(&channel.id).copied());
        let Some(guild) = home.and_then(|g| self.guilds.get_mut(&g)) else { return };
        let guild_id = guild.info.id;
        let mut channel = compact(Channel { guild_id: Some(guild_id), ..channel });
        if let Some(former) = guild.channels.get(&channel.id) {
            channel.last_message_id = channel.last_message_id.max(former.last_message_id);
            // Told apart: nothing here means that it is not said.
            channel.status = channel.status.or_else(|| former.status.clone());
        }
        self.homes.insert(channel.id, guild_id);
        guild.channels.insert(channel.id, channel);
        fx.dirty.insert(guild_id);
        if shown.guild(guild_id) {
            fx.change(Change::Channels(self.key(guild_id)));
        }
    }

    pub(crate) fn thread_changed(&mut self, thread: Channel, shown: &Shown, fx: &mut Fx) {
        let home = thread.guild_id.or_else(|| self.homes.get(&thread.parent_id?).copied());
        let Some(guild) = home.and_then(|g| self.guilds.get_mut(&g)) else { return };
        let guild_id = guild.info.id;
        let archived = thread.thread_metadata.as_ref().is_some_and(|m| m.archived);
        // An archived thread stays only as long as it is open.
        if archived && !shown.channel(thread.id) && !self.windows.contains_key(&thread.id) {
            guild.threads.remove(&thread.id);
            self.homes.remove(&thread.id);
        } else {
            let mut thread = compact(Channel { guild_id: Some(guild_id), ..thread });
            if let Some(former) = guild.threads.get(&thread.id) {
                thread.last_message_id = thread.last_message_id.max(former.last_message_id);
                // Not repeated in every event.
                thread.member = thread.member.or_else(|| former.member.clone());
            }
            self.homes.insert(thread.id, guild_id);
            guild.threads.insert(thread.id, thread);
        }
        fx.dirty.insert(guild_id);
        if shown.guild(guild_id) {
            fx.change(Change::Channels(self.key(guild_id)));
        }
    }

    /// The list of active threads of a guild, or of some of its channels.
    fn sync_threads(&mut self, sync: ThreadListSync, shown: &Shown) {
        let Some(guild) = self.guilds.get_mut(&sync.guild_id) else { return };
        let concerned = |t: &Channel| {
            sync.channel_ids.as_ref().is_none_or(|ids| t.parent_id.is_some_and(|parent| ids.contains(&parent)))
        };
        let active: HashSet<_> = sync.threads.iter().map(|t| t.id).collect();
        let ended = guild
            .threads
            .extract_if(|id, t| concerned(t) && !active.contains(id) && !shown.channel(*id))
            .map(|(id, _)| id);
        for id in ended {
            self.homes.remove(&id);
        }
        if let Some(members) = sync.members {
            let joined: HashSet<_> = members.iter().filter_map(|m| m.id).collect();
            guild.followed.retain(|id| !active.contains(id));
            guild.followed.extend(joined);
        }
        for thread in sync.threads {
            if thread.member.is_some() {
                guild.followed.insert(thread.id);
            }
            self.homes.insert(thread.id, sync.guild_id);
            guild.threads.insert(thread.id, compact(Channel { guild_id: Some(sync.guild_id), ..thread }));
        }
    }

    /// Tells whether the list is the displayed one.
    fn member_list(&mut self, update: MemberListUpdate, shown: Option<Snowflake>) -> bool {
        let shown = shown.filter(|c| self.homes.get(c) == Some(&update.guild_id));
        let official = self.config.endpoints.quirks.official;
        let Some(guild) = self.guilds.get_mut(&update.guild_id) else { return false };
        guild.info.member_count = u64::from(update.member_count);
        let Some(shown) = shown else { return false };
        let everyone = guild.info.roles.iter().find(|r| r.id == guild.info.id).map(|r| r.permissions);
        let list_of = |id: &Snowflake| {
            let thread = guild.threads.get(id).and_then(|t| t.parent_id);
            let channel = guild.channels.get(&thread.unwrap_or(*id))?;
            Some(members::list_id(channel, everyone.unwrap_or_default()))
        };
        // The end of the list of the former channel can still be on its way.
        // Other servers may name their lists differently: only one is asked.
        if official && list_of(&shown).is_some_and(|id| id != update.id) {
            return false;
        }
        let mut list = guild.member_list.take().filter(|l| l.id == update.id).unwrap_or_default();
        list.id = update.id;
        (list.member_count, list.online_count) = (update.member_count, update.online_count);
        list.groups = update.groups;
        let (users, presences) = (&mut self.users, &mut self.presences);
        for op in update.ops {
            list.apply(op, &mut |item| match item {
                MemberListItem::Group { id, count } => Some(MemberRow::Group { id, count }),
                MemberListItem::Member(entry) => {
                    let id = guild.learn_member(entry.member, users)?;
                    if let Some(presence) = entry.presence {
                        presences.insert(id, presence);
                    }
                    Some(MemberRow::Member(id))
                }
            });
        }
        guild.member_list = Some(list);
        true
    }

    fn change_message(
        &mut self,
        channel: Snowflake,
        message: Snowflake,
        shown: &Shown,
        fx: &mut Fx,
        f: impl FnOnce(&mut Message),
    ) {
        if let Some(item) = self.windows.get_mut(&channel).and_then(|w| w.get_mut(message)) {
            f(&mut item.message);
            if shown.channel(channel) {
                fx.change(Change::Messages(self.key(channel)));
            }
        }
    }

    /// Adds or removes a reaction. Ours may come twice: done here at once, then
    /// confirmed by the server.
    pub(crate) fn react(&mut self, r: &ReactionEvent, add: bool, shown: &Shown, fx: &mut Fx) {
        let me = r.user_id == self.me.id;
        self.change_message(r.channel_id, r.message_id, shown, fx, |m| {
            let known = m.reactions.iter().position(|own| own.emoji.same(&r.emoji));
            let place = known.or_else(|| {
                m.reactions.extend(add.then(|| Reaction { emoji: r.emoji.clone(), ..Default::default() }));
                add.then(|| m.reactions.len() - 1)
            });
            if let Some(own) = place.and_then(|i| m.reactions.get_mut(i)) {
                own.change(r.kind, me, add);
                if !r.burst_colors.is_empty() {
                    own.burst_colors.clone_from(&r.burst_colors);
                }
            }
            m.reactions.retain(|own| own.count > 0);
        });
    }

    fn vote(&mut self, v: &gateway::PollVote, add: bool, shown: &Shown, fx: &mut Fx) {
        let me = v.user_id == self.me.id;
        self.change_message(v.channel_id, v.message_id, shown, fx, |m| {
            let Some(poll) = &mut m.poll else { return };
            let results = poll.results.get_or_insert_default();
            let index = results.answer_counts.iter().position(|a| a.id == v.answer_id).unwrap_or_else(|| {
                results.answer_counts.push(PollAnswerCount { id: v.answer_id, ..Default::default() });
                results.answer_counts.len() - 1
            });
            let answer = &mut results.answer_counts[index];
            if me && answer.me_voted == add {
                return;
            }
            answer.count = if add { answer.count + 1 } else { answer.count.saturating_sub(1) };
            if me {
                answer.me_voted = add;
            }
        });
    }
}
