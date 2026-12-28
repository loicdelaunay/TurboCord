//! Every permission, grouped as Discord does, with what it allows.

use crate::i18n::{Lang, Text, permissions as t};
use turbocord_model::{ChannelKind, Permissions as P};

// Where a permission can be changed.
const GUILD: u8 = 1;
const TEXT: u8 = 1 << 1;
const FORUM: u8 = 1 << 2;
const VOICE: u8 = 1 << 3;
const CATEGORY: u8 = 1 << 4;
/// Means nothing to self-hosted servers.
const OFFICIAL: u8 = 1 << 5;
/// Only means something where there are voice channels.
const SPOKEN: u8 = 1 << 6;

pub struct Entry {
    pub bit: P,
    pub name: Text,
    pub detail: Text,
    places: u8,
}

pub struct Group {
    pub title: Text,
    pub entries: &'static [Entry],
}

const fn entry(bit: P, name: Text, detail: Text, places: u8) -> Entry {
    Entry { bit, name, detail, places }
}

const GROUPS: &[Group] = &[
    Group {
        title: t::GENERAL,
        entries: &[
            entry(P::VIEW_CHANNEL, t::VIEW_CHANNEL, t::VIEW_CHANNEL_D, TEXT | VOICE | FORUM | CATEGORY | GUILD),
            entry(
                P::MANAGE_CHANNELS,
                t::MANAGE_CHANNELS,
                t::MANAGE_CHANNELS_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD,
            ),
            entry(P::MANAGE_ROLES, t::MANAGE_ROLES, t::MANAGE_ROLES_D, TEXT | VOICE | FORUM | CATEGORY | GUILD),
            entry(P::CREATE_EXPRESSIONS, t::CREATE_EXPRESSIONS, t::CREATE_EXPRESSIONS_D, GUILD | OFFICIAL),
            entry(P::MANAGE_EXPRESSIONS, t::MANAGE_EXPRESSIONS, t::MANAGE_EXPRESSIONS_D, GUILD),
            entry(P::VIEW_AUDIT_LOG, t::VIEW_AUDIT_LOG, t::VIEW_AUDIT_LOG_D, GUILD),
            entry(P::VIEW_GUILD_INSIGHTS, t::VIEW_GUILD_INSIGHTS, t::VIEW_GUILD_INSIGHTS_D, GUILD | OFFICIAL),
            entry(
                P::MANAGE_WEBHOOKS,
                t::MANAGE_WEBHOOKS,
                t::MANAGE_WEBHOOKS_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD,
            ),
            entry(P::MANAGE_GUILD, t::MANAGE_GUILD, t::MANAGE_GUILD_D, GUILD),
        ],
    },
    Group {
        title: t::MEMBERSHIP,
        entries: &[
            entry(
                P::CREATE_INSTANT_INVITE,
                t::CREATE_INSTANT_INVITE,
                t::CREATE_INSTANT_INVITE_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD,
            ),
            entry(P::CHANGE_NICKNAME, t::CHANGE_NICKNAME, t::CHANGE_NICKNAME_D, GUILD),
            entry(P::MANAGE_NICKNAMES, t::MANAGE_NICKNAMES, t::MANAGE_NICKNAMES_D, GUILD),
            entry(P::KICK_MEMBERS, t::KICK_MEMBERS, t::KICK_MEMBERS_D, GUILD),
            entry(P::BAN_MEMBERS, t::BAN_MEMBERS, t::BAN_MEMBERS_D, GUILD),
            entry(P::MODERATE_MEMBERS, t::MODERATE_MEMBERS, t::MODERATE_MEMBERS_D, GUILD),
        ],
    },
    Group {
        title: t::TEXT,
        entries: &[
            entry(P::SEND_MESSAGES, t::SEND_MESSAGES, t::SEND_MESSAGES_D, TEXT | FORUM | CATEGORY | GUILD),
            entry(
                P::SEND_MESSAGES_IN_THREADS,
                t::SEND_MESSAGES_IN_THREADS,
                t::SEND_MESSAGES_IN_THREADS_D,
                TEXT | FORUM | CATEGORY | GUILD,
            ),
            entry(
                P::CREATE_PUBLIC_THREADS,
                t::CREATE_PUBLIC_THREADS,
                t::CREATE_PUBLIC_THREADS_D,
                TEXT | CATEGORY | GUILD,
            ),
            entry(
                P::CREATE_PRIVATE_THREADS,
                t::CREATE_PRIVATE_THREADS,
                t::CREATE_PRIVATE_THREADS_D,
                TEXT | CATEGORY | GUILD,
            ),
            entry(P::EMBED_LINKS, t::EMBED_LINKS, t::EMBED_LINKS_D, TEXT | VOICE | FORUM | CATEGORY | GUILD),
            entry(P::ATTACH_FILES, t::ATTACH_FILES, t::ATTACH_FILES_D, TEXT | VOICE | FORUM | CATEGORY | GUILD),
            entry(P::ADD_REACTIONS, t::ADD_REACTIONS, t::ADD_REACTIONS_D, TEXT | VOICE | FORUM | CATEGORY | GUILD),
            entry(
                P::USE_EXTERNAL_EMOJIS,
                t::USE_EXTERNAL_EMOJIS,
                t::USE_EXTERNAL_EMOJIS_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD,
            ),
            entry(
                P::USE_EXTERNAL_STICKERS,
                t::USE_EXTERNAL_STICKERS,
                t::USE_EXTERNAL_STICKERS_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD,
            ),
            entry(
                P::MENTION_EVERYONE,
                t::MENTION_EVERYONE,
                t::MENTION_EVERYONE_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD,
            ),
            entry(
                P::MANAGE_MESSAGES,
                t::MANAGE_MESSAGES,
                t::MANAGE_MESSAGES_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD,
            ),
            entry(
                P::PIN_MESSAGES,
                t::PIN_MESSAGES,
                t::PIN_MESSAGES_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD | OFFICIAL,
            ),
            entry(
                P::BYPASS_SLOWMODE,
                t::BYPASS_SLOWMODE,
                t::BYPASS_SLOWMODE_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD | OFFICIAL,
            ),
            entry(P::MANAGE_THREADS, t::MANAGE_THREADS, t::MANAGE_THREADS_D, TEXT | FORUM | CATEGORY | GUILD),
            entry(
                P::READ_MESSAGE_HISTORY,
                t::READ_MESSAGE_HISTORY,
                t::READ_MESSAGE_HISTORY_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD,
            ),
            entry(
                P::SEND_TTS_MESSAGES,
                t::SEND_TTS_MESSAGES,
                t::SEND_TTS_MESSAGES_D,
                TEXT | VOICE | CATEGORY | GUILD | OFFICIAL,
            ),
            entry(
                P::SEND_VOICE_MESSAGES,
                t::SEND_VOICE_MESSAGES,
                t::SEND_VOICE_MESSAGES_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD,
            ),
            entry(P::SEND_POLLS, t::SEND_POLLS, t::SEND_POLLS_D, TEXT | VOICE | FORUM | CATEGORY | GUILD),
        ],
    },
    Group {
        title: t::VOICE,
        entries: &[
            entry(P::CONNECT, t::CONNECT, t::CONNECT_D, VOICE | CATEGORY | GUILD | SPOKEN),
            entry(P::SPEAK, t::SPEAK, t::SPEAK_D, VOICE | CATEGORY | GUILD | SPOKEN),
            entry(P::STREAM, t::STREAM, t::STREAM_D, VOICE | CATEGORY | GUILD | SPOKEN),
            entry(P::USE_SOUNDBOARD, t::USE_SOUNDBOARD, t::USE_SOUNDBOARD_D, VOICE | CATEGORY | GUILD | SPOKEN),
            entry(
                P::USE_EXTERNAL_SOUNDS,
                t::USE_EXTERNAL_SOUNDS,
                t::USE_EXTERNAL_SOUNDS_D,
                VOICE | CATEGORY | GUILD | SPOKEN,
            ),
            entry(P::USE_VAD, t::USE_VAD, t::USE_VAD_D, VOICE | CATEGORY | GUILD | SPOKEN),
            entry(P::PRIORITY_SPEAKER, t::PRIORITY_SPEAKER, t::PRIORITY_SPEAKER_D, VOICE | CATEGORY | GUILD | SPOKEN),
            entry(P::MUTE_MEMBERS, t::MUTE_MEMBERS, t::MUTE_MEMBERS_D, VOICE | CATEGORY | GUILD | SPOKEN),
            entry(P::DEAFEN_MEMBERS, t::DEAFEN_MEMBERS, t::DEAFEN_MEMBERS_D, VOICE | CATEGORY | GUILD | SPOKEN),
            entry(P::MOVE_MEMBERS, t::MOVE_MEMBERS, t::MOVE_MEMBERS_D, VOICE | CATEGORY | GUILD | SPOKEN),
            entry(
                P::SET_VOICE_CHANNEL_STATUS,
                t::SET_VOICE_CHANNEL_STATUS,
                t::SET_VOICE_CHANNEL_STATUS_D,
                VOICE | CATEGORY | GUILD | SPOKEN,
            ),
            entry(P::REQUEST_TO_SPEAK, t::REQUEST_TO_SPEAK, t::REQUEST_TO_SPEAK_D, CATEGORY | GUILD | SPOKEN),
        ],
    },
    Group {
        title: t::APPS,
        entries: &[
            entry(
                P::USE_APPLICATION_COMMANDS,
                t::USE_APPLICATION_COMMANDS,
                t::USE_APPLICATION_COMMANDS_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD | OFFICIAL,
            ),
            entry(
                P::USE_EMBEDDED_ACTIVITIES,
                t::USE_EMBEDDED_ACTIVITIES,
                t::USE_EMBEDDED_ACTIVITIES_D,
                TEXT | VOICE | CATEGORY | GUILD | OFFICIAL,
            ),
            entry(
                P::USE_EXTERNAL_APPS,
                t::USE_EXTERNAL_APPS,
                t::USE_EXTERNAL_APPS_D,
                TEXT | VOICE | FORUM | CATEGORY | GUILD | OFFICIAL,
            ),
        ],
    },
    Group {
        title: t::EVENTS,
        entries: &[
            entry(P::CREATE_EVENTS, t::CREATE_EVENTS, t::CREATE_EVENTS_D, GUILD),
            entry(P::MANAGE_EVENTS, t::MANAGE_EVENTS, t::MANAGE_EVENTS_D, GUILD),
        ],
    },
    Group { title: t::ADVANCED, entries: &[entry(P::ADMINISTRATOR, t::ADMINISTRATOR, t::ADMINISTRATOR_D, GUILD)] },
];

/// What is edited: the permissions of a role, or those of a channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Scope {
    /// `None` for the whole guild.
    pub channel: Option<ChannelKind>,
    pub official: bool,
    /// Whether there are voice channels, or can be.
    pub voice: bool,
}

impl Scope {
    fn keeps(self, entry: &Entry) -> bool {
        let place = match self.channel {
            None => GUILD,
            Some(ChannelKind::Category) => CATEGORY,
            Some(kind) if kind.is_voice() => VOICE,
            Some(kind) if kind.is_forum() => FORUM,
            Some(_) => TEXT,
        };
        entry.places & place != 0
            && (self.official || entry.places & OFFICIAL == 0)
            && (self.voice || entry.places & SPOKEN == 0)
    }

    /// The groups with something in them, for a search or for an empty one.
    pub fn groups(self, query: &str, lang: Lang) -> Vec<(Text, Vec<&'static Entry>)> {
        let query = query.trim().to_lowercase();
        let found = |e: &&Entry| {
            query.is_empty() || [e.name, e.detail].iter().any(|text| text.get(lang).to_lowercase().contains(&query))
        };
        let entries = |g: &'static Group| g.entries.iter().filter(|e| self.keeps(e)).filter(found).collect::<Vec<_>>();
        let title = |g: &Group| match self.channel {
            Some(_) if g.title.get(lang) == t::GENERAL.get(lang) => t::GENERAL_CHANNEL,
            _ => g.title,
        };
        GROUPS.iter().map(|g| (title(g), entries(g))).filter(|(_, entries)| !entries.is_empty()).collect()
    }
}

/// The name of each permission in a set, those without a name left out.
pub fn names(set: P, lang: Lang) -> Vec<&'static str> {
    let all = GROUPS.iter().flat_map(|g| g.entries);
    all.filter(|e| set.contains(e.bit)).map(|e| e.name.get(lang)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_permission_is_there_once() {
        let all: Vec<_> = GROUPS.iter().flat_map(|g| g.entries).map(|e| e.bit).collect();
        for (name, bit) in P::all().iter_names() {
            // `iter_names` stops at the bits that have one.
            assert_eq!(all.iter().filter(|b| **b == bit).count(), 1, "{name}");
        }
    }

    #[test]
    fn each_place_has_its_own() {
        let bits = |scope: Scope| -> P {
            scope.groups("", Lang::English).iter().flat_map(|(_, e)| e).fold(P::empty(), |all, e| all | e.bit)
        };
        let scope = |channel| Scope { channel, official: false, voice: false };
        assert!(bits(scope(None)).contains(P::ADMINISTRATOR | P::MANAGE_GUILD | P::BAN_MEMBERS));
        assert!(!bits(scope(None)).intersects(P::CONNECT | P::PIN_MESSAGES));
        let text = bits(scope(Some(ChannelKind::Text)));
        assert!(text.contains(P::VIEW_CHANNEL | P::SEND_MESSAGES | P::CREATE_PUBLIC_THREADS));
        assert!(!text.intersects(P::ADMINISTRATOR | P::KICK_MEMBERS | P::CONNECT));
        assert!(!bits(scope(Some(ChannelKind::Forum))).contains(P::CREATE_PUBLIC_THREADS));
        assert!(bits(Scope { official: true, voice: true, channel: None }).contains(P::CONNECT | P::PIN_MESSAGES));
        let found = scope(None).groups("bannir", Lang::French);
        assert_eq!((found.len(), found[0].1[0].bit), (1, P::BAN_MEMBERS));
    }
}
