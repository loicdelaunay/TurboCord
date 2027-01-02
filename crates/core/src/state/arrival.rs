//! What a newcomer has to do in a guild: accept its rules before writing, answer its questions.

use super::{Fx, GuildState, State};
use crate::{Change, clock};
use turbocord_model::{InstanceId, JoinRequest, JoinStatus, Key, Member, Permissions, Snowflake};

/// Its members are asked questions.
const ONBOARDING: &str = "GUILD_ONBOARDING";
/// Older members were never asked anything: only those who just came are.
const NEW: u64 = 24 * 60 * 60 * 1000;

/// Why someone who sees the guild cannot take part yet.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Waiting {
    /// The rules are to be accepted.
    Rules,
    /// They were, and moderators have to agree.
    Moderators,
    /// Moderators refused, maybe saying why.
    Refused(Option<String>),
}

impl GuildState {
    /// Whether someone has not accepted the rules yet.
    pub(crate) fn is_pending(&self, user: Snowflake) -> bool {
        self.members.get(&user).is_some_and(|m| m.pending == Some(true))
    }

    pub fn has_onboarding(&self) -> bool {
        self.info.features.iter().any(|f| f == ONBOARDING)
    }

    fn flag(&self, user: Snowflake, flag: u32) -> bool {
        self.members.get(&user).and_then(|m| m.flags).is_some_and(|flags| flags & flag != 0)
    }

    /// Whether someone already answered the questions.
    pub fn is_onboarded(&self, user: Snowflake) -> bool {
        self.flag(user, Member::COMPLETED_ONBOARDING)
    }

    /// Whether the questions are to be asked now, and not only on request.
    fn is_arriving(&self, user: Snowflake) -> bool {
        if !self.has_onboarding() || self.is_onboarded(user) || self.info.owner_id == Some(user) {
            return false;
        }
        let member = self.members.get(&user).and_then(|m| m.joined_at.as_deref());
        let joined = member.or(self.info.joined_at.as_deref()).and_then(clock::parse_iso);
        // Without a flag nothing was said, as on servers that do not know of it.
        self.members.get(&user).is_some_and(|m| m.flags.is_some())
            && (self.flag(user, Member::STARTED_ONBOARDING)
                || joined.is_some_and(|joined| joined + NEW > clock::now_ms()))
    }
}

impl State {
    /// What keeps us from taking part in a guild.
    pub fn waiting(&self, guild: Key) -> Option<Waiting> {
        let me = self.instance(guild.instance)?.me.id;
        let state = self.guild(guild)?;
        if !state.is_pending(me) || state.base_permissions(me).contains(Permissions::ADMINISTRATOR) {
            return None;
        }
        let request = state.join_request.as_ref();
        Some(match request.map(|r| r.application_status) {
            Some(JoinStatus::Submitted) => Waiting::Moderators,
            Some(JoinStatus::Rejected) => Waiting::Refused(request.and_then(|r| r.rejection_reason.clone())),
            _ => Waiting::Rules,
        })
    }

    /// Whether a guild has questions for us, as we just came.
    pub fn is_arriving(&self, guild: Key) -> bool {
        let me = self.instance(guild.instance).map(|i| i.me.id);
        me.zip(self.guild(guild)).is_some_and(|(me, state)| state.is_arriving(me))
    }

    /// Our answers were sent, or looked at. `None` once they are of no use.
    pub(crate) fn join_request(&mut self, id: InstanceId, guild: Snowflake, request: Option<JoinRequest>, fx: &mut Fx) {
        let shown = self.shown(id);
        let Some(instance) = self.instance_mut(id) else { return };
        let me = instance.me.id;
        let Some(state) = instance.guilds.get_mut(&guild) else { return };
        if request.as_ref().is_some_and(|r| r.application_status == JoinStatus::Approved) {
            // The event that changes our member may come later, or never.
            if let Some(member) = state.members.get_mut(&me) {
                member.pending = Some(false);
            }
        }
        state.join_request = request;
        instance.permissions_changed(guild, &shown, fx);
        fx.changes.extend(shown.channels.iter().map(|c| Change::Messages(Key::new(id, *c))));
        self.settle(id, fx);
    }

    /// The questions of a guild were answered.
    pub(crate) fn onboarded(&mut self, guild: Key, fx: &mut Fx) {
        let Some(instance) = self.instance_mut(guild.instance) else { return };
        let me = instance.me.id;
        let Some(member) = instance.guilds.get_mut(&guild.id).and_then(|g| g.members.get_mut(&me)) else { return };
        member.flags = Some(member.flags.unwrap_or(0) | Member::STARTED_ONBOARDING | Member::COMPLETED_ONBOARDING);
        fx.changes.insert(Change::Guild(guild));
    }
}
