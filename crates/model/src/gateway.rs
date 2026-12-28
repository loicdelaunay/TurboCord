//! Gateway frames and the events carried by them.

use crate::*;
use entity::{nonce, null_default};
use serde::{Deserialize, Deserializer, Serialize, de};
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
    Wrapped {
        entries: Vec<T>,
        #[serde(default)]
        version: u32,
        /// Whether the client is expected to keep what is not listed.
        #[serde(default)]
        partial: bool,
    },
}

impl<T> Default for Versioned<T> {
    fn default() -> Self {
        Self::Plain(Vec::new())
    }
}

impl<T> Versioned<T> {
    pub fn into_inner(self) -> Vec<T> {
        match self {
            Self::Plain(v) | Self::Wrapped { entries: v, .. } => v,
        }
    }

    pub fn whole(entries: Vec<T>) -> Self {
        Self::Wrapped { entries, version: 0, partial: false }
    }
}

/// Servers keep whatever clients put there: something odd is no reason to be
/// unable to connect.
fn readable<'de, D: Deserializer<'de>, T: Default + de::DeserializeOwned>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

/// Reads guilds one by one, in either shape. As a whole, their generic form
/// would take ten times the size of the text, memory that the allocator rarely
/// gives back. One that cannot be read must not hide the others.
fn guilds<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Option<Guild>>, D::Error> {
    struct List;
    impl<'de> de::Visitor<'de> for List {
        type Value = Vec<Option<Guild>>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a list of guilds")
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }
        fn visit_seq<A: de::SeqAccess<'de>>(self, mut list: A) -> Result<Self::Value, A::Error> {
            let mut guilds = Vec::new();
            while let Some(raw) = list.next_element::<Box<RawValue>>()? {
                guilds.push(serde_json::from_str(raw.get()).and_then(Guild::normalize).ok());
            }
            Ok(guilds)
        }
    }
    d.deserialize_any(List)
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ready {
    pub v: u8,
    pub user: User,
    pub session_id: String,
    pub resume_gateway_url: Option<String>,
    /// `None` for one that could not be read: other lists follow the same order.
    #[serde(deserialize_with = "guilds")]
    pub guilds: Vec<Option<Guild>>,
    /// Users referred to by identifier elsewhere in this payload.
    pub users: Vec<User>,
    /// Our own membership in each guild, in the order of `guilds`.
    pub merged_members: Vec<Vec<Member>>,
    pub private_channels: Vec<Channel>,
    pub relationships: Vec<Relationship>,
    pub presences: Vec<Presence>,
    pub read_state: Versioned<ReadState>,
    pub user_guild_settings: Versioned<GuildNotificationSettings>,
    /// Absent where they have to be asked with a request.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "readable")]
    pub user_settings: Option<UserSettings>,
    /// Every connection of the account, this one included.
    #[serde(deserialize_with = "readable")]
    pub sessions: Vec<Session>,
    /// A replacement token to store, when the server rotates it.
    pub auth_token: Option<String>,
    /// Something the user must do on the official site before going further.
    pub required_action: Option<String>,
}

/// A connection of our account.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// `all` for the summary of the others.
    pub session_id: String,
    pub status: Status,
    #[serde(deserialize_with = "null_default")]
    pub activities: Vec<Activity>,
    pub client_info: ClientInfo,
    #[serde(deserialize_with = "null_default")]
    pub active: bool,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientInfo {
    /// `desktop`, `web` or `mobile`.
    pub client: Option<String>,
    pub os: Option<String>,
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
    GuildMembersChunk { guild_id: Snowflake, members: Vec<Member>, presences: Vec<Presence>, not_found: Vec<Value>, nonce: Option<String>, chunk_index: u32, chunk_count: u32 }
    MessageDelete { id: Snowflake, channel_id: Snowflake, guild_id: Option<Snowflake> }
    MessageDeleteBulk { ids: Vec<Snowflake>, channel_id: Snowflake, guild_id: Option<Snowflake> }
    MessageAck {
        channel_id: Snowflake,
        message_id: Snowflake,
        mention_count: Option<u32>,
        /** Marked unread on purpose, as opposed to read. */
        #[serde(deserialize_with = "null_default", skip_serializing_if = "std::ops::Not::not")] manual: bool,
    }
    ReactionEvent { user_id: Snowflake, channel_id: Snowflake, message_id: Snowflake, guild_id: Option<Snowflake>, emoji: Emoji }
    PollVote { user_id: Snowflake, channel_id: Snowflake, message_id: Snowflake, answer_id: u32 }
    TypingStart { channel_id: Snowflake, guild_id: Option<Snowflake>, user_id: Snowflake, /** Unix seconds. */ timestamp: u64, member: Option<Member> }
    ChannelPins { channel_id: Snowflake, guild_id: Option<Snowflake>, last_pin_timestamp: Option<String> }
    ChannelRecipient { channel_id: Snowflake, user: User }
    ThreadListSync {
        guild_id: Snowflake,
        channel_ids: Option<Vec<Snowflake>>,
        threads: Vec<Channel>,
        /** Ours, in those we joined. `None` when the server does not say. */
        members: Option<Vec<ThreadMember>>,
    }
    /** Ours changed. */
    ThreadMemberUpdate { guild_id: Snowflake, #[serde(flatten)] member: ThreadMember }
    ThreadMembersUpdate {
        id: Snowflake,
        guild_id: Snowflake,
        member_count: u32,
        #[serde(deserialize_with = "null_default")] added_members: Vec<ThreadMember>,
        #[serde(deserialize_with = "null_default")] removed_member_ids: Vec<Snowflake>,
    }
    ChannelUnread { id: Snowflake, last_message_id: Option<Snowflake> }
    /** Channels that changed in a guild without a subscription, whose messages are not received. */
    ChannelUnreadUpdate { guild_id: Snowflake, channel_unread_updates: Vec<ChannelUnread> }
    /** The same, with the voice channels. */
    PassiveUpdate {
        guild_id: Snowflake,
        #[serde(deserialize_with = "null_default")] updated_channels: Vec<ChannelUnread>,
        #[serde(deserialize_with = "null_default")] updated_voice_states: Vec<VoiceState>,
        #[serde(deserialize_with = "null_default")] removed_voice_states: Vec<Snowflake>,
    }
    ReactionGroup { users: Vec<Snowflake>, emoji: Emoji }
    ReactionAddMany {
        channel_id: Snowflake,
        message_id: Snowflake,
        guild_id: Option<Snowflake>,
        reactions: Vec<ReactionGroup>,
    }
    /** What became of an interaction of ours. */
    Interaction { id: Snowflake, #[serde(deserialize_with = "nonce")] nonce: Option<String> }
    /** Suggestions for the option of a command being typed. */
    Suggestions { #[serde(deserialize_with = "nonce")] nonce: Option<String>, choices: Vec<Choice> }
    Choice {
        name: String,
        name_localized: Option<String>,
        /** Text or number, to be sent back as it is. */
        value: Value,
    }
    PartialApplication { id: Snowflake, name: String }
    /** A form an application wants filled. */
    Modal {
        id: Snowflake,
        channel_id: Snowflake,
        application: PartialApplication,
        #[serde(deserialize_with = "nonce")] nonce: Option<String>,
        custom_id: String,
        title: String,
        components: Vec<Value>,
    }
    UserNote { /** The other person. */ id: Snowflake, note: String }
    /** The commands of a guild have to be read again. */
    CommandsChanged { guild_id: Snowflake }
    LimitedRequest { guild_id: Snowflake, #[serde(deserialize_with = "nonce")] nonce: Option<String> }
    /** The server ignored a request for members made too soon after another. */
    RateLimited { retry_after: f64, meta: LimitedRequest }
    EventUser { guild_id: Snowflake, guild_scheduled_event_id: Snowflake, user_id: Snowflake }
    WebhooksUpdate { guild_id: Snowflake, channel_id: Snowflake }
    AuditLogEntry { guild_id: Snowflake, #[serde(flatten)] entry: AuditEntry }
}

macro_rules! events {
    ($($(#[$m:meta])* $variant:ident($t:ty) = $name:literal),+ $(,)?) => {
        /// A dispatched event.
        #[derive(Clone, PartialEq, Debug)]
        pub enum Event {
            $($(#[$m])* $variant($t),)+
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
    ThreadMemberUpdate(ThreadMemberUpdate) = "THREAD_MEMBER_UPDATE",
    ThreadMembersUpdate(ThreadMembersUpdate) = "THREAD_MEMBERS_UPDATE",
    ChannelUnreadUpdate(ChannelUnreadUpdate) = "CHANNEL_UNREAD_UPDATE",
    PassiveUpdate(PassiveUpdate) = "PASSIVE_UPDATE_V2",
    MessageCreate(Box<Message>) = "MESSAGE_CREATE",
    MessageUpdate(Box<MessagePatch>) = "MESSAGE_UPDATE",
    MessageDelete(MessageDelete) = "MESSAGE_DELETE",
    MessageDeleteBulk(MessageDeleteBulk) = "MESSAGE_DELETE_BULK",
    MessageAck(MessageAck) = "MESSAGE_ACK",
    MessageReactionAdd(ReactionEvent) = "MESSAGE_REACTION_ADD",
    MessageReactionAddMany(ReactionAddMany) = "MESSAGE_REACTION_ADD_MANY",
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
    UserSettingsUpdate(Box<UserSettingsPatch>) = "USER_SETTINGS_UPDATE",
    UserNoteUpdate(UserNote) = "USER_NOTE_UPDATE",
    SessionsReplace(Vec<Session>) = "SESSIONS_REPLACE",
    VoiceStateUpdate(VoiceState) = "VOICE_STATE_UPDATE",
    /// Received by the server, the application has not answered yet.
    InteractionCreate(Interaction) = "INTERACTION_CREATE",
    InteractionSuccess(Interaction) = "INTERACTION_SUCCESS",
    InteractionFailure(Interaction) = "INTERACTION_FAILURE",
    InteractionModalCreate(Box<Modal>) = "INTERACTION_MODAL_CREATE",
    AutocompleteResponse(Suggestions) = "APPLICATION_COMMAND_AUTOCOMPLETE_RESPONSE",
    CommandsChanged(CommandsChanged) = "GUILD_APPLICATION_COMMAND_INDEX_UPDATE",
    RateLimited(RateLimited) = "RATE_LIMITED",
    ScheduledEventCreate(Box<ScheduledEvent>) = "GUILD_SCHEDULED_EVENT_CREATE",
    ScheduledEventUpdate(Box<ScheduledEvent>) = "GUILD_SCHEDULED_EVENT_UPDATE",
    ScheduledEventDelete(Box<ScheduledEvent>) = "GUILD_SCHEDULED_EVENT_DELETE",
    ScheduledEventUserAdd(EventUser) = "GUILD_SCHEDULED_EVENT_USER_ADD",
    ScheduledEventUserRemove(EventUser) = "GUILD_SCHEDULED_EVENT_USER_REMOVE",
    WebhooksUpdate(WebhooksUpdate) = "WEBHOOKS_UPDATE",
    AuditLogEntryCreate(Box<AuditLogEntry>) = "GUILD_AUDIT_LOG_ENTRY_CREATE",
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
    fn guilds_of_ready_are_read_apart() {
        let Event::Ready(r) = parse(
            r#"{"op":0,"t":"READY","d":{"v":9,"guilds":[
                {"id":"1","properties":{"name":"a","default_message_notifications":1}},
                {"id":"no"},
                {"id":"3","name":"c","voice_states":[{"user_id":"5","channel_id":"6"}],"default_message_notifications":null}
            ],"session_id":"s","user_settings":{"status":"dnd"},"sessions":null}}"#,
        ) else {
            panic!()
        };
        let [Some(a), None, Some(c)] = r.guilds.as_slice() else { panic!("{:?}", r.guilds) };
        assert_eq!((a.name.as_str(), a.default_message_notifications), ("a", Some(NotificationLevel::Mentions)));
        assert_eq!((c.name.as_str(), c.default_message_notifications, c.voice_states.len()), ("c", None, 1));
        assert_eq!((r.session_id.as_str(), r.user_settings.unwrap().status), ("s", Some(Status::Dnd)));
        let odd = r#"{"op":0,"t":"READY","d":{"guilds":null,"user_settings":{"locale":5}}}"#;
        let Event::Ready(r) = parse(odd) else { panic!() };
        assert!(r.guilds.is_empty() && r.user_settings.is_none());
    }

    #[test]
    fn grouped_and_interaction_events() {
        let Event::PassiveUpdate(u) = parse(
            r#"{"op":0,"t":"PASSIVE_UPDATE_V2","d":{"guild_id":"1","updated_channels":[{"id":"2","last_message_id":"3"}],"removed_voice_states":["4"]}}"#,
        ) else {
            panic!()
        };
        assert_eq!(
            (u.updated_channels[0].last_message_id, u.removed_voice_states),
            (Some(Snowflake(3)), vec![Snowflake(4)])
        );
        let Event::AutocompleteResponse(s) = parse(
            r#"{"op":0,"t":"APPLICATION_COMMAND_AUTOCOMPLETE_RESPONSE","d":{"nonce":12,"choices":[{"name":"One","value":1}]}}"#,
        ) else {
            panic!()
        };
        assert_eq!((s.nonce.as_deref(), &s.choices[0].value), (Some("12"), &Value::from(1)));
    }

    #[test]
    fn settings_change_by_parts() {
        let Event::UserSettingsUpdate(patch) =
            parse(r#"{"op":0,"t":"USER_SETTINGS_UPDATE","d":{"custom_status":null,"theme":"dark"}}"#)
        else {
            panic!()
        };
        let mut settings = UserSettings {
            status: Some(Status::Idle),
            custom_status: Some(CustomStatus::default()),
            ..Default::default()
        };
        patch.apply(&mut settings);
        assert_eq!((settings.status, settings.custom_status), (Some(Status::Idle), None));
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
