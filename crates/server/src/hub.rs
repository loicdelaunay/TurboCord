//! Who is connected, and who gets which event.
//!
//! Changes are published by whoever holds the database writer, so every client
//! sees them in the order in which they were made.

use crate::{
    error::Result,
    gateway::session::{ListView, Packet, Session},
    guild::GuildState,
    voice::states::Presence as InVoice,
};
use parking_lot::Mutex;
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};
use turbocord_model::{gateway::close, *};

const MAX_SESSIONS_PER_USER: usize = 10;

/// Who may receive an event.
#[derive(Clone)]
pub enum Audience {
    Users(Vec<Snowflake>),
    /// Every member.
    Guild(Snowflake),
    /// Members with a permission, guild-wide or in a channel.
    Holders {
        guild: Snowflake,
        channel: Option<Snowflake>,
        perms: Permissions,
    },
    /// Those who see `channel`. For a private thread, `only` lists its members:
    /// the others need to be able to manage threads.
    Channel {
        guild: Snowflake,
        channel: Snowflake,
        only: Option<Vec<Snowflake>>,
    },
}

impl Audience {
    pub fn user(id: Snowflake) -> Self {
        Self::Users(vec![id])
    }
}

/// A user with at least one session.
struct Online {
    sessions: Vec<Arc<Session>>,
    friends: HashSet<Snowflake>,
    status: Status,
    activities: Vec<Activity>,
}

impl Online {
    /// As others see it.
    fn status(&self) -> Status {
        if self.status == Status::Invisible { Status::Offline } else { self.status }
    }

    fn presence(&self, user: Snowflake) -> Presence {
        let status = self.status();
        let activities = if status == Status::Offline { Vec::new() } else { self.activities.clone() };
        Presence { user: Some(PartialUser { id: user }), status, activities, ..Default::default() }
    }
}

#[derive(Default)]
struct Inner {
    online: HashMap<Snowflake, Online>,
    sessions: HashMap<String, Arc<Session>>,
    /// At least those with a connected member.
    guilds: HashMap<Snowflake, Arc<GuildState>>,
    /// Who is in a voice channel. One place for each account.
    voices: BTreeMap<Snowflake, InVoice>,
    /// What voice channels say of themselves, until everybody has left.
    statuses: HashMap<Snowflake, String>,
}

#[derive(Default)]
pub struct Hub(Mutex<Inner>);

impl Inner {
    fn send(&self, user: Snowflake, packet: &Arc<Packet>) {
        if let Some(online) = self.online.get(&user) {
            online.sessions.iter().for_each(|s| s.push(packet));
        }
    }

    fn publish(&self, audience: &Audience, packet: &Arc<Packet>) {
        let to_members = |guild: &Snowflake, admits: &dyn Fn(&GuildState, Snowflake) -> bool| {
            let Some(g) = self.guilds.get(guild) else { return };
            for user in self.online.keys().filter(|u| g.members.contains_key(u) && admits(g, **u)) {
                self.send(*user, packet);
            }
        };
        match audience {
            Audience::Users(users) => users.iter().for_each(|u| self.send(*u, packet)),
            Audience::Guild(id) => to_members(id, &|_, _| true),
            Audience::Holders { guild, channel, perms } => to_members(guild, &|g, u| {
                channel.map_or_else(|| g.permissions(u), |c| g.channel_permissions(u, c)).contains(*perms)
            }),
            Audience::Channel { guild, channel, only } => to_members(guild, &|g, u| match only {
                None => g.can_see(u, *channel),
                Some(users) => {
                    let perms = g.channel_permissions(u, *channel);
                    perms.contains(Permissions::VIEW_CHANNEL)
                        && (users.contains(&u) || perms.contains(Permissions::MANAGE_THREADS))
                }
            }),
        }
    }
}

/// Channels that just became visible to a connected user, or stopped being so.
pub struct Revealed {
    pub user: Snowflake,
    pub channels: Vec<Snowflake>,
    pub hidden: Vec<Snowflake>,
}

impl Hub {
    pub fn guild(&self, id: Snowflake) -> Option<Arc<GuildState>> {
        self.0.lock().guilds.get(&id).cloned()
    }

    /// Replaces a guild after a change, showing and hiding channels for the
    /// members whose access changed.
    pub fn replace_guild(&self, id: Snowflake, new: Option<Arc<GuildState>>) -> Result<Vec<Revealed>> {
        let mut inner = self.0.lock();
        let old = match &new {
            Some(g) => inner.guilds.insert(id, g.clone()),
            None => inner.guilds.remove(&id),
        };
        let mut revealed = Vec::new();
        for gone in old.iter().flat_map(|g| g.channels.keys()) {
            if !new.as_ref().is_some_and(|new| new.channels.contains_key(gone)) {
                inner.statuses.remove(gone);
            }
        }
        let (Some(old), Some(new)) = (old, new) else { return Ok(revealed) };
        let mut packets: HashMap<(Snowflake, bool), Arc<Packet>> = HashMap::new();
        let ids: HashSet<_> = old.channels.keys().chain(new.channels.keys()).copied().collect();
        for user in inner.online.keys().filter(|u| old.members.contains_key(u) && new.members.contains_key(u)) {
            let (mut shown, mut hidden) = (Vec::new(), Vec::new());
            for channel in &ids {
                let (before, after) = (old.can_see(*user, *channel), new.can_see(*user, *channel));
                if before == after {
                    continue;
                }
                let state = if after { &new } else { &old };
                let (Some(c), name) =
                    (state.channels.get(channel), if after { "CHANNEL_CREATE" } else { "CHANNEL_DELETE" })
                else {
                    continue;
                };
                let packet = match packets.get(&(*channel, after)) {
                    Some(p) => p.clone(),
                    None => {
                        let c = Channel { status: inner.statuses.get(channel).cloned(), ..c.clone() };
                        packets.entry((*channel, after)).insert_entry(Packet::new(name, &c)?).get().clone()
                    }
                };
                inner.send(*user, &packet);
                if after { &mut shown } else { &mut hidden }.push(*channel);
            }
            if !(shown.is_empty() && hidden.is_empty()) {
                revealed.push(Revealed { user: *user, channels: shown, hidden });
            }
        }
        Ok(revealed)
    }

    pub fn publish(&self, audience: &Audience, packet: &Arc<Packet>) {
        self.0.lock().publish(audience, packet);
    }

    pub fn set_friends(&self, user: Snowflake, friends: Vec<Snowflake>) {
        if let Some(online) = self.0.lock().online.get_mut(&user) {
            online.friends = friends.into_iter().collect();
        }
    }

    // ---- Sessions ---------------------------------------------------------

    /// Registers a session. The caller holds the database writer: nothing can
    /// happen between the snapshot the client gets and the events that follow.
    pub fn open(
        &self,
        session: Arc<Session>,
        guilds: Vec<Arc<GuildState>>,
        friends: Vec<Snowflake>,
        presence: Option<(Status, Vec<Activity>)>,
    ) {
        let mut inner = self.0.lock();
        inner.guilds.extend(guilds.into_iter().map(|g| (g.id, g)));
        let online = inner.online.entry(session.user).or_insert_with(|| Online {
            sessions: Vec::new(),
            friends: HashSet::new(),
            status: Status::Online,
            activities: Vec::new(),
        });
        online.friends = friends.into_iter().collect();
        if let Some((status, activities)) = presence {
            (online.status, online.activities) = (status, activities);
        }
        online.sessions.push(session.clone());
        let extra = (online.sessions.len() > MAX_SESSIONS_PER_USER).then(|| online.sessions.remove(0));
        if let Some(old) = extra {
            old.end(close::SESSION_TIMED_OUT);
            inner.sessions.remove(&old.id);
        }
        inner.sessions.insert(session.id.clone(), session);
    }

    pub fn session(&self, id: &str) -> Option<Arc<Session>> {
        self.0.lock().sessions.get(id).cloned()
    }

    /// Returns whether the user just went offline.
    pub fn close(&self, session: &Session) -> bool {
        let mut inner = self.0.lock();
        if inner.sessions.remove(&session.id).is_none() {
            return false;
        }
        let Some(online) = inner.online.get_mut(&session.user) else { return false };
        online.sessions.retain(|s| s.id != session.id);
        let gone = online.sessions.is_empty();
        if gone {
            inner.online.remove(&session.user);
        }
        gone
    }

    /// Cuts the sessions of a user that `matches`, as their token is dead.
    pub fn sign_out(&self, user: Snowflake, matches: impl Fn(Snowflake) -> bool) {
        if let Some(online) = self.0.lock().online.get(&user) {
            online.sessions.iter().filter(|s| matches(s.login)).for_each(|s| s.end(close::AUTHENTICATION_FAILED));
        }
    }

    pub fn end_all(&self, code: u16) {
        self.0.lock().sessions.values().for_each(|s| s.end(code));
    }

    // ---- Presence ---------------------------------------------------------

    pub fn set_presence(&self, user: Snowflake, status: Status, activities: Vec<Activity>) {
        if let Some(online) = self.0.lock().online.get_mut(&user) {
            (online.status, online.activities) = (status, activities);
        }
    }

    /// Tells friends and fellow members, each once. Returns the guilds concerned.
    pub fn announce_presence(&self, user: Snowflake) -> Result<Vec<Snowflake>> {
        let inner = self.0.lock();
        let offline = || Presence { user: Some(PartialUser { id: user }), ..Default::default() };
        let mut presence = inner.online.get(&user).map_or_else(offline, |o| o.presence(user));
        let packet = Packet::new("PRESENCE_UPDATE", &presence)?;
        let mut told: HashSet<Snowflake> = HashSet::from([user]);
        for (id, online) in &inner.online {
            if online.friends.contains(&user) && told.insert(*id) {
                inner.send(*id, &packet);
            }
        }
        let mut guilds = Vec::new();
        for guild in inner.guilds.values().filter(|g| g.members.contains_key(&user)) {
            guilds.push(guild.id);
            presence.guild_id = Some(guild.id);
            let packet = Packet::new("PRESENCE_UPDATE", &presence)?;
            for id in inner.online.keys().filter(|id| guild.members.contains_key(id)) {
                if told.insert(*id) {
                    inner.send(*id, &packet);
                }
            }
        }
        // Its own devices need to know about "invisible" too.
        if let Some(online) = inner.online.get(&user) {
            let own = json!({"user": {"id": user}, "status": online.status, "activities": online.activities});
            inner.send(user, &Packet::new("PRESENCE_UPDATE", &own)?);
        }
        Ok(guilds)
    }

    /// Presences of those among `users` who are not offline.
    pub fn presences(&self, users: impl IntoIterator<Item = Snowflake>) -> Vec<Presence> {
        let inner = self.0.lock();
        users
            .into_iter()
            .filter_map(|u| inner.online.get(&u).map(|o| o.presence(u)))
            .filter(|p| p.status != Status::Offline)
            .collect()
    }

    // ---- Voice --------------------------------------------------------------

    pub fn voice(&self, user: Snowflake) -> Option<InVoice> {
        self.0.lock().voices.get(&user).cloned()
    }

    pub fn voices(&self, matches: impl Fn(&VoiceState) -> bool) -> Vec<InVoice> {
        self.0.lock().voices.values().filter(|v| matches(&v.state)).cloned().collect()
    }

    pub fn voice_status(&self, channel: Snowflake) -> Option<String> {
        self.0.lock().statuses.get(&channel).cloned()
    }

    /// Whether it was another one. Nobody is told.
    pub fn set_voice_status(&self, channel: Snowflake, status: Option<String>) -> bool {
        let statuses = &mut self.0.lock().statuses;
        let before = match status.clone() {
            Some(status) => statuses.insert(channel, status),
            None => statuses.remove(&channel),
        };
        before != status
    }

    /// Writes in channels what they say of themselves, which is not in the database.
    pub fn write_statuses(&self, channels: &mut [Channel]) {
        let statuses = &self.0.lock().statuses;
        for channel in channels {
            channel.status = statuses.get(&channel.id).cloned();
        }
    }

    /// How many people are in a voice channel, then in this one, `except` left out.
    pub fn count_voices(&self, channel: Snowflake, except: Snowflake) -> (u32, u32) {
        let inner = self.0.lock();
        let others = || inner.voices.iter().filter(|(user, _)| **user != except);
        let here = others().filter(|(_, v)| v.state.channel_id == Some(channel));
        (others().count() as u32, here.count() as u32)
    }

    /// Puts someone in a voice channel, or takes them out of it. Those who see that channel are
    /// told, and those who only saw the former one are told that they left. Another guild, or
    /// another conversation, is another list: whoever saw them in the former one is told too, first.
    /// `people` are those of the former channel and of the new one, for conversations.
    pub fn set_voice(
        &self,
        user: Snowflake,
        new: Option<InVoice>,
        member: Option<Member>,
        people: [Vec<Snowflake>; 2],
    ) -> Result<()> {
        let mut inner = self.0.lock();
        let old = match new.clone() {
            Some(v) => inner.voices.insert(user, v),
            None => inner.voices.remove(&user),
        };
        let place = |v: &Option<InVoice>| v.as_ref().and_then(|v| Some((v.state.guild_id, v.state.channel_id?)));
        let (from, to) = (place(&old), place(&new));
        let elsewhere = from.zip(to).is_some_and(|(from, to)| from.0 != to.0 || from.0.is_none() && from != to);
        let gone = old.as_ref().filter(|_| elsewhere).map(|v| v.state.guild_id);
        let Some(last) = new.or(old) else { return Ok(()) };
        // Named after the device that took the place.
        let gone = gone.map(|guild_id| VoiceState { guild_id, channel_id: None, ..last.state.clone() });
        let gone = gone.map(|state| Packet::new("VOICE_STATE_UPDATE", &state)).transpose()?;
        let shown = VoiceState { member: member.map(Box::new), ..last.state };
        let left = Packet::new("VOICE_STATE_UPDATE", &VoiceState { channel_id: None, ..shown.clone() })?;
        let here = Packet::new("VOICE_STATE_UPDATE", &shown)?;
        let [before, after] = &people;
        let sees = |place: Option<(Option<Snowflake>, Snowflake)>, people: &[Snowflake], viewer: Snowflake| match place
        {
            Some((Some(guild), channel)) => inner.guilds.get(&guild).is_some_and(|g| g.can_see(viewer, channel)),
            Some((None, _)) => people.contains(&viewer),
            None => false,
        };
        for viewer in inner.online.keys() {
            let was_there = sees(from, before, *viewer) || *viewer == user;
            if let Some(gone) = gone.as_ref().filter(|_| was_there) {
                inner.send(*viewer, gone);
            }
            if sees(to, after, *viewer) || (*viewer == user && to.is_some()) {
                inner.send(*viewer, &here);
            } else if was_there && gone.is_none() {
                inner.send(*viewer, &left);
            }
        }
        Ok(())
    }

    // ---- Member lists -----------------------------------------------------

    /// Sessions looking at the member list of a guild, with what they watch.
    pub fn watchers(&self, guild: Snowflake) -> Vec<(Arc<Session>, Vec<ListView>)> {
        let inner = self.0.lock();
        inner.sessions.values().map(|s| (s.clone(), s.views(guild))).filter(|(_, v)| !v.is_empty()).collect()
    }
}
