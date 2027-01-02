use crate::{Component, Permissions, Snowflake, SoundboardSound, StageInstance};
use bitflags::bitflags;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// `null` where a default is expected: several servers send it for empty lists.
pub fn null_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// Tells an absent field (`None`) from an explicit `null` (`Some(None)`), which
/// partial updates use to clear a value.
pub fn double_option<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(d).map(Some)
}

/// What only decorates: something odd there must not hide the person or the message.
fn readable<'de, D: Deserializer<'de>, T: Default + serde::de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// An integer enumeration that keeps values it does not know.
macro_rules! int_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident = $n:literal),+ $(,)? } default $d:ident) => {
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum $name { $($(#[$vm])* $v,)+ Unknown(u8) }
        impl $name {
            pub const fn code(self) -> u8 { match self { $(Self::$v => $n,)+ Self::Unknown(n) => n } }
            pub const fn from_code(n: u8) -> Self { match n { $($n => Self::$v,)+ n => Self::Unknown(n) } }
        }
        impl Default for $name { fn default() -> Self { Self::$d } }
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.serialize_u8(self.code()) }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> { u8::deserialize(d).map(Self::from_code) }
        }
    };
}

macro_rules! wire_flags {
    ($name:ty) => {
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                self.bits().serialize(s)
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                Ok(Self::from_bits_retain(Option::deserialize(d)?.unwrap_or_default()))
            }
        }
    };
}

pub(crate) use int_enum;
pub(crate) use wire_flags;

// ---- Users ----------------------------------------------------------------

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    pub id: Snowflake,
    pub username: String,
    /// `"0"` or absent for accounts without a legacy four-digit tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discriminator: Option<String>,
    pub global_name: Option<String>,
    pub avatar: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent_color: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pronouns: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub bot: bool,
    #[serde(deserialize_with = "null_default")]
    pub system: bool,
    /// Private: only present for the logged-in account.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub premium_type: Option<u8>,
    /// Private too: whether logging in takes a second factor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mfa_enabled: Option<bool>,
    /// Ours only, on `turbocord-server`: whether we administer the server itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin: Option<bool>,
    /// Boxed like the next two: few people have any, and people are kept by thousands.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "readable")]
    pub primary_guild: Option<Box<PrimaryGuild>>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "readable")]
    pub avatar_decoration_data: Option<Box<AvatarDecoration>>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "readable")]
    pub collectibles: Option<Box<Collectibles>>,
}

/// The guild whose tag someone shows beside their name.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PrimaryGuild {
    pub identity_guild_id: Option<Snowflake>,
    /// `None` when the guild changed its tag since they chose it: nothing shows then.
    pub identity_enabled: Option<bool>,
    pub tag: Option<String>,
    pub badge: Option<String>,
}

impl PrimaryGuild {
    /// The guild and its tag, when they are to be shown.
    pub fn shown(&self) -> Option<(Snowflake, &str)> {
        let tag = self.tag.as_deref().filter(|t| !t.trim().is_empty() && self.identity_enabled == Some(true))?;
        Some((self.identity_guild_id?, tag))
    }
}

/// A picture around an avatar.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AvatarDecoration {
    /// Starts with `a_` when it moves.
    pub asset: String,
    pub sku_id: Option<Snowflake>,
}

/// What someone shows besides, of which only the nameplate is known here.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Collectibles {
    #[serde(deserialize_with = "readable")]
    pub nameplate: Option<Nameplate>,
}

/// A picture behind someone in the lists.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Nameplate {
    /// A folder of the CDN, with its final slash.
    pub asset: String,
    /// The name of a colour: `crimson`, `sky`...
    pub palette: String,
}

impl User {
    pub fn display_name(&self) -> &str {
        self.global_name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&self.username)
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Member {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<User>,
    /// Sent instead of `user` in the deduplicated lists of `READY`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Snowflake>,
    pub nick: Option<String>,
    pub avatar: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub roles: Vec<Snowflake>,
    pub joined_at: Option<String>,
    pub communication_disabled_until: Option<String>,
    /// Instead of those of the account.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "readable")]
    pub avatar_decoration_data: Option<Box<AvatarDecoration>>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "readable")]
    pub collectibles: Option<Box<Collectibles>>,
    /// Whether the rules are still to be accepted. Absent where the server does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<bool>,
    /// See [`Member::COMPLETED_ONBOARDING`]. Absent where the server does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flags: Option<u32>,
}

impl Member {
    /// Answered the questions asked on arrival.
    pub const COMPLETED_ONBOARDING: u32 = 1 << 1;
    /// Began to, or only has to.
    pub const STARTED_ONBOARDING: u32 = 1 << 3;

    pub fn id(&self) -> Option<Snowflake> {
        self.user.as_ref().map(|u| u.id).or(self.user_id)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Online,
    Idle,
    Dnd,
    Invisible,
    #[default]
    #[serde(other)]
    Offline,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Activity {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: u8,
    pub state: Option<String>,
    pub details: Option<String>,
    pub emoji: Option<Emoji>,
}

/// Only the identifier is guaranteed: presences never carry a full user.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PartialUser {
    pub id: Snowflake,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Presence {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<PartialUser>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Snowflake>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_id: Option<Snowflake>,
    pub status: Status,
    #[serde(deserialize_with = "null_default")]
    pub activities: Vec<Activity>,
}

impl Presence {
    pub fn id(&self) -> Option<Snowflake> {
        self.user.as_ref().map(|u| u.id).or(self.user_id)
    }
}

int_enum! {
    /// How another account relates to ours.
    RelationshipKind { None = 0, Friend = 1, Blocked = 2, Incoming = 3, Outgoing = 4, Implicit = 5 } default None
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Relationship {
    /// The other user.
    pub id: Snowflake,
    #[serde(rename = "type")]
    pub kind: RelationshipKind,
    pub nickname: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<User>,
    pub since: Option<String>,
    /// Their messages are hidden from us without them knowing, whatever `kind` is.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub user_ignored: bool,
}

// ---- Guilds ---------------------------------------------------------------

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Role {
    pub id: Snowflake,
    pub name: String,
    pub color: u32,
    #[serde(deserialize_with = "null_default")]
    pub hoist: bool,
    pub position: i32,
    pub permissions: Permissions,
    #[serde(deserialize_with = "null_default")]
    pub managed: bool,
    #[serde(deserialize_with = "null_default")]
    pub mentionable: bool,
    pub icon: Option<String>,
    pub unicode_emoji: Option<String>,
    /// Absent from the servers that only know `color`.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "readable")]
    pub colors: Option<RoleColors>,
}

/// The colours of a role: one, or two or three from one end of a name to the other.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleColors {
    /// The same as [`Role::color`].
    #[serde(deserialize_with = "null_default")]
    pub primary_color: u32,
    pub secondary_color: Option<u32>,
    pub tertiary_color: Option<u32>,
}

impl RoleColors {
    /// The only three colours that Discord takes together.
    pub const HOLOGRAPHIC: Self =
        Self { primary_color: 11_127_295, secondary_color: Some(16_759_788), tertiary_color: Some(16_761_760) };

    pub fn is_gradient(&self) -> bool {
        self.secondary_color.is_some()
    }
}

impl Role {
    /// Its colours when there are several.
    pub fn gradient(&self) -> Option<RoleColors> {
        self.colors.filter(RoleColors::is_gradient)
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Emoji {
    /// Absent for a Unicode emoji, whose `name` is the emoji itself.
    pub id: Option<Snowflake>,
    pub name: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub animated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available: Option<bool>,
    /// Who may use it, everyone when empty.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<Snowflake>,
}

impl Emoji {
    /// The form reaction endpoints expect, before percent-encoding.
    pub fn reaction_key(&self) -> String {
        let name = self.name.as_deref().unwrap_or("_");
        self.id.map_or_else(|| name.to_owned(), |id| format!("{name}:{id}"))
    }

    /// Whether both designate the same emoji, whatever it was renamed to.
    pub fn same(&self, other: &Emoji) -> bool {
        if self.id.is_some() || other.id.is_some() { self.id == other.id } else { self.name == other.name }
    }
}

int_enum! { StickerFormat { Png = 1, Apng = 2, Lottie = 3, Gif = 4 } default Png }

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Sticker {
    pub id: Snowflake,
    pub name: String,
    pub format_type: StickerFormat,
    /// This one and the next are only known of the stickers of a guild.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The emoji it is suggested for, or its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<String>,
    /// `false` when its guild lost what allowed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available: Option<bool>,
}

/// A guild. The gateway may nest the descriptive fields under `properties`;
/// [`Guild::normalize`] flattens both shapes into this one.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Guild {
    pub id: Snowflake,
    pub name: String,
    pub icon: Option<String>,
    pub banner: Option<String>,
    pub description: Option<String>,
    pub owner_id: Option<Snowflake>,
    pub system_channel_id: Option<Snowflake>,
    pub rules_channel_id: Option<Snowflake>,
    /// For members who did not choose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_message_notifications: Option<NotificationLevel>,
    /// What an account needs before it can write: 0 nothing, 1 a verified e-mail,
    /// 2 five minutes of existence, 3 ten minutes in the guild, 4 a verified phone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verification_level: Option<u8>,
    /// Whose pictures are looked at: 0 nobody, 1 members without a role, 2 everyone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explicit_content_filter: Option<u8>,
    pub premium_tier: u8,
    #[serde(deserialize_with = "null_default")]
    pub features: Vec<String>,
    #[serde(deserialize_with = "null_default")]
    pub unavailable: bool,
    #[serde(deserialize_with = "null_default")]
    pub member_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub large: bool,
    pub joined_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub roles: Vec<Role>,
    #[serde(deserialize_with = "null_default")]
    pub emojis: Vec<Emoji>,
    #[serde(deserialize_with = "null_default")]
    pub stickers: Vec<Sticker>,
    #[serde(deserialize_with = "null_default")]
    pub channels: Vec<Channel>,
    #[serde(deserialize_with = "null_default")]
    pub threads: Vec<Channel>,
    #[serde(deserialize_with = "null_default")]
    pub members: Vec<Member>,
    #[serde(deserialize_with = "null_default")]
    pub presences: Vec<Presence>,
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub voice_states: Vec<VoiceState>,
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub guild_scheduled_events: Vec<ScheduledEvent>,
    /// The stages that are live.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub stage_instances: Vec<StageInstance>,
    /// Few servers give them here: see [`crate::Opcode::RequestSoundboardSounds`].
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub soundboard_sounds: Vec<SoundboardSound>,
    /// The tag that its members may show, if it has one.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "readable")]
    pub profile: Option<GuildIdentity>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuildIdentity {
    pub tag: Option<String>,
    pub badge: Option<String>,
}

impl Guild {
    /// Parses either guild shape, see the type's documentation.
    pub fn normalize(mut value: serde_json::Value) -> serde_json::Result<Self> {
        if let Some(obj) = value.as_object_mut()
            && let Some(serde_json::Value::Object(props)) = obj.remove("properties")
        {
            for (k, v) in props {
                obj.entry(k).or_insert(v);
            }
        }
        serde_json::from_value(value)
    }
}

// ---- Channels -------------------------------------------------------------

int_enum! {
    ChannelKind {
        Text = 0, Dm = 1, Voice = 2, GroupDm = 3, Category = 4, Announcement = 5,
        AnnouncementThread = 10, PublicThread = 11, PrivateThread = 12, Stage = 13,
        Directory = 14, Forum = 15, Media = 16,
    } default Text
}

impl ChannelKind {
    pub const fn is_thread(self) -> bool {
        matches!(self, Self::AnnouncementThread | Self::PublicThread | Self::PrivateThread)
    }
    pub const fn is_dm(self) -> bool {
        matches!(self, Self::Dm | Self::GroupDm)
    }
    pub const fn is_forum(self) -> bool {
        matches!(self, Self::Forum | Self::Media)
    }
    pub const fn is_voice(self) -> bool {
        matches!(self, Self::Voice | Self::Stage)
    }
    /// Holds messages of its own. Voice channels have a text chat too.
    pub const fn has_messages(self) -> bool {
        !matches!(self, Self::Category | Self::Forum | Self::Media | Self::Directory | Self::Unknown(_))
    }
}

int_enum! { OverwriteKind { Role = 0, Member = 1 } default Role }

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Overwrite {
    /// A role or a user, depending on `kind`.
    pub id: Snowflake,
    #[serde(rename = "type")]
    pub kind: OverwriteKind,
    pub allow: Permissions,
    pub deny: Permissions,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ThreadMetadata {
    pub archived: bool,
    pub auto_archive_duration: u32,
    pub archive_timestamp: Option<String>,
    pub locked: bool,
}

/// Someone's place in a thread.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ThreadMember {
    /// The thread, absent when it is obvious.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Snowflake>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Snowflake>,
    pub join_timestamp: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub flags: u32,
    /// Ours only.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
}

/// A name given to someone within a group conversation.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelNick {
    pub id: Snowflake,
    pub nick: String,
}

bitflags! {
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub struct ChannelFlags: u64 {
        /// A post kept at the top of its forum.
        const PINNED = 1 << 1;
        /// A forum whose posts need a tag.
        const REQUIRE_TAG = 1 << 4;
        const HIDE_MEDIA_DOWNLOAD_OPTIONS = 1 << 15;
        const _ = !0;
    }
}
wire_flags!(ChannelFlags);

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ForumTag {
    pub id: Snowflake,
    pub name: String,
    pub moderated: bool,
    pub emoji_id: Option<Snowflake>,
    pub emoji_name: Option<String>,
}

/// The reaction offered under each post of a forum.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DefaultReaction {
    pub emoji_id: Option<Snowflake>,
    pub emoji_name: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    pub id: Snowflake,
    #[serde(rename = "type")]
    pub kind: ChannelKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_id: Option<Snowflake>,
    pub name: Option<String>,
    pub topic: Option<String>,
    /// Category of a channel, or parent channel of a thread.
    pub parent_id: Option<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub position: i32,
    #[serde(deserialize_with = "null_default")]
    pub nsfw: bool,
    #[serde(deserialize_with = "null_default")]
    pub rate_limit_per_user: u32,
    pub last_message_id: Option<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub permission_overwrites: Vec<Overwrite>,
    /// Direct messages only. One of these two is filled, depending on the server.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub recipients: Vec<User>,
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub recipient_ids: Vec<Snowflake>,
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub nicks: Vec<ChannelNick>,
    pub icon: Option<String>,
    /// Owner of a group conversation, or author of a thread.
    pub owner_id: Option<Snowflake>,
    #[serde(skip_serializing_if = "ChannelFlags::is_empty")]
    pub flags: ChannelFlags,
    /// Ours in a thread, when we joined it. Not every event says so. Boxed
    /// because an account can have tens of thousands of channels and few threads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member: Option<Box<ThreadMember>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_metadata: Option<ThreadMetadata>,
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub available_tags: Vec<ForumTag>,
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub applied_tags: Vec<Snowflake>,
    /// For its new threads, in minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_auto_archive_duration: Option<u32>,
    /// Slow mode of its new threads, in seconds.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "is_zero")]
    pub default_thread_rate_limit_per_user: u32,
    /// Forums: 0 by last message, 1 by creation date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_sort_order: Option<u8>,
    /// Forums: 0 not set, 1 a list, 2 a gallery.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_forum_layout: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_reaction_emoji: Option<Box<DefaultReaction>>,
    #[serde(deserialize_with = "null_default")]
    pub message_count: u32,
    #[serde(deserialize_with = "null_default")]
    pub member_count: u32,
    pub bitrate: Option<u32>,
    pub user_limit: Option<u32>,
    /// Of a voice channel: a few words below its name. Not every event says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// A conversation started by a stranger, until we accept it.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub is_message_request: bool,
    /// The same, that the server takes for spam.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub is_spam: bool,
}

impl Channel {
    /// Whether it waits for our answer, apart from the other conversations.
    pub fn is_request(&self) -> bool {
        self.is_message_request || self.is_spam
    }
}

// ---- Messages -------------------------------------------------------------

int_enum! {
    MessageKind {
        Default = 0, RecipientAdd = 1, RecipientRemove = 2, Call = 3, ChannelNameChange = 4,
        ChannelIconChange = 5, ChannelPinnedMessage = 6, UserJoin = 7, GuildBoost = 8,
        GuildBoostTier1 = 9, GuildBoostTier2 = 10, GuildBoostTier3 = 11, ChannelFollowAdd = 12,
        ThreadCreated = 18, Reply = 19, ChatInputCommand = 20, ThreadStarterMessage = 21,
        ContextMenuCommand = 23, AutoModerationAction = 24, PollResult = 46,
    } default Default
}

bitflags! {
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub struct MessageFlags: u64 {
        const CROSSPOSTED = 1 << 0;
        const IS_CROSSPOST = 1 << 1;
        const SUPPRESS_EMBEDS = 1 << 2;
        const HAS_THREAD = 1 << 5;
        const EPHEMERAL = 1 << 6;
        const LOADING = 1 << 7;
        const SUPPRESS_NOTIFICATIONS = 1 << 12;
        const IS_VOICE_MESSAGE = 1 << 13;
        const IS_COMPONENTS_V2 = 1 << 15;
        const _ = !0;
    }
}
wire_flags!(MessageFlags);

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Attachment {
    pub id: Snowflake,
    pub filename: String,
    pub description: Option<String>,
    pub content_type: Option<String>,
    pub size: u64,
    pub url: String,
    pub proxy_url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Voice messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waveform: Option<String>,
}

impl Attachment {
    pub fn is_spoiler(&self) -> bool {
        self.filename.starts_with("SPOILER_")
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedMedia {
    pub url: Option<String>,
    pub proxy_url: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// Name, link and icon of an embed's author, provider or footer.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedCredit {
    /// Called `text` in footers.
    #[serde(alias = "text")]
    pub name: Option<String>,
    pub url: Option<String>,
    pub icon_url: Option<String>,
    pub proxy_icon_url: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedField {
    pub name: String,
    pub value: String,
    pub inline: bool,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Embed {
    pub title: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub timestamp: Option<String>,
    pub color: Option<u32>,
    #[serde(serialize_with = "footer")]
    pub footer: Option<EmbedCredit>,
    pub image: Option<EmbedMedia>,
    pub thumbnail: Option<EmbedMedia>,
    pub video: Option<EmbedMedia>,
    pub provider: Option<EmbedCredit>,
    pub author: Option<EmbedCredit>,
    #[serde(deserialize_with = "null_default")]
    pub fields: Vec<EmbedField>,
}

fn footer<S: Serializer>(footer: &Option<EmbedCredit>, s: S) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    struct Footer<'a> {
        text: &'a Option<String>,
        icon_url: &'a Option<String>,
        proxy_icon_url: &'a Option<String>,
    }
    let EmbedCredit { name: text, icon_url, proxy_icon_url, .. } = match footer {
        Some(footer) => footer,
        None => return s.serialize_none(),
    };
    Footer { text, icon_url, proxy_icon_url }.serialize(s)
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reaction {
    /// Of both kinds.
    pub count: u32,
    pub me: bool,
    pub emoji: Emoji,
    /// Absent from the servers that do not have super reactions.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "readable")]
    pub count_details: Option<ReactionCounts>,
    /// Whether we gave the super reaction.
    #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")]
    pub me_burst: bool,
    /// Of the super reaction, written `#rrggbb`.
    #[serde(deserialize_with = "readable", skip_serializing_if = "Vec::is_empty")]
    pub burst_colors: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReactionCounts {
    pub normal: u32,
    pub burst: u32,
}

int_enum! {
    ReactionKind {
        Normal = 0,
        /// A super reaction.
        Burst = 1,
    } default Normal
}

impl Reaction {
    /// How many gave it, by kind.
    pub fn counts(&self) -> ReactionCounts {
        self.count_details.unwrap_or(ReactionCounts { normal: self.count, burst: 0 })
    }

    /// Whether it is ours, in that kind.
    pub fn is_mine(&self, kind: ReactionKind) -> bool {
        if kind == ReactionKind::Burst { self.me_burst } else { self.me }
    }

    /// Counts one more, or one less. Ours counts once, however often it is told.
    pub fn change(&mut self, kind: ReactionKind, mine: bool, add: bool) {
        if mine && self.is_mine(kind) == add {
            return;
        }
        let burst = kind == ReactionKind::Burst;
        let mut counts = self.counts();
        let own = if burst { &mut counts.burst } else { &mut counts.normal };
        *own = if add { *own + 1 } else { own.saturating_sub(1) };
        self.count = counts.normal + counts.burst;
        if burst || self.count_details.is_some() {
            self.count_details = Some(counts);
        }
        if mine {
            *(if burst { &mut self.me_burst } else { &mut self.me }) = add;
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageReference {
    /// 0 for a reply, 1 for a forward.
    #[serde(rename = "type")]
    pub kind: u8,
    pub message_id: Option<Snowflake>,
    pub channel_id: Option<Snowflake>,
    pub guild_id: Option<Snowflake>,
}

/// The copy of a forwarded message.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageSnapshot {
    pub message: Box<Message>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollMedia {
    pub text: Option<String>,
    pub emoji: Option<Emoji>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollAnswer {
    pub answer_id: u32,
    pub poll_media: PollMedia,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollAnswerCount {
    pub id: u32,
    pub count: u32,
    pub me_voted: bool,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollResults {
    pub is_finalized: bool,
    #[serde(deserialize_with = "null_default")]
    pub answer_counts: Vec<PollAnswerCount>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Poll {
    pub question: PollMedia,
    #[serde(deserialize_with = "null_default")]
    pub answers: Vec<PollAnswer>,
    pub expiry: Option<String>,
    pub allow_multiselect: bool,
    pub results: Option<PollResults>,
}

/// What a server says before one calls in a private conversation (U).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CallInfo {
    pub ringable: bool,
}

/// The call that a message tells about, which started with it.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageCall {
    /// Everybody who took part so far: whoever is not there once it is over missed it.
    #[serde(deserialize_with = "null_default")]
    pub participants: Vec<Snowflake>,
    /// `None` while it goes on.
    pub ended_timestamp: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    pub id: Snowflake,
    pub channel_id: Snowflake,
    /// Only on gateway events.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_id: Option<Snowflake>,
    pub author: User,
    /// Only on gateway events in a guild. Has no `user`: see `author`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member: Option<Member>,
    #[serde(deserialize_with = "null_default")]
    pub content: String,
    pub timestamp: String,
    pub edited_timestamp: Option<String>,
    #[serde(rename = "type")]
    pub kind: MessageKind,
    pub flags: MessageFlags,
    #[serde(deserialize_with = "null_default")]
    pub tts: bool,
    #[serde(deserialize_with = "null_default")]
    pub pinned: bool,
    #[serde(deserialize_with = "null_default")]
    pub mention_everyone: bool,
    #[serde(deserialize_with = "null_default")]
    pub mentions: Vec<User>,
    #[serde(deserialize_with = "null_default")]
    pub mention_roles: Vec<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub attachments: Vec<Attachment>,
    #[serde(deserialize_with = "null_default")]
    pub embeds: Vec<Embed>,
    #[serde(deserialize_with = "null_default")]
    pub reactions: Vec<Reaction>,
    #[serde(deserialize_with = "null_default")]
    pub sticker_items: Vec<Sticker>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_reference: Option<MessageReference>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub referenced_message: Option<Box<Message>>,
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub message_snapshots: Vec<MessageSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poll: Option<Poll>,
    /// Only on a [`MessageKind::Call`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<Box<MessageCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<Box<Channel>>,
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
    /// Who answers the components.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub application_id: Option<Snowflake>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webhook_id: Option<Snowflake>,
    /// Echoed by the server so that a client can match its own optimistic copy.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "nonce")]
    pub nonce: Option<String>,
}

pub(crate) fn nonce<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum N {
        S(String),
        I(i64),
    }
    Ok(Option::<N>::deserialize(d)?.map(|n| match n {
        N::S(s) => s,
        N::I(i) => i.to_string(),
    }))
}

/// `MESSAGE_UPDATE` only carries what changed; `None` means "unchanged".
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessagePatch {
    pub id: Snowflake,
    pub channel_id: Snowflake,
    pub guild_id: Option<Snowflake>,
    pub content: Option<String>,
    #[serde(deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    pub edited_timestamp: Option<Option<String>>,
    pub flags: Option<MessageFlags>,
    pub pinned: Option<bool>,
    pub mention_everyone: Option<bool>,
    pub mentions: Option<Vec<User>>,
    pub mention_roles: Option<Vec<Snowflake>>,
    pub attachments: Option<Vec<Attachment>>,
    pub embeds: Option<Vec<Embed>>,
    pub components: Option<Vec<Component>>,
    pub application_id: Option<Snowflake>,
    pub poll: Option<Poll>,
    pub call: Option<Box<MessageCall>>,
    pub thread: Option<Box<Channel>>,
}

impl MessagePatch {
    pub fn apply(self, m: &mut Message) {
        macro_rules! set { ($($f:ident),+) => { $(if let Some(v) = self.$f { m.$f = v; })+ } }
        macro_rules! fill { ($($f:ident),+) => { $(if self.$f.is_some() { m.$f = self.$f; })+ } }
        set!(content, edited_timestamp, flags, pinned, mention_everyone, mentions, mention_roles, attachments, embeds);
        set!(components);
        fill!(application_id, poll, call, thread);
    }
}

// ---- Miscellaneous --------------------------------------------------------

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Invite {
    pub code: String,
    pub guild: Option<Guild>,
    pub channel: Option<Channel>,
    pub inviter: Option<User>,
    pub expires_at: Option<String>,
    pub uses: Option<u32>,
    pub max_uses: Option<u32>,
    pub max_age: Option<u32>,
    pub approximate_member_count: Option<u64>,
    pub approximate_presence_count: Option<u64>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ban {
    pub user: User,
    pub reason: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceState {
    pub guild_id: Option<Snowflake>,
    /// `None` when they left.
    pub channel_id: Option<Snowflake>,
    pub user_id: Snowflake,
    /// Tells our devices apart: ours is the one of the gateway.
    pub session_id: String,
    /// By a moderator, as opposed to `self_deaf` and `self_mute`.
    #[serde(deserialize_with = "null_default")]
    pub deaf: bool,
    #[serde(deserialize_with = "null_default")]
    pub mute: bool,
    #[serde(deserialize_with = "null_default")]
    pub self_deaf: bool,
    #[serde(deserialize_with = "null_default")]
    pub self_mute: bool,
    #[serde(deserialize_with = "null_default")]
    pub self_video: bool,
    #[serde(deserialize_with = "null_default")]
    pub self_stream: bool,
    /// May not speak: no permission, or in the audience of a stage.
    #[serde(deserialize_with = "null_default")]
    pub suppress: bool,
    /// ISO 8601 date, for those who raised their hand on a stage.
    pub request_to_speak_timestamp: Option<String>,
    /// In events of a guild only. Boxed because few states have it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member: Option<Box<Member>>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadState {
    /// The channel.
    pub id: Snowflake,
    #[serde(deserialize_with = "null_default")]
    pub last_message_id: Snowflake,
    #[serde(deserialize_with = "null_default")]
    pub mention_count: u32,
    /// Anything but 0 is not about a channel's messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_state_type: Option<u8>,
}

/// When a mute ends.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MuteEnd {
    /// ISO 8601 date, absent for a mute without an end.
    pub end_time: Option<String>,
    /// What the user chose, in seconds, or -1.
    pub selected_time_window: Option<i64>,
}

int_enum! { NotificationLevel { All = 0, Mentions = 1, Nothing = 2, Inherit = 3 } default Inherit }

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelNotificationSettings {
    pub channel_id: Snowflake,
    pub message_notifications: NotificationLevel,
    #[serde(deserialize_with = "null_default")]
    pub muted: bool,
    pub mute_config: Option<MuteEnd>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuildNotificationSettings {
    /// Absent for direct messages.
    pub guild_id: Option<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub muted: bool,
    pub mute_config: Option<MuteEnd>,
    pub message_notifications: NotificationLevel,
    #[serde(deserialize_with = "null_default")]
    pub suppress_everyone: bool,
    #[serde(deserialize_with = "null_default")]
    pub suppress_roles: bool,
    #[serde(deserialize_with = "null_default")]
    pub channel_overrides: Vec<ChannelNotificationSettings>,
}

/// An organised event of a guild.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduledEvent {
    pub id: Snowflake,
    pub guild_id: Snowflake,
    pub channel_id: Option<Snowflake>,
    pub creator_id: Option<Snowflake>,
    pub name: String,
    pub description: Option<String>,
    pub scheduled_start_time: String,
    pub scheduled_end_time: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub privacy_level: u8,
    /// 1 scheduled, 2 active, 3 completed, 4 canceled.
    #[serde(deserialize_with = "null_default")]
    pub status: u8,
    /// 1 stage, 2 voice, 3 somewhere else.
    #[serde(deserialize_with = "null_default")]
    pub entity_type: u8,
    /// `location` for an event somewhere else.
    pub entity_metadata: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creator: Option<User>,
    /// Interested people, 0 where the server does not say.
    #[serde(deserialize_with = "null_default")]
    pub user_count: u32,
    pub image: Option<String>,
}

/// Lets a program write in a channel.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Webhook {
    pub id: Snowflake,
    /// 1 for an ordinary one, 2 for a followed channel, 3 for an application.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: u8,
    pub channel_id: Option<Snowflake>,
    pub guild_id: Option<Snowflake>,
    pub name: Option<String>,
    pub avatar: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<User>,
    /// Whoever knows it can write in the channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// What a followed channel is, and where.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_guild: Option<WebhookSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_channel: Option<WebhookSource>,
}

/// A guild or a channel that is not one of ours.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WebhookSource {
    pub id: Snowflake,
    pub name: String,
}

/// What the entries of an audit log are about, see [`AuditEntry::action_type`].
pub mod audit {
    pub const GUILD_UPDATE: u32 = 1;
    pub const CHANNEL_CREATE: u32 = 10;
    pub const CHANNEL_UPDATE: u32 = 11;
    pub const CHANNEL_DELETE: u32 = 12;
    pub const OVERWRITE_CREATE: u32 = 13;
    pub const OVERWRITE_UPDATE: u32 = 14;
    pub const OVERWRITE_DELETE: u32 = 15;
    pub const MEMBER_KICK: u32 = 20;
    pub const MEMBER_BAN: u32 = 22;
    pub const MEMBER_UNBAN: u32 = 23;
    pub const MEMBER_UPDATE: u32 = 24;
    pub const MEMBER_ROLES: u32 = 25;
    /// To another voice channel.
    pub const MEMBER_MOVE: u32 = 26;
    /// From a voice channel.
    pub const MEMBER_DISCONNECT: u32 = 27;
    pub const ROLE_CREATE: u32 = 30;
    pub const ROLE_UPDATE: u32 = 31;
    pub const ROLE_DELETE: u32 = 32;
    pub const INVITE_CREATE: u32 = 40;
    pub const INVITE_DELETE: u32 = 42;
    pub const WEBHOOK_CREATE: u32 = 50;
    pub const WEBHOOK_UPDATE: u32 = 51;
    pub const WEBHOOK_DELETE: u32 = 52;
    pub const EMOJI_CREATE: u32 = 60;
    pub const EMOJI_UPDATE: u32 = 61;
    pub const EMOJI_DELETE: u32 = 62;
    pub const MESSAGE_DELETE: u32 = 72;
    pub const MESSAGE_BULK_DELETE: u32 = 73;
    pub const MESSAGE_PIN: u32 = 74;
    pub const MESSAGE_UNPIN: u32 = 75;
    pub const STICKER_CREATE: u32 = 90;
    pub const STICKER_UPDATE: u32 = 91;
    pub const STICKER_DELETE: u32 = 92;
    pub const EVENT_CREATE: u32 = 100;
    pub const EVENT_UPDATE: u32 = 101;
    pub const EVENT_DELETE: u32 = 102;
    pub const THREAD_CREATE: u32 = 110;
    pub const THREAD_UPDATE: u32 = 111;
    pub const THREAD_DELETE: u32 = 112;
    pub const SOUND_CREATE: u32 = 130;
    pub const SOUND_UPDATE: u32 = 131;
    pub const SOUND_DELETE: u32 = 132;
    pub const VOICE_STATUS_UPDATE: u32 = 192;
    pub const VOICE_STATUS_DELETE: u32 = 193;
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AuditEntry {
    pub id: Snowflake,
    /// One of [`audit`], or another number of Discord's list.
    pub action_type: u32,
    pub user_id: Option<Snowflake>,
    pub target_id: Option<String>,
    pub reason: Option<String>,
    /// Objects with `key`, `old_value` and `new_value`.
    #[serde(deserialize_with = "null_default")]
    pub changes: Vec<serde_json::Value>,
    pub options: Option<serde_json::Value>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AuditLog {
    /// Most recent first.
    #[serde(deserialize_with = "null_default")]
    pub audit_log_entries: Vec<AuditEntry>,
    /// The people the entries refer to.
    #[serde(deserialize_with = "null_default")]
    pub users: Vec<User>,
    #[serde(deserialize_with = "null_default")]
    pub webhooks: Vec<Webhook>,
}

// ---- Settings of the account ----------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomStatus {
    pub text: Option<String>,
    pub emoji_id: Option<Snowflake>,
    /// Name of the custom emoji, or the Unicode one itself.
    pub emoji_name: Option<String>,
    /// ISO 8601 date.
    pub expires_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuildFolder {
    /// Absent for a guild that is not in a folder. A number or a text.
    pub id: Option<serde_json::Value>,
    pub name: Option<String>,
    pub color: Option<u32>,
    #[serde(deserialize_with = "null_default")]
    pub guild_ids: Vec<Snowflake>,
}

/// Who may ask to be our friend. `all` implies the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FriendSources {
    // What is left out is refused, where nothing chosen at all means everyone.
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub mutual_friends: bool,
    #[serde(default)]
    pub mutual_guilds: bool,
}

impl Default for FriendSources {
    fn default() -> Self {
        Self { all: true, mutual_friends: true, mutual_guilds: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    pub status: Option<Status>,
    pub custom_status: Option<CustomStatus>,
    pub locale: Option<String>,
    /// The order of the guilds, chosen by the user.
    #[serde(deserialize_with = "null_default")]
    pub guild_folders: Vec<GuildFolder>,
    /// Guilds whose members may not write to us unless they are friends.
    #[serde(deserialize_with = "null_default")]
    pub restricted_guilds: Vec<Snowflake>,
    /// Whether a guild we join is among them from the start.
    #[serde(deserialize_with = "null_default")]
    pub default_guilds_restricted: bool,
    /// Absent when nothing was chosen: everyone may.
    pub friend_source_flags: Option<FriendSources>,
    /// Whether the others see what we play. Absent when nothing was chosen: they do.
    pub show_current_game: Option<bool>,
}

impl UserSettings {
    /// What became different from `before`.
    pub fn changes_since(&self, before: &Self) -> UserSettingsPatch {
        fn changed<T: Clone + PartialEq>(now: &T, before: &T) -> Option<T> {
            (now != before).then(|| now.clone())
        }
        UserSettingsPatch {
            status: changed(&self.status, &before.status).flatten(),
            custom_status: changed(&self.custom_status, &before.custom_status),
            locale: changed(&self.locale, &before.locale).flatten(),
            guild_folders: changed(&self.guild_folders, &before.guild_folders),
            restricted_guilds: changed(&self.restricted_guilds, &before.restricted_guilds),
            default_guilds_restricted: changed(&self.default_guilds_restricted, &before.default_guilds_restricted),
            friend_source_flags: changed(&self.friend_source_flags, &before.friend_source_flags).flatten(),
            show_current_game: changed(&self.show_current_game, &before.show_current_game).flatten(),
        }
    }
}

/// `USER_SETTINGS_UPDATE` only carries what changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettingsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    #[serde(deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    pub custom_status: Option<Option<CustomStatus>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_folders: Option<Vec<GuildFolder>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restricted_guilds: Option<Vec<Snowflake>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_guilds_restricted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub friend_source_flags: Option<FriendSources>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_current_game: Option<bool>,
}

impl UserSettingsPatch {
    pub fn apply(self, settings: &mut UserSettings) {
        settings.status = self.status.or(settings.status);
        if let Some(status) = self.custom_status {
            settings.custom_status = status;
        }
        if self.locale.is_some() {
            settings.locale = self.locale;
        }
        if let Some(folders) = self.guild_folders {
            settings.guild_folders = folders;
        }
        if let Some(guilds) = self.restricted_guilds {
            settings.restricted_guilds = guilds;
        }
        settings.default_guilds_restricted =
            self.default_guilds_restricted.unwrap_or(settings.default_guilds_restricted);
        settings.friend_source_flags = self.friend_source_flags.or(settings.friend_source_flags);
        settings.show_current_game = self.show_current_game.or(settings.show_current_game);
    }
}

/// An error answered by the REST API.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiError {
    pub code: u32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<serde_json::Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn message_tolerates_nulls_missing_and_unknown_fields() {
        let m: Message = serde_json::from_value(json!({
            "id": "1", "channel_id": "2", "type": 200, "nonce": 12, "mentions": null, "flags": null,
            "author": {"id": "3", "username": "loic", "bot": null, "brand_new": {}},
        }))
        .unwrap();
        assert_eq!(m.kind, MessageKind::Unknown(200));
        assert_eq!(m.nonce.as_deref(), Some("12"));
        assert_eq!(m.author.display_name(), "loic");
    }

    #[test]
    fn patch_leaves_absent_fields_alone() {
        let mut m = Message { content: "a".into(), pinned: true, ..Default::default() };
        let p: MessagePatch =
            serde_json::from_value(json!({"id": "1", "channel_id": "2", "content": "b", "edited_timestamp": "now"}))
                .unwrap();
        p.apply(&mut m);
        assert_eq!((m.content.as_str(), m.pinned, m.edited_timestamp.as_deref()), ("b", true, Some("now")));
    }

    #[test]
    fn guild_normalizes_both_shapes() {
        for v in [
            json!({"id": "1", "name": "g", "roles": []}),
            json!({"id": "1", "properties": {"id": "1", "name": "g"}, "channels": null}),
        ] {
            assert_eq!(Guild::normalize(v).unwrap().name, "g");
        }
    }

    #[test]
    fn what_decorates_never_hides_who_wears_it() {
        let user: User = serde_json::from_value(json!({
            "id": "3", "username": "loic",
            "primary_guild": {"identity_guild_id": "9", "identity_enabled": true, "tag": "HEAT", "badge": "abc"},
            "avatar_decoration_data": {"asset": "a_fed", "sku_id": "11", "expires_at": null},
            "collectibles": {"nameplate": {"asset": "nameplates/angel/", "palette": "sky", "label": "L", "expires_at": null}},
        }))
        .unwrap();
        assert_eq!(user.primary_guild.as_ref().unwrap().shown(), Some((Snowflake(9), "HEAT")));
        assert_eq!(user.avatar_decoration_data.as_ref().unwrap().asset, "a_fed");
        assert_eq!(user.collectibles.as_ref().unwrap().nameplate.as_ref().unwrap().palette, "sky");
        let odd: User = serde_json::from_value(json!({
            "id": "3", "username": "loic", "primary_guild": 12, "avatar_decoration_data": "x", "collectibles": {"nameplate": []},
        }))
        .unwrap();
        assert_eq!((odd.username.as_str(), odd.primary_guild, odd.avatar_decoration_data), ("loic", None, None));
        // Nothing is added to what our own server writes.
        let plain = serde_json::to_value(User::default()).unwrap();
        assert!(plain.get("primary_guild").is_none() && plain.get("collectibles").is_none());
    }

    #[test]
    fn a_tag_shows_only_while_it_is_confirmed() {
        let read = |v| serde_json::from_value::<PrimaryGuild>(v).unwrap();
        for hidden in [
            json!({"identity_guild_id": "9", "identity_enabled": false, "tag": "HEAT"}),
            json!({"identity_guild_id": "9", "identity_enabled": null, "tag": null}),
            json!({"identity_guild_id": null, "identity_enabled": true, "tag": "HEAT"}),
            json!({"identity_guild_id": "9", "identity_enabled": true, "tag": " "}),
        ] {
            assert_eq!(read(hidden).shown(), None);
        }
    }

    #[test]
    fn roles_have_one_colour_or_several() {
        let read = |colors| {
            let role = json!({"id": "1", "color": 5, "colors": colors});
            serde_json::from_value::<Role>(role).unwrap().gradient()
        };
        assert_eq!(read(json!(null)), None);
        assert_eq!(read(json!({"primary_color": 5, "secondary_color": null, "tertiary_color": null})), None);
        let two = RoleColors { primary_color: 5, secondary_color: Some(6), tertiary_color: None };
        assert_eq!(read(json!({"primary_color": 5, "secondary_color": 6})), Some(two));
        assert_eq!(read(serde_json::to_value(RoleColors::HOLOGRAPHIC).unwrap()), Some(RoleColors::HOLOGRAPHIC));
    }

    #[test]
    fn both_kinds_of_reaction_are_counted_apart() {
        let mut r: Reaction = serde_json::from_value(json!({
            "count": 3, "me": false, "me_burst": false, "emoji": {"name": "🔥"},
            "count_details": {"burst": 1, "normal": 2}, "burst_colors": ["#f0ca59"],
        }))
        .unwrap();
        r.change(ReactionKind::Burst, true, true);
        r.change(ReactionKind::Burst, true, true);
        assert_eq!((r.count, r.counts(), r.me, r.me_burst), (4, ReactionCounts { normal: 2, burst: 2 }, false, true));
        r.change(ReactionKind::Normal, false, false);
        assert_eq!((r.count, r.counts().normal), (3, 1));
        r.change(ReactionKind::Burst, true, false);
        assert_eq!((r.count, r.me_burst), (2, false));
        // A server that says nothing of super reactions.
        let mut plain = Reaction { count: 1, ..Default::default() };
        plain.change(ReactionKind::Normal, true, true);
        assert_eq!((plain.count, plain.me, plain.count_details), (2, true, None));
    }

    #[test]
    fn emoji_identity_ignores_renames() {
        let a = Emoji { id: Some(Snowflake(1)), name: Some("a".into()), ..Default::default() };
        let b = Emoji { id: Some(Snowflake(1)), name: Some("b".into()), ..Default::default() };
        assert!(a.same(&b));
        assert_eq!(a.reaction_key(), "a:1");
        assert!(!a.same(&Emoji { id: None, name: Some("a".into()), ..Default::default() }));
    }
}
