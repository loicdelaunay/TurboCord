use crate::{Permissions, Snowflake};
use bitflags::bitflags;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// `null` where a default is expected: several servers send it for empty lists.
fn null_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// Tells an absent field (`None`) from an explicit `null` (`Some(None)`), which
/// partial updates use to clear a value.
pub fn double_option<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(d).map(Some)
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
}

impl Member {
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

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ForumTag {
    pub id: Snowflake,
    pub name: String,
    pub moderated: bool,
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
    pub icon: Option<String>,
    /// Owner of a group conversation, or author of a thread.
    pub owner_id: Option<Snowflake>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_metadata: Option<ThreadMetadata>,
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub available_tags: Vec<ForumTag>,
    #[serde(deserialize_with = "null_default", skip_serializing_if = "Vec::is_empty")]
    pub applied_tags: Vec<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub message_count: u32,
    #[serde(deserialize_with = "null_default")]
    pub member_count: u32,
    pub bitrate: Option<u32>,
    pub user_limit: Option<u32>,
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
    pub footer: Option<EmbedCredit>,
    pub image: Option<EmbedMedia>,
    pub thumbnail: Option<EmbedMedia>,
    pub video: Option<EmbedMedia>,
    pub provider: Option<EmbedCredit>,
    pub author: Option<EmbedCredit>,
    #[serde(deserialize_with = "null_default")]
    pub fields: Vec<EmbedField>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reaction {
    pub count: u32,
    pub me: bool,
    pub emoji: Emoji,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<Box<Channel>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webhook_id: Option<Snowflake>,
    /// Echoed by the server so that a client can match its own optimistic copy.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "nonce")]
    pub nonce: Option<String>,
}

fn nonce<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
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
    pub poll: Option<Poll>,
    pub thread: Option<Box<Channel>>,
}

impl MessagePatch {
    pub fn apply(self, m: &mut Message) {
        macro_rules! set { ($($f:ident),+) => { $(if let Some(v) = self.$f { m.$f = v; })+ } }
        set!(content, edited_timestamp, flags, pinned, mention_everyone, mentions, mention_roles, attachments, embeds);
        if self.poll.is_some() {
            m.poll = self.poll;
        }
        if self.thread.is_some() {
            m.thread = self.thread;
        }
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
    pub channel_id: Option<Snowflake>,
    pub user_id: Snowflake,
    pub session_id: String,
    pub deaf: bool,
    pub mute: bool,
    pub self_deaf: bool,
    pub self_mute: bool,
    pub self_video: bool,
    pub self_stream: bool,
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

int_enum! { NotificationLevel { All = 0, Mentions = 1, Nothing = 2, Inherit = 3 } default Inherit }

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelNotificationSettings {
    pub channel_id: Snowflake,
    pub message_notifications: NotificationLevel,
    #[serde(deserialize_with = "null_default")]
    pub muted: bool,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuildNotificationSettings {
    /// Absent for direct messages.
    pub guild_id: Option<Snowflake>,
    #[serde(deserialize_with = "null_default")]
    pub muted: bool,
    pub message_notifications: NotificationLevel,
    #[serde(deserialize_with = "null_default")]
    pub suppress_everyone: bool,
    #[serde(deserialize_with = "null_default")]
    pub suppress_roles: bool,
    #[serde(deserialize_with = "null_default")]
    pub channel_overrides: Vec<ChannelNotificationSettings>,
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
    fn emoji_identity_ignores_renames() {
        let a = Emoji { id: Some(Snowflake(1)), name: Some("a".into()), ..Default::default() };
        let b = Emoji { id: Some(Snowflake(1)), name: Some("b".into()), ..Default::default() };
        assert!(a.same(&b));
        assert_eq!(a.reaction_key(), "a:1");
        assert!(!a.same(&Emoji { id: None, name: Some("a".into()), ..Default::default() }));
    }
}
