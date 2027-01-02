//! Calls of private conversations and groups, whether we are in them or not, and who calls us.

use super::{CallStatus, Connection, Fx, Instance, Notification, NotificationKind, State};
use crate::{Change, Key, Notice};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    time::{Duration, Instant},
};
use turbocord_audio::Ring;
use turbocord_model::{ChannelKind, InstanceId, Permissions, Snowflake, Status, VoiceState, gateway};

/// A server says when to stop, sooner than this. One that does not must not ring for ever.
const LONGEST: Duration = Duration::from_secs(60);
/// Known at the same time on one instance.
const MOST: usize = 200;

/// A call going on in a private conversation.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PrivateCall {
    /// The one that tells about it in the conversation.
    pub message: Option<Snowflake>,
    /// Those being called, who did not answer yet.
    pub ringing: BTreeSet<Snowflake>,
    /// Who is there, as the server shows them.
    pub people: BTreeMap<Snowflake, VoiceState>,
    /// Since when it rings here.
    rung: Option<Instant>,
    /// Refused here, or rang for too long: until the server stops calling us.
    hushed: bool,
    /// We were called, and neither came nor refused.
    missed: bool,
}

/// A call that rings here.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Incoming {
    pub channel: Key,
    /// Who is in it already.
    pub people: Vec<Snowflake>,
}

impl State {
    /// The call going on in a private conversation.
    pub fn private_call(&self, channel: Key) -> Option<&PrivateCall> {
        self.instance(channel.instance)?.calls.get(&channel.id)
    }

    /// Who the server shows in a voice channel, or in the call of a conversation.
    pub fn voice_states(&self, channel: Key) -> Vec<&VoiceState> {
        let Some(instance) = self.instance(channel.instance) else { return Vec::new() };
        match instance.guild_of(channel.id) {
            Some(guild) => guild.voice.values().filter(|v| v.channel_id == Some(channel.id)).collect(),
            None => instance.calls.get(&channel.id).into_iter().flat_map(|call| call.people.values()).collect(),
        }
    }

    /// The voice channels of a guild where there is someone, among those we can see, from top to
    /// bottom.
    pub fn talking_in(&self, guild: Key) -> Vec<(Key, Vec<&VoiceState>)> {
        let Some(known) = self.guild(guild).filter(|g| !g.voice.is_empty()) else { return Vec::new() };
        let mut places: HashMap<Snowflake, Vec<&VoiceState>> = HashMap::new();
        for voice in known.voice.values() {
            places.entry(voice.channel_id.unwrap_or_default()).or_default().push(voice);
        }
        let seen = |id: &Snowflake| self.permissions(guild.with(*id)).contains(Permissions::VIEW_CHANNEL);
        let mut places: Vec<_> = places.into_iter().filter(|(id, _)| seen(id)).collect();
        places.sort_by_key(|(id, _)| (known.channels.get(id).map(|c| c.position), *id));
        places.into_iter().map(|(id, people)| (guild.with(id), people)).collect()
    }

    /// Whether we are in a voice channel of that guild, with this application or another one.
    pub fn is_talking_in(&self, guild: Key) -> bool {
        let elsewhere = || {
            let instance = self.instance(guild.instance)?;
            Some(instance.guilds.get(&guild.id)?.voice.contains_key(&instance.me.id))
        };
        self.call.as_ref().is_some_and(|call| call.guild == Some(guild)) || elsewhere() == Some(true)
    }

    /// Who is in the voice channels of a guild without anything having named them.
    pub(crate) fn strangers_in_voice(&self, guild: Key) -> Option<Vec<Snowflake>> {
        let instance = self.instance(guild.instance)?;
        let there = instance.guilds.get(&guild.id)?.voice.keys().copied();
        let strangers: Vec<_> = there.filter(|id| !instance.users.contains_key(id)).collect();
        (!strangers.is_empty()).then_some(strangers)
    }

    pub fn voice_state(&self, channel: Key, user: Snowflake) -> Option<&VoiceState> {
        let instance = self.instance(channel.instance)?;
        match instance.guild_of(channel.id) {
            Some(guild) => guild.voice.get(&user).filter(|v| v.channel_id == Some(channel.id)),
            None => instance.calls.get(&channel.id)?.people.get(&user),
        }
    }

    /// The calls that wait for an answer, on every instance, the first one first.
    pub fn incoming(&self) -> Vec<Incoming> {
        let online = self.instances.iter().filter(|i| i.connection == Connection::Online);
        let calls = online.flat_map(|i| i.calls.iter().map(|(id, call)| (i.key(*id), call)));
        let mut rung: Vec<_> = calls.filter_map(|(channel, call)| Some((call.rung?, channel, call))).collect();
        rung.sort_by_key(|(since, channel, _)| (*since, *channel));
        let incoming = |(_, channel, call): (_, _, &PrivateCall)| Incoming {
            channel,
            people: call.people.keys().copied().collect(),
        };
        rung.into_iter().map(incoming).collect()
    }

    /// Whether a call from there may be heard, and shown over other programs. What is quiet is still
    /// in the window.
    pub fn may_disturb(&self, channel: Key) -> bool {
        let wanted = &self.settings.notifications;
        let Some(instance) = self.instance(channel.instance) else { return false };
        wanted.enabled
            && !wanted.muted_instances.contains(&channel.instance)
            && instance.account.status != Some(Status::Dnd)
            && !instance.channel_settings(channel.id).muted
    }

    /// What the telephone is to do.
    pub(crate) fn telephone(&self) -> Option<Ring> {
        let voice = &self.settings.voice;
        if voice.ring && self.incoming().iter().any(|call| self.may_disturb(call.channel)) {
            return Some(Ring::Called);
        }
        let call = self.call.as_ref().filter(|call| voice.cues && call.status != CallStatus::Reconnecting)?;
        let instance = self.instance(call.channel.instance)?;
        let ours = instance.calls.get(&call.channel.id)?;
        // Someone who answered is enough.
        let alone = call.people.is_empty() && ours.people.keys().all(|user| *user == instance.me.id);
        (alone && !ours.ringing.is_empty()).then_some(Ring::Calling)
    }

    /// Stops what rang for too long. Returns when to look again.
    pub(crate) fn expire_rings(&mut self, fx: &mut Fx) -> Option<Instant> {
        let now = Instant::now();
        let mut next = None::<Instant>;
        for call in self.instances.iter_mut().flat_map(|i| i.calls.values_mut()) {
            match call.rung.map(|since| since + LONGEST) {
                Some(until) if until <= now => {
                    (call.rung, call.hushed) = (None, true);
                    fx.change(Change::Call);
                }
                until => next = next.into_iter().chain(until).min(),
            }
        }
        next
    }

    /// Refused here. The server is told apart.
    pub(crate) fn refuse(&mut self, channel: Key, fx: &mut Fx) {
        let call = self.instance_mut(channel.instance).and_then(|i| i.calls.get_mut(&channel.id));
        if let Some(call) = call {
            (call.hushed, call.missed) = (true, false);
            self.heed(channel, fx);
        }
    }

    pub(super) fn call_told(&mut self, id: InstanceId, told: gateway::Call, fx: &mut Fx) {
        let Some(instance) = self.instance_mut(id) else { return };
        if instance.calls.len() >= MOST && !instance.calls.contains_key(&told.channel_id) {
            return;
        }
        let call = instance.calls.entry(told.channel_id).or_default();
        call.message = told.message_id.or(call.message);
        call.ringing = told.ringing.into_iter().collect();
        if let Some(states) = told.voice_states {
            let here = |v: &VoiceState| v.channel_id.is_none_or(|c| c == told.channel_id);
            call.people = states.into_iter().filter(here).map(|v| (v.user_id, v)).collect();
        }
        self.heed(Key::new(id, told.channel_id), fx);
    }

    pub(super) fn call_over(&mut self, id: InstanceId, channel: Snowflake, fx: &mut Fx) {
        let over = self.instance_mut(id).and_then(|i| i.calls.remove(&channel));
        let Some(call) = over else { return };
        let channel = Key::new(id, channel);
        self.tell(channel, fx);
        if call.missed
            && let Some(notice) = self.about_call(channel, &call, NotificationKind::MissedCall)
        {
            fx.notices.push(Notice::Notify(notice));
        }
    }

    /// Someone came into the call of a conversation, changed there, or left it.
    pub(super) fn private_voice(&mut self, id: InstanceId, voice: VoiceState, fx: &mut Fx) {
        let Some(instance) = self.instance_mut(id) else { return };
        let (user, channel) = (voice.user_id, voice.channel_id.filter(|_| voice.guild_id.is_none()));
        // One place for each account.
        let mut changed = Vec::new();
        for (id, call) in &mut instance.calls {
            if Some(*id) != channel && call.people.remove(&user).is_some() {
                changed.push(*id);
            }
        }
        if let Some(channel) = channel
            && (instance.calls.contains_key(&channel)
                || instance.private_channels.contains_key(&channel) && instance.calls.len() < MOST)
        {
            instance.calls.entry(channel).or_default().people.insert(user, voice);
            changed.push(channel);
        }
        for channel in changed {
            self.heed(Key::new(id, channel), fx);
        }
    }

    /// The call of a conversation changed: whether it rings here now, and whom to tell.
    pub(super) fn heed(&mut self, channel: Key, fx: &mut Fx) {
        let focused = self.view.visible && self.view.focused;
        let Some(instance) = self.instance_mut(channel.instance) else { return };
        let ignored = instance.ignores(channel.id);
        let me = instance.me.id;
        let Some(call) = instance.calls.get_mut(&channel.id) else { return };
        let (called, here) = (call.ringing.contains(&me), call.people.contains_key(&me));
        call.hushed &= called;
        call.missed &= !here;
        let before = call.rung;
        call.rung = (called && !here && !ignored && !call.hushed).then(|| before.unwrap_or_else(Instant::now));
        let starts = before.is_none() && call.rung.is_some();
        call.missed |= starts;
        let call = starts.then(|| call.clone());
        self.tell(channel, fx);
        // In front of the user, the window says it.
        if let Some(call) = call.filter(|_| !focused)
            && let Some(notice) = self.about_call(channel, &call, NotificationKind::Call)
        {
            fx.notices.push(Notice::Notify(notice));
        }
    }

    fn tell(&self, channel: Key, fx: &mut Fx) {
        fx.changes.extend([Change::Call, Change::PrivateChannels]);
        if self.shows(channel) {
            fx.change(Change::Messages(channel));
        }
    }

    fn about_call(&self, channel: Key, call: &PrivateCall, kind: NotificationKind) -> Option<Notification> {
        if !self.may_disturb(channel) {
            return None;
        }
        let instance = self.instance(channel.instance)?;
        let info = instance.channel(channel.id)?;
        let group = info.kind != ChannelKind::Dm;
        let there = call.people.keys().find(|user| **user != instance.me.id).copied();
        let user = there.or_else(|| info.recipient_ids.first().copied())?;
        Some(Notification {
            kind,
            instance: channel.instance,
            channel: Some(channel),
            message: None,
            user,
            author: self.user(channel.with(user)).map(|u| self.display_name(channel, u).to_owned()).unwrap_or_default(),
            channel_name: group.then(|| self.channel_name(channel)),
            guild_name: None,
            text: String::new(),
            attachments: 0,
            stickers: 0,
            // The telephone rings.
            sound: false,
        })
    }
}

impl Instance {
    /// Whether nobody there may call us: those we blocked or ignore, whatever the server lets through. Nor does
    /// a conversation that we do not know, or not yet.
    fn ignores(&self, channel: Snowflake) -> bool {
        let Some(info) = self.private_channels.get(&channel) else { return true };
        let others =
            || self.calls.get(&channel).into_iter().flat_map(|c| c.people.keys()).filter(|u| **u != self.me.id);
        if info.kind == ChannelKind::Dm {
            return info.is_request() || info.recipient_ids.iter().any(|user| self.is_silenced(*user));
        }
        others().next().is_some() && others().all(|user| self.is_silenced(*user))
    }
}
