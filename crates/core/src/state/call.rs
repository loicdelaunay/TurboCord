//! The call going on, as it is shown. What makes it go on is in `core::call`.

use super::{Instance, State};
use crate::Key;
use std::collections::BTreeMap;
use turbocord_audio::DeviceState;
use turbocord_client::voice::PersonState;
use turbocord_model::{ChannelKind, Permissions, Snowflake};

/// The call we are in, or are joining.
#[derive(Clone, PartialEq, Debug)]
pub struct Call {
    pub channel: Key,
    pub guild: Key,
    pub status: CallStatus,
    /// When we were first connected to this channel, in Unix milliseconds. Cuts do not change it,
    /// going to another channel does.
    pub since: Option<u64>,
    /// End to end. `None` until connected. `false` is to be shown.
    pub encrypted: Option<bool>,
    /// 30 digits that everybody sees alike when nobody listens in, see
    /// [`turbocord_client::voice::VoiceEvent::Code`].
    pub code: Option<String>,
    /// The others really connected, from the encryption group. [`super::GuildState::voice`] says
    /// what the server shows, with who is muted.
    pub people: BTreeMap<Snowflake, InCall>,
    /// We are talking. It is only sent while connected.
    pub speaking: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CallStatus {
    /// Asked, and not there yet.
    Joining,
    Connected,
    /// Cut, and coming back by itself. The sound may still pass.
    Reconnecting,
}

/// Someone else in the call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InCall {
    pub state: PersonState,
    /// Heard now. Never for someone we muted.
    pub speaking: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Sound {
    /// Closed when muted, for the system to show it. The engine tries again by itself after a
    /// failure, and takes the default device when the chosen one is away.
    pub microphone: DeviceState,
    pub speakers: DeviceState,
    /// We hear ourselves, and nobody else does.
    pub testing: bool,
}

impl Default for Sound {
    fn default() -> Self {
        Self { microphone: DeviceState::Closed, speakers: DeviceState::Closed, testing: false }
    }
}

/// Why there is no call, or not any more.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum CallEnd {
    #[error("not allowed in this channel")]
    Forbidden,
    #[error("the channel is full")]
    Full,
    /// Deleted, or in a guild that we left.
    #[error("the channel is gone")]
    Gone,
    /// It may have voice turned off, or be full as a whole.
    #[error("the server did not answer")]
    NoAnswer,
    #[error("disconnected by a moderator")]
    Disconnected,
    #[error("the account joined from another device")]
    Elsewhere,
    /// The server wanted to hear: nothing was sent.
    #[error("the server refused end-to-end encryption")]
    Unencrypted,
    /// Does not follow the protocol, or wanted us to connect somewhere that is not its own.
    #[error("the voice server cannot be used")]
    Incompatible,
    /// With the code of the voice server.
    #[error("the voice server refused: {0}")]
    Refused(u16),
    /// The server answers, but UDP does not pass, and there is no other way: Discord has none, nor
    /// does a server of ours whose proxy stops the tunnel. To be said plainly: the network is to
    /// blame, and another one would do.
    #[error("this network blocks voice: no UDP packet passes to the voice server")]
    NoRoute,
    #[error("the connection was lost")]
    Lost,
    #[error("no sound engine: {0}")]
    NoSound(turbocord_audio::Error),
}

impl State {
    /// What prevents from being in a voice channel, as far as we know.
    pub fn call_refused(&self, channel: Key) -> Option<CallEnd> {
        let Some(instance) = self.instance(channel.instance) else { return Some(CallEnd::Gone) };
        let Some(guild) = instance.guild_of(channel.id) else { return Some(CallEnd::Gone) };
        let info = guild.channels.get(&channel.id).filter(|c| c.kind == ChannelKind::Voice);
        let Some(info) = info else { return Some(CallEnd::Gone) };
        let allowed = instance.permissions(channel.id);
        if !allowed.contains(Permissions::VIEW_CHANNEL | Permissions::CONNECT) {
            return Some(CallEnd::Forbidden);
        }
        let limit = info.user_limit.filter(|n| *n > 0 && !allowed.contains(Permissions::MOVE_MEMBERS))?;
        let me = instance.me.id;
        let there = guild.voice.values().filter(|v| v.channel_id == Some(channel.id) && v.user_id != me).count();
        (there >= limit as usize).then_some(CallEnd::Full)
    }
}

impl Instance {
    /// Whether a channel was not taken away from us. An outage of its guild says nothing.
    pub(crate) fn has_channel(&self, channel: Snowflake) -> bool {
        self.guild_of(channel).is_some_and(|g| g.info.unavailable || g.channels.contains_key(&channel))
    }
}
