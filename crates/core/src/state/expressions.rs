//! Which custom emoji and stickers can be used in a channel, and why not the others.

use super::{GuildState, State};
use turbocord_model::{Emoji, Key, Permissions, Snowflake, Sticker};

/// Why an emoji or a sticker cannot be used somewhere.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Locked {
    /// Its guild lost what allowed it.
    Unavailable,
    /// Kept for roles that we do not have.
    Role,
    /// Official Discord wants a subscription for it.
    Nitro,
    /// Those of other guilds are not allowed here.
    Permission,
}

/// What applies to one channel.
pub struct ExpressionRules {
    here: Option<Snowflake>,
    me: Snowflake,
    /// Nobody pays anything outside of official Discord.
    nitro_emoji: bool,
    nitro_stickers: bool,
    external_emoji: bool,
    external_stickers: bool,
}

impl State {
    pub fn expression_rules(&self, channel: Key) -> Option<ExpressionRules> {
        let instance = self.instance(channel.instance)?;
        let free = !instance.config.endpoints.quirks.official;
        let plan = instance.me.premium_type.unwrap_or(0);
        let can = instance.permissions(channel.id);
        Some(ExpressionRules {
            here: instance.guild_of(channel.id).map(|g| g.info.id),
            me: instance.me.id,
            nitro_emoji: free || plan > 0,
            // The oldest plan has no stickers.
            nitro_stickers: free || plan > 1,
            external_emoji: can.contains(Permissions::USE_EXTERNAL_EMOJIS),
            external_stickers: can.contains(Permissions::USE_EXTERNAL_STICKERS),
        })
    }
}

impl ExpressionRules {
    /// What prevents from using an emoji of `guild`.
    pub fn emoji(&self, guild: &GuildState, emoji: &Emoji) -> Option<Locked> {
        let away = self.here != Some(guild.info.id);
        let ours = guild.members.get(&self.me);
        let kept = !emoji.roles.is_empty() && ours.is_some_and(|m| !m.roles.iter().any(|r| emoji.roles.contains(r)));
        if emoji.available == Some(false) {
            Some(Locked::Unavailable)
        } else if kept {
            Some(Locked::Role)
        } else if (away || emoji.animated) && !self.nitro_emoji {
            Some(Locked::Nitro)
        } else {
            (away && !self.external_emoji).then_some(Locked::Permission)
        }
    }

    pub fn sticker(&self, guild: &GuildState, sticker: &Sticker) -> Option<Locked> {
        let away = self.here != Some(guild.info.id);
        if sticker.available == Some(false) {
            Some(Locked::Unavailable)
        } else if away && !self.nitro_stickers {
            Some(Locked::Nitro)
        } else {
            (away && !self.external_stickers).then_some(Locked::Permission)
        }
    }
}
