//! Everything the interface displays, for every instance.

mod apply;
mod arrival;
mod badge;
mod call;
mod expressions;
mod live;
mod members;
mod names;
mod people;
mod reading;
mod ringing;
mod switcher;
mod tree;
mod video;
mod window;

#[cfg(test)]
mod tests;

pub use arrival::Waiting;
pub use badge::{Badge, ChannelSettings, Notification, NotificationKind};
pub use call::{Call, CallEnd, CallStatus, InCall, Sound};
pub use expressions::{ExpressionRules, Locked};
pub use live::{MAX_STAGE_TOPIC, MAX_STATUS, NoSoundboard, Part, Stage};
pub use members::{MemberList, MemberRow};
pub use people::GuildTag;
pub(crate) use reading::Reading;
pub use ringing::{Incoming, PrivateCall};
pub use switcher::{Completion, Found, FoundKind, Order, Sought};
pub use tree::{ChannelRow, Conversation, Friend, FriendList, PostOrder, RailItem, RailView, RowKind, SlowMode};
pub use video::{Sent, Share, ShareSound, VideoEnd, VideoId, VideoStatus, Videos, Watched};
pub use window::{
    Delivery, Edit, Item, LoadFailure, Loading, MAX_MESSAGES, MAX_RECENT, PAGE, SendFailure, Transfer, Window,
};

pub(crate) use apply::{Fx, History, Prepared, Work};
pub(crate) use members::ranges;

use crate::{
    Change,
    config::{InstanceConfig, Saved, Settings},
    panes::PaneId,
    tabs::{Location, Pane, Tabs},
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    time::Instant,
};
use turbocord_client::{CloseReason, DropReason, UserSettings};
use turbocord_model::{
    Channel, ChannelKind, ForumTag, Guild, GuildNotificationSettings, InstanceId, JoinRequest, Key, Member,
    Permissions, Presence, ReadState, Relationship, RelationshipKind, Snowflake, SoundboardSound, User, VoiceState,
    gateway::{Session, VideoLimits},
};
use window::{Ghosts, Recent};

/// Channels whose messages stay in memory. The displayed ones are always among them.
pub const MAX_WINDOWS: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Connection {
    /// Without a token: the user has to log in.
    #[default]
    LoggedOut,
    /// Disconnected by the user.
    Off,
    Connecting,
    Online,
    /// Tries again by itself.
    Waiting {
        until: Instant,
        failures: u32,
        reason: DropReason,
    },
    /// Will not come back without the user.
    Refused(CloseReason),
}

/// One account on one server.
#[derive(Debug)]
pub struct Instance {
    pub config: InstanceConfig,
    pub connection: Connection,
    /// Received its state at least once since the application started.
    pub ready: bool,
    pub me: User,
    pub guilds: HashMap<Snowflake, GuildState>,
    /// The guild of each channel and thread.
    pub(crate) homes: HashMap<Snowflake, Snowflake>,
    pub private_channels: HashMap<Snowflake, Channel>,
    /// The calls going on in those.
    pub calls: HashMap<Snowflake, PrivateCall>,
    /// People met so far, not the whole server.
    pub users: HashMap<Snowflake, User>,
    pub presences: HashMap<Snowflake, Presence>,
    pub relationships: HashMap<Snowflake, Relationship>,
    pub(crate) read_states: HashMap<Snowflake, ReadState>,
    /// By guild; private conversations are under zero.
    pub(crate) notifications: HashMap<Snowflake, GuildNotificationSettings>,
    /// Status and guild order of the account.
    pub account: UserSettings,
    /// Everywhere the account is connected, where the server says it.
    pub sessions: Vec<Session>,
    /// What the server lets people show, when it says so: see [`Self::video_limits`].
    pub(crate) video_limits: Option<VideoLimits>,
    /// The sounds of the soundboard that everybody has. `None` until asked, empty without a soundboard.
    pub sounds: Option<Vec<SoundboardSound>>,
    pub(crate) windows: HashMap<Snowflake, Window>,
    pub(crate) typing: HashMap<Snowflake, Vec<Typist>>,
    /// Guilds as `READY` listed them, until its supplement refers to them.
    order: Vec<Snowflake>,
    /// When we last wrote in channels with a slow mode, in Unix milliseconds.
    pub(crate) wrote_at: HashMap<Snowflake, u64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Typist {
    pub user: Snowflake,
    pub(crate) until: Instant,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct GuildState {
    /// Without its channels, threads, members, voice states and presences, which
    /// are below. Its default level of notifications is always known.
    pub info: Guild,
    pub channels: HashMap<Snowflake, Channel>,
    /// Active threads and posts, and the archived ones that were opened.
    pub threads: HashMap<Snowflake, Channel>,
    /// Members met so far.
    pub members: HashMap<Snowflake, Member>,
    /// The part of the member list being displayed.
    pub member_list: Option<MemberList>,
    pub voice: HashMap<Snowflake, VoiceState>,
    /// Threads we take part in.
    pub(crate) followed: HashSet<Snowflake>,
    /// What became of our answers to its rules, if it has some.
    pub(crate) join_request: Option<JoinRequest>,
    pub badge: Badge,
}

impl Instance {
    pub(crate) fn new(config: InstanceConfig, connection: Connection) -> Self {
        let me = User { id: config.user_id, username: config.username.clone(), ..Default::default() };
        Self {
            config,
            connection,
            ready: false,
            me,
            guilds: HashMap::new(),
            homes: HashMap::new(),
            private_channels: HashMap::new(),
            calls: HashMap::new(),
            users: HashMap::new(),
            presences: HashMap::new(),
            relationships: HashMap::new(),
            read_states: HashMap::new(),
            notifications: HashMap::new(),
            account: UserSettings::default(),
            sessions: Vec::new(),
            video_limits: None,
            sounds: None,
            windows: HashMap::new(),
            typing: HashMap::new(),
            order: Vec::new(),
            wrote_at: HashMap::new(),
        }
    }

    pub fn id(&self) -> InstanceId {
        self.config.id
    }

    pub fn key(&self, id: Snowflake) -> Key {
        Key::new(self.config.id, id)
    }

    pub fn channel(&self, id: Snowflake) -> Option<&Channel> {
        match self.homes.get(&id) {
            Some(guild) => {
                let guild = self.guilds.get(guild)?;
                guild.channels.get(&id).or_else(|| guild.threads.get(&id))
            }
            None => self.private_channels.get(&id),
        }
    }

    pub(crate) fn channel_mut(&mut self, id: Snowflake) -> Option<&mut Channel> {
        match self.homes.get(&id) {
            Some(guild) => {
                let guild = self.guilds.get_mut(guild)?;
                guild.channels.get_mut(&id).or_else(|| guild.threads.get_mut(&id))
            }
            None => self.private_channels.get_mut(&id),
        }
    }

    /// The guild a channel or thread is in.
    pub fn guild_of(&self, channel: Snowflake) -> Option<&GuildState> {
        self.guilds.get(self.homes.get(&channel)?)
    }

    pub fn relationship(&self, user: Snowflake) -> RelationshipKind {
        self.relationships.get(&user).map_or(RelationshipKind::None, |r| r.kind)
    }

    pub fn is_blocked(&self, user: Snowflake) -> bool {
        self.relationship(user) == RelationshipKind::Blocked
    }

    /// Who is in a private conversation, ourselves excluded.
    pub fn recipients<'a>(&'a self, channel: &'a Channel) -> impl Iterator<Item = &'a User> {
        channel.recipient_ids.iter().filter_map(|id| self.users.get(id))
    }

    pub fn permissions(&self, channel: Snowflake) -> Permissions {
        self.permissions_of(channel, self.me.id)
    }

    /// What someone may do in a channel. Nothing for members never met.
    pub fn permissions_of(&self, channel: Snowflake, user: Snowflake) -> Permissions {
        let Some(guild) = self.guild_of(channel) else {
            return if self.private_channels.contains_key(&channel) { PRIVATE } else { Permissions::empty() };
        };
        guild.permissions(channel, user)
    }

    /// Whether we may moderate this member: a higher role is needed.
    pub fn outranks(&self, guild: Snowflake, user: Snowflake) -> bool {
        self.guilds.get(&guild).is_some_and(|g| g.outranks(self.me.id, user))
    }

    /// The instance keeps up with a removal of its own accord.
    pub(crate) fn window_mut(&mut self, channel: Snowflake) -> Option<&mut Window> {
        self.windows.get_mut(&channel)
    }
}

/// What everyone may do in a private conversation.
const PRIVATE: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::SEND_MESSAGES)
    .union(Permissions::READ_MESSAGE_HISTORY)
    .union(Permissions::ADD_REACTIONS)
    .union(Permissions::ATTACH_FILES)
    .union(Permissions::EMBED_LINKS)
    .union(Permissions::MENTION_EVERYONE)
    .union(Permissions::STREAM)
    .union(Permissions::USE_EXTERNAL_EMOJIS)
    .union(Permissions::USE_EXTERNAL_STICKERS)
    .union(Permissions::USE_APPLICATION_COMMANDS)
    .union(Permissions::SEND_VOICE_MESSAGES)
    .union(Permissions::SEND_POLLS)
    .union(Permissions::CONNECT)
    .union(Permissions::SPEAK);

impl GuildState {
    fn member_roles(&self, user: Snowflake) -> &[Snowflake] {
        self.members.get(&user).map_or(&[], |m| &m.roles)
    }

    /// Guild-wide permissions, before those of any channel.
    pub fn base_permissions(&self, user: Snowflake) -> Permissions {
        Permissions::in_guild(self.info.id, self.info.owner_id, &self.info.roles, user, self.member_roles(user))
    }

    pub fn permissions(&self, channel: Snowflake, user: Snowflake) -> Permissions {
        self.permissions_from(self.base_permissions(user), channel, user)
    }

    /// Same as [`Self::permissions`], for many channels in a row.
    pub(crate) fn permissions_from(&self, base: Permissions, channel: Snowflake, user: Snowflake) -> Permissions {
        let thread = self.threads.get(&channel);
        let id = thread.map_or(Some(channel), |t| t.parent_id);
        let Some(channel) = id.and_then(|id| self.channels.get(&id)) else { return Permissions::empty() };
        let mut allowed = base.in_channel(self.info.id, channel, user, self.member_roles(user));
        if thread.is_some() {
            allowed.set(Permissions::SEND_MESSAGES, allowed.contains(Permissions::SEND_MESSAGES_IN_THREADS));
        }
        let until = self.members.get(&user).and_then(|m| m.communication_disabled_until.as_deref());
        let quiet = until.and_then(crate::clock::parse_iso).is_some_and(|until| until > crate::clock::now_ms());
        if !allowed.contains(Permissions::ADMINISTRATOR) && (quiet || self.is_pending(user)) {
            allowed &= Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY;
        }
        allowed
    }

    /// The position of someone's highest role: one only acts upon what is below.
    pub fn rank(&self, user: Snowflake) -> i32 {
        if self.info.owner_id == Some(user) {
            return i32::MAX;
        }
        let mine = self.member_roles(user);
        self.info.roles.iter().filter(|r| mine.contains(&r.id)).map(|r| r.position).max().unwrap_or(0)
    }

    pub fn outranks(&self, user: Snowflake, other: Snowflake) -> bool {
        self.rank(user) > self.rank(other)
    }

    pub fn tag(&self, forum: Snowflake, tag: Snowflake) -> Option<&ForumTag> {
        self.channels.get(&forum)?.available_tags.iter().find(|t| t.id == tag)
    }
}

/// What the window shows, told by the interface.
#[derive(Clone, PartialEq, Debug)]
pub struct View {
    /// Whether anything is drawn. When not, only badges and notices are sent.
    pub visible: bool,
    /// Whether the window has the keyboard: messages arriving are read.
    pub focused: bool,
    /// Whether there is only room for the active pane.
    pub alone: bool,
    /// The panes with the end of their conversation on screen. Unknown, hence absent,
    /// from the moment another one opens there until the interface has laid it out.
    pub at_bottom: BTreeSet<PaneId>,
    /// Whether a page, such as the settings, hides the conversations.
    pub covered: bool,
    /// Lines of the member list on screen, or `None` when it is hidden.
    pub members: Option<[u32; 2]>,
    /// People whose status matters, such as the one of an open profile.
    pub watched: BTreeSet<Key>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            visible: true,
            focused: true,
            alone: false,
            at_bottom: BTreeSet::new(),
            covered: false,
            members: None,
            watched: BTreeSet::new(),
        }
    }
}

impl View {
    pub fn set_at_bottom(&mut self, pane: PaneId, at_bottom: bool) {
        if at_bottom {
            self.at_bottom.insert(pane);
        } else {
            self.at_bottom.remove(&pane);
        }
    }
}

/// What the panes show of one instance, for what is worth telling the interface.
#[derive(Debug, Default)]
pub(crate) struct Shown {
    channels: Vec<Snowflake>,
    guilds: Vec<Snowflake>,
    /// The friends, or a private conversation.
    private: bool,
    /// The one of the active pane, whose members are listed.
    active: Option<Snowflake>,
}

impl Shown {
    pub fn channel(&self, id: Snowflake) -> bool {
        self.channels.contains(&id)
    }
    pub fn guild(&self, id: Snowflake) -> bool {
        self.guilds.contains(&id)
    }
}

/// The state of the application. It never holds a token.
#[derive(Debug, Default)]
pub struct State {
    pub settings: Settings,
    pub saved: Saved,
    /// In the order of the guild rail.
    pub instances: Vec<Instance>,
    /// The one going on, of any instance: there is never a second one.
    pub call: Option<Call>,
    /// Our devices, during a call or a test of the microphone.
    pub sound: Sound,
    /// The screens and cameras of that call.
    pub videos: Videos,
    /// Some secrets could not be stored in the system keyring.
    pub secrets_for_session_only: bool,
    /// GIF providers whose key the user gave.
    pub gif_keys: BTreeSet<crate::gif::GifSource>,
    pub view: View,
    /// What is being played on this computer, when it is looked for.
    pub playing: Option<turbocord_client::Game>,
    /// How many times another place came on screen in each pane, see [`Self::moves`].
    moves: HashMap<PaneId, u64>,
    /// Receives who is typing everywhere, and not only where we are.
    pub(crate) typing_everywhere: bool,
    ghosts: Ghosts,
    recent: Recent,
    /// Channels of a tab that the server did not mention, such as an archived
    /// thread, and whether asking for them failed.
    pub(crate) sought: HashMap<Key, bool>,
    uses: u64,
}

impl State {
    pub fn instance(&self, id: InstanceId) -> Option<&Instance> {
        self.instances.iter().find(|i| i.config.id == id)
    }

    pub(crate) fn instance_mut(&mut self, id: InstanceId) -> Option<&mut Instance> {
        self.instances.iter_mut().find(|i| i.config.id == id)
    }

    pub fn guild(&self, key: Key) -> Option<&GuildState> {
        self.instance(key.instance)?.guilds.get(&key.id)
    }

    /// A channel, a thread or a private conversation.
    pub fn channel(&self, key: Key) -> Option<&Channel> {
        self.instance(key.instance)?.channel(key.id)
    }

    /// The guild a channel or thread is in.
    pub fn guild_of(&self, channel: Key) -> Option<Key> {
        self.instance(channel.instance)?.homes.get(&channel.id).map(|id| channel.with(*id))
    }

    pub fn user(&self, key: Key) -> Option<&User> {
        let instance = self.instance(key.instance)?;
        if instance.me.id == key.id { Some(&instance.me) } else { instance.users.get(&key.id) }
    }

    pub fn permissions(&self, channel: Key) -> Permissions {
        self.instance(channel.instance).map_or(Permissions::empty(), |i| i.permissions(channel.id))
    }

    /// The messages in memory for a channel.
    pub fn messages(&self, channel: Key) -> Option<&Window> {
        self.instance(channel.instance)?.windows.get(&channel.id)
    }

    pub fn tabs(&self) -> &Tabs {
        &self.saved.tabs
    }

    /// The panes that the window has room for, whether it is visible or not.
    pub fn laid_out(&self) -> impl Iterator<Item = &Pane> {
        let (alone, active) = (self.view.alone, self.tabs().active_pane().id);
        self.tabs().panes().iter().filter(move |p| !alone || p.id == active)
    }

    /// The panes in front of the user.
    fn on_screen(&self) -> impl Iterator<Item = &Pane> {
        self.laid_out().filter(|_| self.view.visible)
    }

    /// How many times another place came on screen in a pane: each time, the
    /// interface has to say again whether it shows the end, even when it is back
    /// where it was.
    pub fn moves(&self, pane: PaneId) -> u64 {
        self.moves.get(&pane).copied().unwrap_or(0)
    }

    /// Another place came on screen there. Where its reader is, only the interface
    /// knows once it is laid out: until then nothing new counts as read.
    pub(crate) fn moved(&mut self, pane: PaneId) {
        self.view.at_bottom.remove(&pane);
        *self.moves.entry(pane).or_default() += 1;
    }

    /// Forgets the panes that were closed.
    pub(crate) fn forget_panes(&mut self) {
        let tabs = &self.saved.tabs;
        self.moves.retain(|id, _| tabs.pane(*id).is_some());
        self.view.at_bottom.retain(|id| tabs.pane(*id).is_some());
    }

    /// The channel of the active pane, if the window shows anything.
    pub fn shown_channel(&self) -> Option<Key> {
        self.view.visible.then(|| self.tabs().active().location.channel()).flatten()
    }

    /// Every channel in front of the user, each one once.
    pub fn shown_channels(&self) -> Vec<Key> {
        let mut found = Vec::new();
        for channel in self.on_screen().filter_map(|p| p.active().location.channel()) {
            if !found.contains(&channel) {
                found.push(channel);
            }
        }
        found
    }

    /// Whether a channel is on screen, in any pane.
    pub fn shows(&self, channel: Key) -> bool {
        self.on_screen().any(|p| p.active().location.channel() == Some(channel))
    }

    /// The guild a place is in.
    pub fn guild_at(&self, location: &Location) -> Option<Key> {
        match location {
            Location::Channel(key) => self.guild_of(*key),
            Location::Guild(key) => Some(*key),
            _ => None,
        }
    }

    /// The guild whose channels are on screen: the one of the active pane.
    pub fn shown_guild(&self) -> Option<Key> {
        if !self.view.visible {
            return None;
        }
        self.guild_at(&self.tabs().active().location)
    }

    /// Whether the list of private conversations is on screen.
    pub fn shows_private_channels(&self) -> bool {
        self.view.visible && self.is_private(&self.tabs().active().location)
    }

    fn is_private(&self, location: &Location) -> bool {
        match location {
            Location::Friends => true,
            page if page.is_requests() => true,
            Location::Channel(key) => self.guild_of(*key).is_none(),
            _ => false,
        }
    }

    pub(crate) fn shown(&self, id: InstanceId) -> Shown {
        let mut shown =
            Shown { active: self.shown_channel().filter(|c| c.instance == id).map(|c| c.id), ..Shown::default() };
        for location in self.on_screen().map(|p| &p.active().location) {
            shown.channels.extend(location.channel().filter(|c| c.instance == id).map(|c| c.id));
            shown.guilds.extend(self.guild_at(location).filter(|g| g.instance == id).map(|g| g.id));
            shown.private |= self.is_private(location);
        }
        shown
    }

    /// People typing in a channel, ourselves excluded.
    pub fn typing(&self, channel: Key) -> impl Iterator<Item = Key> {
        let now = Instant::now();
        let list = self.instance(channel.instance).and_then(|i| i.typing.get(&channel.id));
        list.into_iter().flatten().filter(move |t| t.until > now).map(move |t| channel.with(t.user))
    }

    /// Channels of a guild where someone is typing.
    pub fn typing_in_guild(&self, guild: Key) -> Vec<Key> {
        let Some(instance) = self.instance(guild.instance) else { return Vec::new() };
        let here = |id: &&Snowflake| instance.homes.get(id) == Some(&guild.id);
        let ids = instance.typing.keys().filter(here).map(|id| guild.with(*id));
        ids.filter(|c| self.typing(*c).next().is_some()).collect()
    }

    pub fn draft(&self, channel: Key) -> Option<&str> {
        self.saved.drafts.iter().find(|(k, _)| *k == channel).map(|(_, text)| text.as_str())
    }

    pub(crate) fn set_draft(&mut self, channel: Key, text: String) {
        const MAX_DRAFTS: usize = 100;
        self.saved.drafts.retain(|(k, _)| *k != channel);
        // A message field learns that an account was removed after it is.
        if self.instance(channel.instance).is_none() {
            return;
        }
        if !text.trim().is_empty() {
            self.saved.drafts.push((channel, text));
        }
        let excess = self.saved.drafts.len().saturating_sub(MAX_DRAFTS);
        self.saved.drafts.drain(..excess);
    }

    pub(crate) fn remember_channel(&mut self, guild: Key, channel: Snowflake) {
        self.saved.last_channels.retain(|(k, _)| *k != guild);
        self.saved.last_channels.push((guild, channel));
    }

    /// Where to go when opening a guild: where we were, or its first channel.
    pub fn entrance(&self, guild: Key) -> Location {
        let last = self.saved.last_channels.iter().find(|(k, _)| *k == guild).map(|(_, id)| *id);
        let first = || {
            let rows = self.channel_rows(guild, true);
            let kind = |row: &ChannelRow| self.channel(row.key).map(|c| c.kind);
            rows.iter()
                .find(|r| kind(r).is_some_and(|k| matches!(k, ChannelKind::Text | ChannelKind::Announcement)))
                .map(|r| r.key.id)
        };
        last.filter(|id| self.permissions(guild.with(*id)).contains(Permissions::VIEW_CHANNEL))
            .or_else(first)
            .map_or(Location::Guild(guild), |id| Location::Channel(guild.with(id)))
    }

    // ---- Windows ----

    /// The window of a channel about to be shown, created when needed. Returns
    /// whether it has to be loaded.
    pub(crate) fn open_window(&mut self, channel: Key) -> bool {
        self.uses += 1;
        let used = self.uses;
        let ghosts: Vec<_> = self.ghosts.of(channel).collect();
        let Some(instance) = self.instance_mut(channel.instance) else { return false };
        let Some(info) = instance.channel(channel.id) else { return false };
        if !info.kind.has_messages() {
            return false;
        }
        let last = info.last_message_id;
        let read = instance.read_state(channel.id);
        let unread = instance.is_unread(channel.id);
        let window = instance.windows.entry(channel.id).or_default();
        window.used = used;
        if unread && window.divider.is_none() {
            window.divider = Some(read);
        }
        window.restore(ghosts.into_iter());
        if window.ready && window.has_newer && !window.loading.all {
            // Stops before the present anyway: whoever reads there stays there, and
            // scrolling brings the rest.
            window.stop_short();
            window.stale = false;
        }
        // Without a subscription a guild only announces that a channel moved on.
        if window.is_behind(last) {
            window.lose_track(instance.me.id);
            window.checked = last;
        }
        let load = !window.ready || window.stale;
        // Until it is done, whatever happens to the request.
        window.stale = load;
        // Not in a loop: a failure waits for the user, or for the next connection.
        let load = load && window.failure.is_none();
        self.evict_windows();
        load
    }

    fn evict_windows(&mut self) {
        let shown: Vec<_> = self.laid_out().filter_map(|p| p.active().location.channel()).collect();
        loop {
            let all = self.instances.iter().flat_map(|i| i.windows.iter().map(|(id, w)| (i.key(*id), w)));
            let (count, oldest) = all.fold((0, None), |(n, oldest): (usize, Option<(u64, Key)>), (key, w)| {
                let candidate = (w.used, key);
                let keep = shown.contains(&key) || w.is_unsent();
                (n + 1, if keep { oldest } else { Some(oldest.map_or(candidate, |o| o.min(candidate))) })
            });
            let Some((_, key)) = oldest.filter(|_| count > MAX_WINDOWS) else { break };
            if let Some(instance) = self.instance_mut(key.instance) {
                instance.windows.remove(&key.id);
            }
        }
    }

    /// A message in memory, whether its channel is open or not.
    pub fn message(&self, channel: Key, id: Snowflake) -> Option<&std::sync::Arc<Item>> {
        self.messages(channel).and_then(|w| w.get(id)).or_else(|| self.recent.get(channel, id))
    }

    /// Removes a deleted message that was kept.
    pub(crate) fn forget_ghost(&mut self, channel: Key, id: Snowflake) -> bool {
        let found = self.ghosts.remove(channel, id);
        if found && let Some(window) = self.instance_mut(channel.instance).and_then(|i| i.window_mut(channel.id)) {
            window.remove(id);
        }
        found
    }

    /// What the settings say of the past of a message: whether it stays once deleted, and its former
    /// texts once edited.
    pub(crate) fn remembers(&self, channel: Key, message: &turbocord_model::Message) -> (bool, bool) {
        let features = &self.settings.features;
        let ours = self.instance(channel.instance).is_some_and(|i| i.me.id == message.author.id);
        let wanted = (features.keep_own || !ours) && (features.keep_bots || !message.author.bot);
        (wanted && features.keep_deleted, wanted && features.keep_edits)
    }

    /// Whether messages of channels that are not open have to be remembered for that.
    pub(crate) fn looks_back(&self) -> bool {
        self.settings.features.keep_deleted || self.settings.features.keep_edits
    }

    /// Forgets every deleted message that was kept. Returns where there were some.
    pub(crate) fn forget_ghosts(&mut self) -> BTreeSet<Key> {
        let all: Vec<_> = self.ghosts.all().collect();
        for (channel, id) in &all {
            self.forget_ghost(*channel, *id);
        }
        all.into_iter().map(|(channel, _)| channel).collect()
    }

    /// Forgets the former texts of every message. Returns where there were some.
    pub(crate) fn forget_edits(&mut self) -> BTreeSet<Key> {
        let mut found = BTreeSet::new();
        for instance in &mut self.instances {
            let id = instance.config.id;
            for (channel, window) in &mut instance.windows {
                let edited: Vec<_> = window.iter().filter(|i| !i.edits.is_empty()).map(|i| i.message.id).collect();
                for message in edited {
                    if let Some(item) = window.get_mut(message) {
                        item.edits.clear();
                        found.insert(Key::new(id, *channel));
                    }
                }
            }
        }
        self.recent.forget_edits();
        found
    }

    /// Deleted messages kept in memory.
    pub fn ghosts(&self) -> usize {
        self.ghosts.len()
    }

    /// Messages remembered for channels that are not open.
    pub fn recent_messages(&self) -> usize {
        self.recent.len()
    }

    pub(crate) fn remove_instance(&mut self, id: InstanceId) {
        self.instances.retain(|i| i.config.id != id);
        self.ghosts.forget_instance(id);
        self.recent.forget_instance(id);
        let saved = &mut self.saved;
        saved.tabs.forget(|l| match l {
            Location::Channel(key) | Location::Guild(key) => key.instance == id,
            _ => false,
        });
        saved.rail.retain(|r| r.instance != id);
        saved.collapsed.retain(|k| k.instance != id);
        saved.hide_muted.retain(|k| k.instance != id);
        saved.last_channels.retain(|(k, _)| k.instance != id);
        saved.drafts.retain(|(k, _)| k.instance != id);
        saved.favourite_sounds.retain(|k| k.instance != id);
        self.settings.notifications.muted_instances.remove(&id);
        self.settings.voice.people.retain(|p| p.person.instance != id);
    }

    /// Whether the server says that this channel does not exist, or not for us.
    pub fn is_gone(&self, channel: Key) -> bool {
        self.channel(channel).is_none() && self.sought.get(&channel) == Some(&true)
    }

    /// After a connection came back.
    pub(crate) fn forget_failures(&mut self, id: InstanceId) {
        self.sought.retain(|k, _| k.instance != id);
        if let Some(instance) = self.instance_mut(id) {
            instance.windows.values_mut().for_each(|w| w.failure = None);
        }
    }

    /// Everything to draw again after the window was hidden.
    pub(crate) fn all_changes(&self) -> Vec<Change> {
        let mut all = vec![
            Change::Instances,
            Change::Guilds,
            Change::PrivateChannels,
            Change::Presence,
            Change::Relationships,
            Change::Tabs,
            Change::Call,
            Change::Voice,
        ];
        for location in self.on_screen().map(|p| &p.active().location) {
            all.extend(location.channel().into_iter().flat_map(|c| [Change::Messages(c), Change::Typing(c)]));
            all.extend(self.guild_at(location).into_iter().flat_map(|g| [Change::Channels(g), Change::Members(g)]));
        }
        all
    }
}
