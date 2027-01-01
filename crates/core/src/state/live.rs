//! What lives in voice channels besides the voices: their status, the soundboard, stages.

use super::{GuildState, Instance, Locked, State, apply::Fx};
use crate::{Change, Key};
use std::collections::{BTreeMap, HashMap};
use turbocord_model::{
    ChannelKind, Permissions, Snowflake, SoundboardSound, StageInstance, VoiceState, VoiceStatus, VoiceStatuses,
};

/// The longest status of a voice channel, in characters.
pub const MAX_STATUS: usize = 500;
/// The same for the topic of a stage.
pub const MAX_STAGE_TOPIC: usize = 120;

/// Who opens and closes a stage, and lets people speak there.
const MODERATOR: Permissions =
    Permissions::MANAGE_CHANNELS.union(Permissions::MUTE_MEMBERS).union(Permissions::MOVE_MEMBERS);

/// Why no sound can be played in our call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoSoundboard {
    /// The server has none, or we are in no call where it is used.
    Absent,
    Forbidden,
    /// Silenced by a moderator, or in the audience.
    Silenced,
    /// Whoever hears nobody cannot play anything either.
    Deafened,
}

/// What someone does on a stage.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Part {
    Speaker,
    /// A moderator lets them speak, and they have not answered yet.
    Invited,
    /// Raised their hand.
    Asking,
    Audience,
}

/// A stage, with everybody in it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Stage {
    /// `None` while it is not live: people can be there all the same.
    pub topic: Option<String>,
    /// By name.
    pub speakers: Vec<Snowflake>,
    /// The first who asked comes first.
    pub asking: Vec<Snowflake>,
    /// The others, by name, those who are invited included.
    pub audience: Vec<Snowflake>,
    /// Ours, when we are there.
    pub part: Option<Part>,
    pub moderator: bool,
    /// May raise their hand.
    pub may_ask: bool,
}

impl Part {
    /// As Discord tells it in the state of each person.
    pub fn of(state: &VoiceState) -> Self {
        match (state.suppress, state.request_to_speak_timestamp.is_some()) {
            (false, false) => Self::Speaker,
            (false, true) => Self::Invited,
            (true, true) => Self::Asking,
            (true, false) => Self::Audience,
        }
    }
}

impl State {
    /// A few words about what goes on in a voice channel.
    pub fn voice_status(&self, channel: Key) -> Option<&str> {
        self.channel(channel)?.status.as_deref().filter(|status| !status.trim().is_empty())
    }

    /// Whether we may write them: from outside of the channel it takes more.
    pub fn may_set_status(&self, channel: Key) -> bool {
        let voice = self.channel(channel).is_some_and(|c| c.kind == ChannelKind::Voice);
        let needed = if self.is_there(channel) {
            Permissions::SET_VOICE_CHANNEL_STATUS
        } else {
            Permissions::SET_VOICE_CHANNEL_STATUS | Permissions::MANAGE_CHANNELS
        };
        voice && self.permissions(channel).contains(Permissions::VIEW_CHANNEL | needed)
    }

    /// Whether the server shows us in a channel.
    fn is_there(&self, channel: Key) -> bool {
        self.instance(channel.instance).is_some_and(|i| self.voice_state(channel, i.me.id).is_some())
    }

    // ---- Soundboard ----

    /// What prevents us from playing sounds in our call, as far as we know.
    pub fn soundboard_refused(&self) -> Option<NoSoundboard> {
        let Some(call) = &self.call else { return Some(NoSoundboard::Absent) };
        let Some(instance) = self.instance(call.channel.instance) else { return Some(NoSoundboard::Absent) };
        let voice = instance.channel(call.channel.id).is_some_and(|c| c.kind == ChannelKind::Voice);
        if !voice || !instance.has_soundboard() {
            return Some(NoSoundboard::Absent);
        }
        if !instance.permissions(call.channel.id).contains(Permissions::SPEAK | Permissions::USE_SOUNDBOARD) {
            return Some(NoSoundboard::Forbidden);
        }
        let place = self.voice_state(call.channel, instance.me.id);
        if place.is_some_and(|v| v.mute || v.suppress) {
            return Some(NoSoundboard::Silenced);
        }
        let deaf = self.saved.deafened || place.is_some_and(|v| v.deaf);
        deaf.then_some(NoSoundboard::Deafened)
    }

    /// What prevents us from playing a sound in a channel, besides [`Self::soundboard_refused`].
    pub fn sound_locked(&self, channel: Key, sound: &SoundboardSound) -> Option<Locked> {
        if sound.available == Some(false) {
            return Some(Locked::Unavailable);
        }
        let away = sound.guild_id.is_some_and(|guild| self.guild_of(channel) != Some(channel.with(guild)));
        let instance = self.instance(channel.instance)?;
        let free = !instance.config.endpoints.quirks.official;
        if away && !free && instance.me.premium_type != Some(NITRO) {
            Some(Locked::Nitro)
        } else {
            let allowed = instance.permissions(channel.id).contains(Permissions::USE_EXTERNAL_SOUNDS);
            (away && !allowed).then_some(Locked::Permission)
        }
    }

    /// A sound by its identifier, wherever it comes from.
    pub fn sound(&self, sound: Key) -> Option<&SoundboardSound> {
        let instance = self.instance(sound.instance)?;
        let guilds = instance.guilds.values().flat_map(|g| &g.info.soundboard_sounds);
        instance.sounds.iter().flatten().chain(guilds).find(|s| s.sound_id == sound.id)
    }

    // ---- Stages ----

    /// Who does what on a stage.
    pub fn stage(&self, channel: Key) -> Option<Stage> {
        let instance = self.instance(channel.instance)?;
        let guild = instance.guild_of(channel.id)?;
        guild.channels.get(&channel.id).filter(|c| c.kind == ChannelKind::Stage)?;
        let allowed = instance.permissions(channel.id);
        let there = guild.voice.values().filter(|v| v.channel_id == Some(channel.id));
        let mut parts: BTreeMap<Part, Vec<(Option<&str>, String, Snowflake)>> = BTreeMap::new();
        for state in there {
            let part = Part::of(state);
            let asked = state.request_to_speak_timestamp.as_deref().filter(|_| part == Part::Asking);
            let user = self.user(channel.with(state.user_id));
            let name = user.map(|u| self.display_name(channel, u).to_lowercase()).unwrap_or_default();
            // Dates of one form, in the order of time.
            parts.entry(part).or_default().push((asked, name, state.user_id));
        }
        let mut take = |part| {
            let mut people = parts.remove(&part).unwrap_or_default();
            people.sort();
            people.into_iter().map(|(.., user)| user).collect::<Vec<_>>()
        };
        let (speakers, asking, mut audience) = (take(Part::Speaker), take(Part::Asking), take(Part::Invited));
        audience.extend(take(Part::Audience));
        Some(Stage {
            topic: guild.stage_of(channel.id).map(|stage| stage.topic.clone()),
            speakers,
            asking,
            audience,
            part: guild.voice.get(&instance.me.id).filter(|v| v.channel_id == Some(channel.id)).map(Part::of),
            moderator: allowed.contains(MODERATOR),
            may_ask: allowed.contains(Permissions::REQUEST_TO_SPEAK),
        })
    }
}

/// The only subscription whose sounds go everywhere. The cheaper ones have emoji only, as far as its
/// page tells.
const NITRO: u8 = 2;

impl GuildState {
    /// The one that is live in a channel.
    pub fn stage_of(&self, channel: Snowflake) -> Option<&StageInstance> {
        self.info.stage_instances.iter().find(|stage| stage.channel_id == channel)
    }
}

impl Instance {
    /// Whether the server has sounds to play. Unknown until it was asked, see
    /// [`crate::Core::load_sounds`].
    pub fn has_soundboard(&self) -> bool {
        self.sounds.as_ref().is_some_and(|sounds| !sounds.is_empty())
            || self.guilds.values().any(|g| !g.info.soundboard_sounds.is_empty())
    }

    pub(super) fn status_changed(&mut self, new: VoiceStatus, fx: &mut Fx) {
        let Some(guild) = self.homes.get(&new.id).copied() else { return };
        let Some(channel) = self.channel_mut(new.id) else { return };
        if channel.status != new.status {
            channel.status = new.status;
            fx.change(Change::Channels(self.key(guild)));
        }
    }

    /// Those of a whole guild: who is not named has none.
    pub(super) fn statuses_told(&mut self, all: VoiceStatuses, fx: &mut Fx) {
        let Some(guild) = self.guilds.get_mut(&all.guild_id) else { return };
        let mut told: HashMap<_, _> = all.channels.into_iter().map(|c| (c.id, c.status)).collect();
        for channel in guild.channels.values_mut() {
            channel.status = told.remove(&channel.id).flatten();
        }
        fx.change(Change::Channels(self.key(all.guild_id)));
    }

    /// A sound was added to its guild, or changed.
    pub(super) fn sound_changed(&mut self, sound: SoundboardSound, fx: &mut Fx) {
        let Some(guild) = sound.guild_id else { return };
        let Some(state) = self.guilds.get_mut(&guild) else { return };
        let sounds = &mut state.info.soundboard_sounds;
        match sounds.iter_mut().find(|own| own.sound_id == sound.sound_id) {
            Some(own) => *own = sound,
            None => sounds.push(sound),
        }
        fx.change(Change::Guild(self.key(guild)));
    }

    /// A stage opens, changes, or is over.
    pub(super) fn stage_changed(&mut self, stage: StageInstance, over: bool, fx: &mut Fx) {
        let Some(guild) = self.guilds.get_mut(&stage.guild_id) else { return };
        let (guild_id, stages) = (stage.guild_id, &mut guild.info.stage_instances);
        stages.retain(|own| own.channel_id != stage.channel_id);
        if !over {
            stages.push(stage);
        }
        fx.change(Change::Channels(self.key(guild_id)));
    }
}
