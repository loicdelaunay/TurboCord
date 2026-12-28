//! Gateway frames and the events carried by them.

use crate::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};

/// Operation codes of the main gateway used by either side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Opcode {
    Dispatch = 0,
    Heartbeat = 1,
    Identify = 2,
    PresenceUpdate = 3,
    VoiceStateUpdate = 4,
    Resume = 6,
    Reconnect = 7,
    RequestGuildMembers = 8,
    InvalidSession = 9,
    Hello = 10,
    HeartbeatAck = 11,
    /// Superseded by [`Opcode::GuildSubscriptionsBulk`], still spoken by older servers.
    GuildSubscriptions = 14,
    GuildSubscriptionsBulk = 37,
}

impl Opcode {
    pub const fn from_code(op: u8) -> Option<Self> {
        Some(match op {
            0 => Self::Dispatch,
            1 => Self::Heartbeat,
            2 => Self::Identify,
            3 => Self::PresenceUpdate,
            4 => Self::VoiceStateUpdate,
            6 => Self::Resume,
            7 => Self::Reconnect,
            8 => Self::RequestGuildMembers,
            9 => Self::InvalidSession,
            10 => Self::Hello,
            11 => Self::HeartbeatAck,
            14 => Self::GuildSubscriptions,
            37 => Self::GuildSubscriptionsBulk,
            _ => return None,
        })
    }
}

/// Close codes with a meaning for either side.
pub mod close {
    pub const UNKNOWN_ERROR: u16 = 4000;
    pub const UNKNOWN_OPCODE: u16 = 4001;
    pub const DECODE_ERROR: u16 = 4002;
    pub const NOT_AUTHENTICATED: u16 = 4003;
    /// The token is dead: forget it, do not reconnect.
    pub const AUTHENTICATION_FAILED: u16 = 4004;
    pub const ALREADY_AUTHENTICATED: u16 = 4005;
    pub const INVALID_SEQ: u16 = 4007;
    pub const RATE_LIMITED: u16 = 4008;
    pub const SESSION_TIMED_OUT: u16 = 4009;
    pub const INVALID_VERSION: u16 = 4012;
}

/// A frame whose payload stays unparsed until its operation is known.
#[derive(Deserialize, Debug)]
pub struct RawFrame<'a> {
    pub op: u8,
    #[serde(borrow, default)]
    pub d: Option<&'a RawValue>,
    #[serde(default)]
    pub s: Option<u64>,
    #[serde(borrow, default)]
    pub t: Option<std::borrow::Cow<'a, str>>,
}

/// A frame about to be sent.
#[derive(Serialize, Debug)]
pub struct Frame<'a, T> {
    pub op: u8,
    pub d: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub s: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<&'a str>,
}

/// Entries plus a version: some servers wrap lists that way, some do not.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Versioned<T> {
    Plain(Vec<T>),
    Wrapped { entries: Vec<T> },
}

impl<T> Default for Versioned<T> {
    fn default() -> Self {
        Self::Plain(Vec::new())
    }
}

impl<T> Versioned<T> {
    pub fn into_inner(self) -> Vec<T> {
        match self {
            Self::Plain(v) | Self::Wrapped { entries: v } => v,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ready {
    pub v: u8,
    pub user: User,
    pub session_id: String,
    pub resume_gateway_url: Option<String>,
    /// Raw because of their two shapes: go through [`Guild::normalize`].
    pub guilds: Vec<Value>,
    /// Users referred to by identifier elsewhere in this payload.
    pub users: Vec<User>,
    /// Our own membership in each guild, in the order of `guilds`.
    pub merged_members: Vec<Vec<Member>>,
    pub private_channels: Vec<Channel>,
    pub relationships: Vec<Relationship>,
    pub presences: Vec<Presence>,
    pub read_state: Versioned<ReadState>,
    pub user_guild_settings: Versioned<GuildNotificationSettings>,
    /// A replacement token to store, when the server rotates it.
    pub auth_token: Option<String>,
    /// Something the user must do on the official site before going further.
    pub required_action: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MergedPresences {
    pub guilds: Vec<Vec<Presence>>,
    pub friends: Vec<Presence>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadySupplemental {
    pub merged_presences: MergedPresences,
    pub merged_members: Vec<Vec<Member>>,
    pub lazy_private_channels: Vec<Channel>,
}

/// Group header or member, in the member list the server sorts for us.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemberListItem {
    /// `id` is a role, or `"online"` / `"offline"`.
    Group {
        id: String,
        #[serde(default)]
        count: u32,
    },
    Member(Box<MemberListEntry>),
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MemberListEntry {
    #[serde(flatten)]
    pub member: Member,
    pub presence: Option<Presence>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum MemberListOp {
    #[serde(rename = "SYNC")]
    Sync { range: [u32; 2], items: Vec<MemberListItem> },
    #[serde(rename = "INSERT")]
    Insert { index: u32, item: MemberListItem },
    #[serde(rename = "UPDATE")]
    Update { index: u32, item: MemberListItem },
    #[serde(rename = "DELETE")]
    Delete { index: u32 },
    #[serde(rename = "INVALIDATE")]
    Invalidate { range: [u32; 2] },
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MemberListGroup {
    pub id: String,
    pub count: u32,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MemberListUpdate {
    pub guild_id: Snowflake,
    /// Channels with the same visibility share a list.
    pub id: String,
    pub member_count: u32,
    pub online_count: u32,
    pub groups: Vec<MemberListGroup>,
    pub ops: Vec<MemberListOp>,
}

macro_rules! payload {
    ($($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident: $t:ty),* $(,)? })+) => { $(
        $(#[$m])*
        #[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $name { $($(#[$fm])* pub $f: $t),* }
    )+ };
}

payload! {
    GuildDelete { id: Snowflake, /** An outage, as opposed to having left. */ unavailable: bool }
    GuildRole { guild_id: Snowflake, role: Role }
    GuildRoleDelete { guild_id: Snowflake, role_id: Snowflake }
    GuildEmojis { guild_id: Snowflake, emojis: Vec<Emoji> }
    GuildStickers { guild_id: Snowflake, stickers: Vec<Sticker> }
    GuildMember { guild_id: Snowflake, #[serde(flatten)] member: Member }
    GuildMemberRemove { guild_id: Snowflake, user: User }
    GuildBan { guild_id: Snowflake, user: User }
    GuildMembersChunk { guild_id: Snowflake, members: Vec<Member>, presences: Vec<Presence>, not_found: Vec<Value>, nonce: Option<String> }
    MessageDelete { id: Snowflake, channel_id: Snowflake, guild_id: Option<Snowflake> }
    MessageDeleteBulk { ids: Vec<Snowflake>, channel_id: Snowflake, guild_id: Option<Snowflake> }
    MessageAck { channel_id: Snowflake, message_id: Snowflake, mention_count: Option<u32> }
    ReactionEvent { user_id: Snowflake, channel_id: Snowflake, message_id: Snowflake, guild_id: Option<Snowflake>, emoji: Emoji }
    PollVote { user_id: Snowflake, channel_id: Snowflake, message_id: Snowflake, answer_id: u32 }
    TypingStart { channel_id: Snowflake, guild_id: Option<Snowflake>, user_id: Snowflake, /** Unix seconds. */ timestamp: u64, member: Option<Member> }
    ChannelPins { channel_id: Snowflake, guild_id: Option<Snowflake>, last_pin_timestamp: Option<String> }
    ChannelRecipient { channel_id: Snowflake, user: User }
    ThreadListSync { guild_id: Snowflake, channel_ids: Option<Vec<Snowflake>>, threads: Vec<Channel> }
}

macro_rules! events {
    ($($variant:ident($t:ty) = $name:literal),+ $(,)?) => {
        /// A dispatched event.
        #[derive(Clone, PartialEq, Debug)]
        pub enum Event {
            $($variant($t),)+
            GuildCreate(Box<Guild>),
            GuildUpdate(Box<Guild>),
            Resumed,
            /// An event this version does nothing with. Its name is kept for
            /// the network inspector.
            Unknown(String),
        }

        impl Event {
            pub fn parse(name: &str, data: Option<&RawValue>) -> serde_json::Result<Self> {
                let raw = data.map_or("null", RawValue::get);
                Ok(match name {
                    $($name => Self::$variant(serde_json::from_str(raw)?),)+
                    "GUILD_CREATE" => Self::GuildCreate(Box::new(Guild::normalize(serde_json::from_str(raw)?)?)),
                    "GUILD_UPDATE" => Self::GuildUpdate(Box::new(Guild::normalize(serde_json::from_str(raw)?)?)),
                    "RESUMED" => Self::Resumed,
                    other => Self::Unknown(other.to_owned()),
                })
            }

            /// Name on the wire.
            pub fn name(&self) -> &str {
                match self {
                    $(Self::$variant(_) => $name,)+
                    Self::GuildCreate(_) => "GUILD_CREATE",
                    Self::GuildUpdate(_) => "GUILD_UPDATE",
                    Self::Resumed => "RESUMED",
                    Self::Unknown(n) => n,
                }
            }

            pub fn to_value(&self) -> serde_json::Result<Value> {
                match self {
                    $(Self::$variant(d) => serde_json::to_value(d),)+
                    Self::GuildCreate(d) | Self::GuildUpdate(d) => serde_json::to_value(d),
                    Self::Resumed | Self::Unknown(_) => Ok(Value::Object(Default::default())),
                }
            }
        }
    };
}

events! {
    Ready(Box<Ready>) = "READY",
    ReadySupplemental(Box<ReadySupplemental>) = "READY_SUPPLEMENTAL",
    GuildDelete(GuildDelete) = "GUILD_DELETE",
    GuildRoleCreate(GuildRole) = "GUILD_ROLE_CREATE",
    GuildRoleUpdate(GuildRole) = "GUILD_ROLE_UPDATE",
    GuildRoleDelete(GuildRoleDelete) = "GUILD_ROLE_DELETE",
    GuildEmojisUpdate(GuildEmojis) = "GUILD_EMOJIS_UPDATE",
    GuildStickersUpdate(GuildStickers) = "GUILD_STICKERS_UPDATE",
    GuildMemberAdd(Box<GuildMember>) = "GUILD_MEMBER_ADD",
    GuildMemberUpdate(Box<GuildMember>) = "GUILD_MEMBER_UPDATE",
    GuildMemberRemove(Box<GuildMemberRemove>) = "GUILD_MEMBER_REMOVE",
    GuildMembersChunk(GuildMembersChunk) = "GUILD_MEMBERS_CHUNK",
    GuildMemberListUpdate(MemberListUpdate) = "GUILD_MEMBER_LIST_UPDATE",
    GuildBanAdd(Box<GuildBan>) = "GUILD_BAN_ADD",
    GuildBanRemove(Box<GuildBan>) = "GUILD_BAN_REMOVE",
    ChannelCreate(Box<Channel>) = "CHANNEL_CREATE",
    ChannelUpdate(Box<Channel>) = "CHANNEL_UPDATE",
    ChannelDelete(Box<Channel>) = "CHANNEL_DELETE",
    ChannelPinsUpdate(ChannelPins) = "CHANNEL_PINS_UPDATE",
    ChannelRecipientAdd(Box<ChannelRecipient>) = "CHANNEL_RECIPIENT_ADD",
    ChannelRecipientRemove(Box<ChannelRecipient>) = "CHANNEL_RECIPIENT_REMOVE",
    ThreadCreate(Box<Channel>) = "THREAD_CREATE",
    ThreadUpdate(Box<Channel>) = "THREAD_UPDATE",
    ThreadDelete(Box<Channel>) = "THREAD_DELETE",
    ThreadListSync(ThreadListSync) = "THREAD_LIST_SYNC",
    MessageCreate(Box<Message>) = "MESSAGE_CREATE",
    MessageUpdate(Box<MessagePatch>) = "MESSAGE_UPDATE",
    MessageDelete(MessageDelete) = "MESSAGE_DELETE",
    MessageDeleteBulk(MessageDeleteBulk) = "MESSAGE_DELETE_BULK",
    MessageAck(MessageAck) = "MESSAGE_ACK",
    MessageReactionAdd(ReactionEvent) = "MESSAGE_REACTION_ADD",
    MessageReactionRemove(ReactionEvent) = "MESSAGE_REACTION_REMOVE",
    MessageReactionRemoveAll(ReactionEvent) = "MESSAGE_REACTION_REMOVE_ALL",
    MessageReactionRemoveEmoji(ReactionEvent) = "MESSAGE_REACTION_REMOVE_EMOJI",
    MessagePollVoteAdd(PollVote) = "MESSAGE_POLL_VOTE_ADD",
    MessagePollVoteRemove(PollVote) = "MESSAGE_POLL_VOTE_REMOVE",
    TypingStart(Box<TypingStart>) = "TYPING_START",
    PresenceUpdate(Presence) = "PRESENCE_UPDATE",
    UserUpdate(Box<User>) = "USER_UPDATE",
    RelationshipAdd(Box<Relationship>) = "RELATIONSHIP_ADD",
    RelationshipUpdate(Box<Relationship>) = "RELATIONSHIP_UPDATE",
    RelationshipRemove(Box<Relationship>) = "RELATIONSHIP_REMOVE",
    UserGuildSettingsUpdate(GuildNotificationSettings) = "USER_GUILD_SETTINGS_UPDATE",
    VoiceStateUpdate(VoiceState) = "VOICE_STATE_UPDATE",
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Event {
        let f: RawFrame = serde_json::from_str(json).unwrap();
        Event::parse(f.t.as_deref().unwrap(), f.d).unwrap()
    }

    #[test]
    fn known_and_unknown_events() {
        let e = parse(r#"{"op":0,"s":3,"t":"MESSAGE_DELETE","d":{"id":"1","channel_id":"2"}}"#);
        assert_eq!(
            e,
            Event::MessageDelete(MessageDelete { id: Snowflake(1), channel_id: Snowflake(2), guild_id: None })
        );
        assert_eq!(e.name(), "MESSAGE_DELETE");
        assert_eq!(parse(r#"{"op":0,"t":"SOMETHING_NEW","d":{}}"#), Event::Unknown("SOMETHING_NEW".into()));
    }

    #[test]
    fn ready_reads_both_list_shapes() {
        for rs in [
            r#"[{"id":"1","mention_count":2}]"#,
            r#"{"entries":[{"id":"1","mention_count":2}],"version":1,"partial":false}"#,
        ] {
            let Event::Ready(r) = parse(&format!(r#"{{"op":0,"t":"READY","d":{{"read_state":{rs}}}}}"#)) else {
                panic!()
            };
            assert_eq!(r.read_state.into_inner()[0].mention_count, 2);
        }
    }

    #[test]
    fn member_list_operations() {
        let Event::GuildMemberListUpdate(u) = parse(
            r#"{"op":0,"t":"GUILD_MEMBER_LIST_UPDATE","d":{"guild_id":"1","id":"everyone","ops":[
                {"op":"SYNC","range":[0,99],"items":[{"group":{"id":"online","count":1}},{"member":{"user":{"id":"5","username":"x"},"roles":[],"presence":{"status":"idle"}}}]},
                {"op":"DELETE","index":4}]}}"#,
        ) else {
            panic!()
        };
        let MemberListOp::Sync { items, .. } = &u.ops[0] else { panic!() };
        let MemberListItem::Member(m) = &items[1] else { panic!() };
        assert_eq!(m.member.id(), Some(Snowflake(5)));
        assert_eq!(m.presence.as_ref().unwrap().status, Status::Idle);
        assert_eq!(u.ops[1], MemberListOp::Delete { index: 4 });
    }

    #[test]
    fn events_survive_a_round_trip() {
        let e = Event::GuildMemberAdd(Box::new(GuildMember {
            guild_id: Snowflake(1),
            member: Member { nick: Some("n".into()), ..Default::default() },
        }));
        let raw = serde_json::value::to_raw_value(&e.to_value().unwrap()).unwrap();
        assert_eq!(Event::parse(e.name(), Some(&raw)).unwrap(), e);
    }
}
