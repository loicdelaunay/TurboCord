use super::{window::*, *};
use crate::{Change, DeleteDecision, Notice, clock::to_iso, composer::query_at, config::RailEntry};
use serde_json::{Value, json};
use turbocord_audio::Ring;
use turbocord_client::{Endpoints, Page};
use turbocord_model::{Event, Message, MessageFlags, MessagePatch, NotificationLevel, Status, gateway::Ready};

mod arrival;
mod live;
mod random;

const ONE: InstanceId = InstanceId(1);
const ME: u64 = 100;
const GUILD: u64 = 10;
const GENERAL: u64 = 11;
const SECRET: u64 = 12;
const CATEGORY: u64 = 13;
const LOUNGE: u64 = 14;
const NESTED: u64 = 15;
const MOD: u64 = 20;
const FRIEND: u64 = 200;
const DM: u64 = 300;
/// Every message is after our arrival in the guild.
const START: u64 = 1_700_000_000_000;

fn key(id: u64) -> Key {
    Key::new(ONE, Snowflake(id))
}

/// The n-th message.
fn nth(n: u64) -> Snowflake {
    Snowflake::from_timestamp_ms(START + n * 1000)
}

fn ready() -> Value {
    let view = Permissions::VIEW_CHANNEL.bits().to_string();
    let all = (Permissions::DEFAULT_EVERYONE | Permissions::ADD_REACTIONS).bits().to_string();
    json!({
        "v": 9,
        "session_id": "s",
        "user": { "id": ME.to_string(), "username": "loic" },
        "guilds": [
            {
                "id": GUILD.to_string(), "joined_at": to_iso(START), "member_count": 3,
                "properties": { "name": "Rust FR", "owner_id": "1", "default_message_notifications": 1 },
                "roles": [
                    { "id": GUILD.to_string(), "name": "@everyone", "permissions": all, "position": 0 },
                    { "id": MOD.to_string(), "name": "mod", "permissions": "0", "position": 5, "color": 255, "hoist": true },
                    { "id": "21", "name": "blue", "permissions": "0", "position": 2, "color": 7 },
                ],
                "channels": [
                    { "id": LOUNGE.to_string(), "type": 2, "name": "Lounge", "position": 0 },
                    { "id": NESTED.to_string(), "type": 0, "name": "nested", "parent_id": CATEGORY.to_string(), "position": 1 },
                    { "id": GENERAL.to_string(), "type": 0, "name": "general", "position": 1, "last_message_id": nth(3) },
                    { "id": CATEGORY.to_string(), "type": 4, "name": "Projects", "position": 0 },
                    { "id": SECRET.to_string(), "type": 0, "name": "secret", "position": 0, "last_message_id": nth(9),
                      "permission_overwrites": [{ "id": GUILD.to_string(), "type": 0, "allow": "0", "deny": view }] },
                ],
                "threads": [{ "id": "40", "type": 11, "name": "a thread", "parent_id": GENERAL.to_string(),
                    "last_message_id": nth(1), "thread_metadata": { "archived": false } }],
                "emojis": [{ "id": "50", "name": "party", "animated": false }],
            },
            { "id": "60", "unavailable": true },
        ],
        "merged_members": [[{ "user_id": ME.to_string(), "roles": ["21"], "nick": "Lolo" }], []],
        "users": [{ "id": FRIEND.to_string(), "username": "ana", "global_name": "Ana" }],
        "private_channels": [
            { "id": DM.to_string(), "type": 1, "recipient_ids": [FRIEND.to_string()], "last_message_id": nth(2) },
        ],
        "relationships": [{ "id": FRIEND.to_string(), "type": 1, "user_id": FRIEND.to_string() }],
        "read_state": { "entries": [
            { "id": GENERAL.to_string(), "last_message_id": nth(2), "mention_count": 1 },
            { "id": DM.to_string(), "last_message_id": nth(2), "mention_count": 0 },
            { "id": GUILD.to_string(), "last_message_id": "1", "mention_count": 9, "read_state_type": 1 },
        ]},
        "user_guild_settings": { "entries": [] },
    })
}

fn config(id: InstanceId, endpoints: Endpoints) -> InstanceConfig {
    let (name, username) = (String::new(), String::new());
    InstanceConfig { id, name, user_id: Snowflake(ME), username, connect: true, endpoints }
}

fn server() -> Endpoints {
    Endpoints { quirks: Default::default(), ..Endpoints::discord() }
}

struct World {
    state: State,
    fx: Fx,
}

impl World {
    fn new() -> Self {
        Self::with(server(), ready())
    }

    fn with(endpoints: Endpoints, ready: Value) -> Self {
        let mut state = State::default();
        state.instances.push(Instance::new(config(ONE, endpoints), Connection::Online));
        // The interface said that it shows the end of the conversation.
        state.view.set_at_bottom(PaneId(0), true);
        let mut world = Self { state, fx: Fx::default() };
        world.ready(ready);
        world
    }

    fn ready(&mut self, ready: Value) {
        let ready: Ready = serde_json::from_value(ready).unwrap();
        let official = self.state.instances[0].config.endpoints.quirks.official;
        let ready = Prepared::new(ready, official);
        self.fx = Fx::default();
        self.state.apply_ready(ONE, ready, &mut self.fx);
    }

    fn event(&mut self, event: Event) {
        self.fx = Fx::default();
        self.state.apply(ONE, event, &mut self.fx);
    }

    fn receive(&mut self, name: &str, data: Value) {
        let raw = serde_json::value::to_raw_value(&data).unwrap();
        self.event(Event::parse(name, Some(&raw)).unwrap());
    }

    /// Opens a channel and loads `messages`, as the server would send them.
    fn open(&mut self, channel: u64, messages: Vec<Value>) {
        self.state.saved.tabs.navigate(Location::Channel(key(channel)));
        assert!(self.state.open_window(key(channel)));
        self.answer(channel, Page::Latest, messages);
    }

    fn answer(&mut self, channel: u64, page: Page, messages: Vec<Value>) -> Vec<Snowflake> {
        let epoch = self.begin(channel, page);
        self.answered(channel, epoch, page, messages)
    }

    /// Asks for a page, whose answer may come after other things.
    fn begin(&mut self, channel: u64, page: Page) -> u32 {
        let window = self.state.instance_mut(ONE).unwrap().window_mut(Snowflake(channel)).unwrap();
        window.begin(page).expect("nothing to load")
    }

    fn answered(&mut self, channel: u64, epoch: u32, page: Page, messages: Vec<Value>) -> Vec<Snowflake> {
        let messages = messages.into_iter().map(|m| serde_json::from_value(m).unwrap()).collect();
        self.fx = Fx::default();
        self.state.history_received(key(channel), epoch, page, Ok(History::Page(messages)), &mut self.fx)
    }

    fn window(&self, channel: u64) -> &Window {
        self.state.messages(key(channel)).unwrap()
    }

    fn ids(&self, channel: u64) -> Vec<Snowflake> {
        self.window(channel).iter().map(|i| i.message.id).collect()
    }

    fn badge(&self) -> (bool, u32) {
        let badge = self.state.badge(ONE, Some(Snowflake(GUILD)));
        (badge.unread, badge.mentions)
    }

    fn notified(&self) -> Option<&Notification> {
        self.fx.notices.iter().find_map(|n| if let Notice::Notify(n) = n { Some(n) } else { None })
    }

    fn settings(&mut self, settings: Value) {
        self.receive("USER_GUILD_SETTINGS_UPDATE", settings);
    }
}

fn message(n: u64, channel: u64, author: u64, extra: Value) -> Value {
    let mut message = json!({
        "id": nth(n), "channel_id": channel.to_string(), "content": format!("message {n}"),
        "author": { "id": author.to_string(), "username": format!("user{author}") },
    });
    if channel != DM {
        message["guild_id"] = GUILD.to_string().into();
    }
    message.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    message
}

fn plain(n: u64) -> Value {
    message(n, GENERAL, FRIEND, json!({}))
}

fn calling(n: u64, channel: u64) -> Value {
    message(n, channel, FRIEND, json!({ "mentions": [{ "id": ME.to_string(), "username": "loic" }] }))
}

#[test]
fn ready_is_sorted_out() {
    let world = World::new();
    let instance = world.state.instance(ONE).unwrap();
    assert_eq!(instance.guilds.len(), 2);
    assert!(instance.guilds[&Snowflake(60)].info.unavailable);
    assert_eq!(world.state.channel_name(key(DM)), "Ana");
    let me = instance.me.clone();
    assert_eq!(world.state.display_name(key(GENERAL), &me), "Lolo");
    assert_eq!(world.state.display_name(key(DM), &me), "loic");
    assert_eq!(world.state.name_color(key(GENERAL), me.id), Some(7));
    assert_eq!(world.state.guild_of(key(40)), Some(key(GUILD)));
    assert_eq!(
        instance.guilds[&Snowflake(GUILD)].info.default_message_notifications,
        Some(NotificationLevel::Mentions)
    );
    // The entry that is not about a channel is left out.
    assert_eq!(world.badge(), (true, 1));
    assert!(world.fx.work.contains(&Work::Sync));
}

#[test]
fn supplement_gives_presences_to_people_we_know() {
    let mut world = World::new();
    world.receive(
        "READY_SUPPLEMENTAL",
        json!({
            "merged_presences": {
                "friends": [{ "user_id": FRIEND.to_string(), "status": "dnd" }],
                "guilds": [[{ "user_id": "777", "status": "online" }], []],
            },
            "merged_members": [[{ "user_id": FRIEND.to_string(), "nick": "Nana", "roles": [] }], []],
            "lazy_private_channels": [{ "id": "301", "type": 3, "name": "group", "recipient_ids": [FRIEND.to_string()] }],
        }),
    );
    let instance = world.state.instance(ONE).unwrap();
    assert_eq!(instance.presences.len(), 1);
    let ana = instance.users[&Snowflake(FRIEND)].clone();
    assert_eq!(world.state.display_name(key(GENERAL), &ana), "Nana");
    assert_eq!(world.state.friends(FriendList::Online, None).len(), 1);
    assert_eq!(world.state.conversations(None).len(), 2);
    assert_eq!(world.state.channel_name(key(301)), "group");
}

/// Discord leaves them out of `READY`, where our server has them.
#[test]
fn supplement_says_who_is_in_voice() {
    let mut world = World::new();
    let voice = |user: u64, channel: Option<u64>| json!({ "user_id": user.to_string(), "channel_id": channel.map(|c| c.to_string()) });
    let arrived = json!({ "guild_id": GUILD.to_string(), "channel_id": null, "user_id": "900" });
    world.receive(
        "READY_SUPPLEMENTAL",
        json!({
            "guilds": [
                { "id": GUILD.to_string(), "voice_states": [voice(FRIEND, Some(LOUNGE)), voice(900, Some(LOUNGE)), voice(901, None)], "embedded_activities": [] },
                { "id": "424242", "voice_states": [voice(5, Some(6))] },
                { "id": "424243" },
            ],
            "merged_members": [],
            "merged_presences": { "guilds": [], "friends": [] },
        }),
    );
    let there = |world: &World| {
        let mut there: Vec<_> = world.state.voice_states(key(LOUNGE)).iter().map(|v| v.user_id.0).collect();
        there.sort_unstable();
        there
    };
    assert_eq!(there(&world), [FRIEND.min(900), FRIEND.max(900)]);
    assert!(world.fx.changes.contains(&Change::Channels(key(GUILD))) && world.fx.work.contains(&Work::Sync));
    assert!(world.fx.changes.contains(&Change::Voice));
    let places = world.state.talking_in(key(GUILD));
    assert_eq!((places.len(), places[0].0, places[0].1.len()), (1, key(LOUNGE), 2));
    assert!(!world.state.is_talking_in(key(GUILD)));
    // Nobody named the second one yet.
    assert_eq!(world.state.strangers_in_voice(key(GUILD)), Some(vec![Snowflake(900)]));
    world.receive("VOICE_STATE_UPDATE", arrived);
    assert_eq!(there(&world), [FRIEND]);
    assert_eq!(world.state.strangers_in_voice(key(GUILD)), None);
}

#[test]
fn who_joins_a_call_is_known_by_name() {
    let mut world = World::new();
    world.state.view.visible = true;
    world.open(DM, Vec::new());
    let state = |user: u64, mute: bool| {
        json!({
            "guild_id": GUILD.to_string(), "channel_id": LOUNGE.to_string(), "user_id": user.to_string(),
            "session_id": "x", "mute": mute,
            "member": { "user": { "id": user.to_string(), "username": "new" }, "nick": "Newcomer", "roles": [] },
        })
    };
    // Never seen before: nothing else would name them.
    world.receive("VOICE_STATE_UPDATE", state(900, false));
    let user = world.state.user(key(900)).cloned().unwrap();
    assert_eq!(world.state.display_name(key(GUILD), &user), "Newcomer");
    assert!(world.state.guild(key(GUILD)).unwrap().voice[&Snowflake(900)].member.is_none(), "kept once");
    // Their guild is not on screen: only the rail says that somebody talks there.
    assert_eq!(world.fx.changes.iter().collect::<Vec<_>>(), [&Change::Voice]);
    world.fx.changes.clear();
    world.receive("VOICE_STATE_UPDATE", state(900, true));
    assert!(world.fx.changes.is_empty(), "nobody came nor left");
    // Silenced by a moderator, we have to know it wherever we look.
    world.receive("VOICE_STATE_UPDATE", state(ME, true));
    assert!(world.fx.changes.contains(&Change::Call));
}

#[test]
fn a_voice_channel_that_not_everybody_can_join_has_a_lock() {
    let mut world = World::new();
    let mut locked = |allow: Permissions, deny: Permissions| {
        world.receive(
            "CHANNEL_UPDATE",
            json!({
                "id": LOUNGE.to_string(), "guild_id": GUILD.to_string(), "type": 2, "name": "Lounge",
                "permission_overwrites": [{ "id": GUILD.to_string(), "type": 0, "allow": allow, "deny": deny }],
            }),
        );
        let rows = world.state.channel_rows(key(GUILD), false);
        rows.iter().find(|r| r.key == key(LOUNGE)).unwrap().private
    };
    assert!(!locked(Permissions::CONNECT, Permissions::empty()));
    assert!(locked(Permissions::empty(), Permissions::CONNECT));
}

#[test]
fn the_channel_tree_follows_permissions_and_order() {
    let mut world = World::new();
    let names = |world: &World| {
        let rows = world.state.channel_rows(key(GUILD), false);
        rows.iter().map(|r| world.state.channel_name(r.key)).collect::<Vec<_>>()
    };
    // The thread has no read state: we do not follow it on this kind of server.
    assert_eq!(names(&world), ["general", "Lounge", "Projects", "nested"]);
    // Becoming a moderator does not open the channel by itself.
    let role =
        json!({ "id": MOD.to_string(), "name": "mod", "permissions": Permissions::ADMINISTRATOR, "position": 5 });
    world.receive("GUILD_ROLE_UPDATE", json!({ "guild_id": GUILD.to_string(), "role": role }));
    assert!(!names(&world).contains(&"secret".into()));
    world.receive(
        "GUILD_MEMBER_UPDATE",
        json!({ "guild_id": GUILD.to_string(), "user": { "id": ME.to_string() }, "roles": [MOD.to_string()] }),
    );
    assert_eq!(names(&world)[0], "secret");
    assert!(world.state.channel_rows(key(GUILD), false)[0].private);
    assert!(world.state.permissions(key(SECRET)).contains(Permissions::BAN_MEMBERS));

    // A closed category only shows what calls us.
    world.state.saved.collapsed.insert(key(CATEGORY));
    assert!(!names(&world).contains(&"nested".into()));
    world.receive("MESSAGE_CREATE", calling(20, NESTED));
    assert!(names(&world).contains(&"nested".into()));
    world.receive("CHANNEL_DELETE", json!({ "id": NESTED.to_string(), "type": 0, "guild_id": GUILD.to_string() }));
    world.receive(
        "GUILD_MEMBER_UPDATE",
        json!({ "guild_id": GUILD.to_string(), "user": { "id": ME.to_string() }, "roles": [] }),
    );
    assert_eq!(names(&world), ["general", "Lounge"], "an empty category disappears");
}

#[test]
fn threads_use_the_permissions_of_their_channel() {
    let mut world = World::new();
    assert!(world.state.permissions(key(40)).contains(Permissions::SEND_MESSAGES));
    let deny = Permissions::SEND_MESSAGES_IN_THREADS.bits().to_string();
    let overwrites = json!([{ "id": GUILD.to_string(), "type": 0, "allow": "0", "deny": deny }]);
    world.receive(
        "CHANNEL_UPDATE",
        json!({ "id": GENERAL.to_string(), "guild_id": GUILD.to_string(), "type": 0, "name": "general", "permission_overwrites": overwrites }),
    );
    assert!(!world.state.permissions(key(40)).contains(Permissions::SEND_MESSAGES));
    assert!(world.state.permissions(key(GENERAL)).contains(Permissions::SEND_MESSAGES));
    // The event did not repeat the last message.
    assert_eq!(world.state.channel(key(GENERAL)).unwrap().last_message_id, Some(nth(3)));
    // During a timeout one can only read.
    world.receive(
        "GUILD_MEMBER_UPDATE",
        json!({ "guild_id": GUILD.to_string(), "user": { "id": ME.to_string() }, "roles": [],
            "communication_disabled_until": to_iso(crate::clock::now_ms() + 60_000) }),
    );
    let left = world.state.permissions(key(GENERAL));
    assert_eq!(left, Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY);
}

#[test]
fn unread_and_mentions_follow_discord() {
    let mut world = World::new();
    world
        .receive("MESSAGE_ACK", json!({ "channel_id": GENERAL.to_string(), "message_id": nth(3), "mention_count": 0 }));
    assert_eq!(world.badge(), (false, 0));
    assert!(world.fx.changes.contains(&Change::Unread(key(GUILD))));

    // Unread, but the guild only notifies of mentions.
    world.receive("MESSAGE_CREATE", plain(4));
    assert_eq!((world.badge(), world.notified()), ((true, 0), None));
    // Again: the badge does not change, so nothing wakes up.
    world.receive("MESSAGE_CREATE", plain(5));
    assert_eq!(world.fx.changes.len(), 0);

    world.receive("MESSAGE_CREATE", calling(6, GENERAL));
    assert_eq!(world.badge(), (true, 1));
    let notification = world.notified().unwrap();
    assert_eq!((notification.kind, notification.author.as_str()), (NotificationKind::Mention, "user200"));
    assert_eq!(notification.guild_name.as_deref(), Some("Rust FR"));
    assert_eq!(notification.channel_name.as_deref(), Some("general"));

    world.receive("MESSAGE_CREATE", message(7, GENERAL, FRIEND, json!({ "mention_everyone": true })));
    world.receive("MESSAGE_CREATE", message(8, GENERAL, FRIEND, json!({ "mention_roles": ["21"] })));
    world.receive("MESSAGE_CREATE", message(9, GENERAL, FRIEND, json!({ "mention_roles": [MOD.to_string()] })));
    assert_eq!(world.badge(), (true, 3), "one of the roles is not ours");
    world.settings(json!({ "guild_id": GUILD.to_string(), "suppress_everyone": true, "suppress_roles": true }));
    world.receive("MESSAGE_CREATE", message(10, GENERAL, FRIEND, json!({ "mention_everyone": true })));
    world.receive("MESSAGE_CREATE", message(11, GENERAL, FRIEND, json!({ "mention_roles": ["21"] })));
    assert_eq!(world.badge(), (true, 3));

    // Our own message reads the channel.
    world.receive("MESSAGE_CREATE", message(12, GENERAL, ME, json!({})));
    assert_eq!((world.badge(), world.notified()), ((false, 0), None));
    assert!(world.fx.work.is_empty(), "the server knows");

    // Someone blocked does not exist.
    world.receive("RELATIONSHIP_ADD", json!({ "id": "201", "type": 2, "user": { "id": "201", "username": "troll" } }));
    let troll = json!({ "mentions": [{ "id": ME.to_string() }] });
    world.receive("MESSAGE_CREATE", message(13, GENERAL, 201, troll));
    assert_eq!((world.badge().1, world.notified()), (0, None));
}

#[test]
fn muting_hides_unread_but_not_mentions() {
    let mut world = World::new();
    world.receive("MESSAGE_ACK", json!({ "channel_id": GENERAL.to_string(), "message_id": nth(3) }));
    // The category is muted, so its channel is.
    let overrides = json!([{ "channel_id": CATEGORY.to_string(), "muted": true, "message_notifications": 3 }]);
    let settings = json!({ "guild_id": GUILD.to_string(), "message_notifications": 0, "channel_overrides": overrides });
    world.settings(settings);
    world.receive("MESSAGE_CREATE", message(4, NESTED, FRIEND, json!({})));
    assert_eq!((world.badge(), world.notified()), ((false, 0), None));
    let instance = world.state.instance(ONE).unwrap();
    assert!(instance.channel_settings(Snowflake(NESTED)).muted && instance.is_unread(Snowflake(NESTED)));
    // What applies to the channel comes from elsewhere.
    assert_eq!(instance.own_level(Snowflake(NESTED)), turbocord_model::NotificationLevel::Inherit);
    assert_eq!(instance.guild_level(Snowflake(GUILD)), turbocord_model::NotificationLevel::All);
    assert!(!instance.is_own_muted(Snowflake(NESTED)) && instance.is_own_muted(Snowflake(CATEGORY)));
    assert!(!instance.is_guild_muted(Snowflake(GUILD)));
    world.receive("MESSAGE_CREATE", calling(5, NESTED));
    assert_eq!(world.badge(), (false, 1));
    assert!(world.notified().is_some());
    // Not muted, and this guild notifies of everything.
    world.receive("MESSAGE_CREATE", plain(6));
    assert_eq!(world.notified().unwrap().kind, NotificationKind::Message);
    world.receive("MESSAGE_CREATE", message(7, GENERAL, FRIEND, json!({ "flags": 4096 })));
    assert_eq!(world.notified(), None, "sent without notification");
    world.settings(json!({ "guild_id": GUILD.to_string(), "muted": true, "message_notifications": 0 }));
    assert_eq!(world.badge(), (false, 1));
    world.receive("MESSAGE_CREATE", plain(8));
    assert_eq!(world.notified(), None);
}

#[test]
fn private_messages_count_one_by_one() {
    let mut world = World::new();
    let private = |n| message(n, DM, FRIEND, json!({}));
    world.receive("MESSAGE_CREATE", private(5));
    world.receive("MESSAGE_CREATE", private(6));
    assert_eq!(world.state.badge(ONE, None), Badge { unread: true, mentions: 2 });
    let notification = world.notified().unwrap();
    assert_eq!((notification.kind, &notification.channel_name), (NotificationKind::PrivateMessage, &None));
    world.settings(json!({ "channel_overrides": [{ "channel_id": DM.to_string(), "muted": true }] }));
    world.receive("MESSAGE_CREATE", private(7));
    assert_eq!(world.state.instance(ONE).unwrap().mentions(Snowflake(DM)), 2);
    assert_eq!(world.notified(), None);
    // A conversation that was closed.
    world.receive("MESSAGE_CREATE", json!({ "id": nth(8), "channel_id": "999", "author": { "id": "200" } }));
    assert_eq!(world.fx.work, [Work::FetchChannel(key(999))]);
    // A new friend request adds to the same badge.
    let someone = json!({ "id": "210", "type": 3, "user": { "id": "210", "username": "bob" } });
    world.receive("RELATIONSHIP_ADD", someone);
    assert_eq!(world.notified().unwrap().kind, NotificationKind::FriendRequest);
    assert_eq!(world.state.badge(ONE, None).mentions, 3);
}

#[test]
fn an_attended_channel_is_read_as_it_goes() {
    let mut world = World::new();
    world.open(GENERAL, vec![plain(3), plain(2)]);
    assert_eq!(world.window(GENERAL).divider, Some(nth(2)));
    world.receive("MESSAGE_CREATE", calling(4, GENERAL));
    assert_eq!((world.badge(), world.notified()), ((false, 0), None));
    assert_eq!(world.fx.work, [Work::Ack(key(GENERAL), nth(4))]);
    // Reading something older.
    world.state.view.at_bottom.clear();
    world.receive("MESSAGE_CREATE", calling(5, GENERAL));
    assert_eq!((world.badge(), world.notified().is_some()), ((true, 1), true));
    // The window is behind others.
    world.state.view = View { focused: false, ..View::default() };
    world.receive("MESSAGE_CREATE", calling(6, GENERAL));
    assert_eq!(world.badge(), (true, 2));
    let mut fx = Fx::default();
    assert_eq!(world.state.read(key(GENERAL), &mut fx), Some(nth(6)));
    assert_eq!(world.badge(), (false, 0));
    assert_eq!(world.state.read(key(GENERAL), &mut fx), None);
    assert_eq!(world.state.mentions_since(key(GENERAL), nth(5)), 2);
}

#[test]
fn what_any_pane_shows_is_read_and_told() {
    let mut world = World::new();
    world.open(DM, vec![]);
    let left = world.state.tabs().active_pane().id;
    world.state.saved.tabs.open_split(left, crate::Side::Right, Location::Channel(key(GENERAL))).unwrap();
    let right = world.state.tabs().active_pane().id;
    assert!(world.state.open_window(key(GENERAL)));
    world.answer(GENERAL, Page::Latest, vec![plain(3), plain(2)]);
    world.state.saved.tabs.focus(left);
    // Nobody said yet that its end is on screen.
    world.receive("MESSAGE_CREATE", calling(4, GENERAL));
    assert!(world.notified().is_some() && world.badge().0);
    assert!(world.fx.changes.contains(&Change::Messages(key(GENERAL))));
    world.state.view.set_at_bottom(right, true);
    assert!(world.state.read(key(GENERAL), &mut Fx::default()).is_some());
    world.receive("MESSAGE_CREATE", calling(5, GENERAL));
    assert_eq!((world.badge(), world.notified()), ((false, 0), None));
    assert_eq!(world.fx.work, [Work::Ack(key(GENERAL), nth(5))]);
    // The list of the conversations follows, although the guild is on screen too.
    world.receive("MESSAGE_CREATE", message(6, DM, FRIEND, json!({})));
    assert!(world.fx.changes.contains(&Change::PrivateChannels));
    assert_eq!(world.notified(), None);
    // Only the active pane has room.
    world.state.view.alone = true;
    world.receive("MESSAGE_CREATE", calling(7, GENERAL));
    assert!(world.notified().is_some());
    assert!(!world.fx.changes.contains(&Change::Messages(key(GENERAL))));
    world.state.view.alone = false;
    // The same conversation twice: read at its end in one of them, it is read.
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    world.state.view.set_at_bottom(left, false);
    world.receive("MESSAGE_CREATE", calling(8, GENERAL));
    assert_eq!(world.badge(), (false, 0));
    // Marked unread, it stays so in both.
    world.state.unread_from(key(GENERAL), nth(7), Some(1), &mut Fx::default());
    assert!(!world.state.is_attended(key(GENERAL)));
}

#[test]
fn a_window_never_has_a_hole() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    assert!(world.window(GENERAL).has_older && !world.window(GENERAL).has_newer);
    world.answer(GENERAL, Page::Before(nth(100)), page(50..100));
    assert_eq!(world.ids(GENERAL), ids(50..150));
    world.receive("MESSAGE_CREATE", plain(150));
    assert_eq!(world.ids(GENERAL), ids(50..151));

    // The connection was lost, and more than one page was written.
    world.ready(ready());
    assert!(world.state.open_window(key(GENERAL)));
    assert_eq!(world.answer(GENERAL, Page::Latest, page(300..350)), []);
    assert_eq!(world.ids(GENERAL), ids(300..350), "what precedes the hole is gone");
    assert!(world.window(GENERAL).has_older);

    // Lost again, but this time the page joins. One message was deleted meanwhile.
    world.ready(ready());
    assert!(world.state.open_window(key(GENERAL)));
    let mut some = page(310..360);
    some.retain(|m| m["id"] != json!(nth(320)));
    some.push(plain(309));
    assert_eq!(world.answer(GENERAL, Page::Latest, some), [nth(320)]);
    assert_eq!(world.ids(GENERAL), ids(300..360));

    // Jumping leaves the present: new messages wait until we are back.
    world.answer(GENERAL, Page::Around(nth(20)), page(0..50));
    assert!(!world.window(GENERAL).has_older && world.window(GENERAL).has_newer);
    assert_eq!(world.window(GENERAL).target, Some(nth(20)));
    world.receive("MESSAGE_CREATE", plain(400));
    assert_eq!(world.ids(GENERAL), ids(0..50));
    world.answer(GENERAL, Page::After(nth(49)), page(50..60));
    assert!(world.window(GENERAL).is_live());
}

/// Messages in a row, as the server lists them.
fn page(range: std::ops::Range<u64>) -> Vec<Value> {
    range.rev().map(plain).collect()
}

fn ids(range: std::ops::Range<u64>) -> Vec<Snowflake> {
    range.map(nth).collect()
}

/// The guild only says where a channel is at, as when nobody looks at it.
fn moved(world: &mut World, to: u64) {
    let update = json!([{ "id": GENERAL.to_string(), "last_message_id": nth(to) }]);
    world.receive("CHANNEL_UNREAD_UPDATE", json!({ "guild_id": GUILD.to_string(), "channel_unread_updates": update }));
}

#[test]
fn a_message_received_before_the_reload_hides_no_hole() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    world.ready(ready());
    // 150 to 349 were missed. This one says nothing of them.
    world.receive("MESSAGE_CREATE", plain(350));
    assert!(world.state.open_window(key(GENERAL)));
    world.answer(GENERAL, Page::Latest, page(301..351));
    assert_eq!(world.ids(GENERAL), ids(301..351));
    assert!(world.window(GENERAL).has_older && world.window(GENERAL).is_live());
    assert!(!world.state.open_window(key(GENERAL)), "loaded once");

    // The same while the answer is on its way.
    world.ready(ready());
    assert!(world.state.open_window(key(GENERAL)));
    let epoch = world.begin(GENERAL, Page::Latest);
    world.receive("MESSAGE_CREATE", plain(500));
    world.answered(GENERAL, epoch, Page::Latest, page(450..500));
    assert_eq!(world.ids(GENERAL), ids(450..501));

    // And when the page joins, nothing is dropped.
    world.ready(ready());
    world.receive("MESSAGE_CREATE", plain(510));
    assert!(world.state.open_window(key(GENERAL)));
    world.answer(GENERAL, Page::Latest, page(461..511));
    assert_eq!(world.ids(GENERAL), ids(450..511));
}

#[test]
fn nothing_was_in_place_in_an_empty_window() {
    let mut world = World::new();
    world.open(GENERAL, vec![]);
    world.ready(ready());
    world.receive("MESSAGE_CREATE", plain(350));
    assert!(world.state.open_window(key(GENERAL)));
    world.answer(GENERAL, Page::Latest, page(301..351));
    assert_eq!(world.ids(GENERAL), ids(301..351));
    assert!(world.window(GENERAL).has_older);
}

#[test]
fn an_answer_older_than_the_new_session_is_not_the_last_word() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    let epoch = world.begin(GENERAL, Page::Latest);
    // Answered, then the connection is replaced before we read it: 150 to 159 were
    // written in between.
    world.ready(ready());
    world.receive("MESSAGE_CREATE", plain(160));
    world.answered(GENERAL, epoch, Page::Latest, page(100..150));
    assert!(world.state.open_window(key(GENERAL)), "150 to 159 are missing");
    world.answer(GENERAL, Page::Latest, page(111..161));
    assert_eq!(world.ids(GENERAL), ids(100..161));
    assert!(!world.state.open_window(key(GENERAL)));
}

#[test]
fn a_channel_that_moved_on_unseen_is_loaded_again() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    world.state.saved.tabs.navigate(Location::Friends);
    moved(&mut world, 349);
    // Back in the guild by another channel: messages come again.
    world.receive("MESSAGE_CREATE", plain(350));
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    assert!(world.state.open_window(key(GENERAL)), "149 is followed by 350");
    world.answer(GENERAL, Page::Latest, page(301..351));
    assert_eq!(world.ids(GENERAL), ids(301..351));

    // On screen too, and whatever is announced during the load.
    moved(&mut world, 355);
    world.receive("MESSAGE_CREATE", plain(356));
    assert!(world.fx.work.contains(&Work::Sync));
    assert!(world.state.open_window(key(GENERAL)));
    let epoch = world.begin(GENERAL, Page::Latest);
    moved(&mut world, 360);
    world.state.open_window(key(GENERAL));
    world.answered(GENERAL, epoch, Page::Latest, page(307..357));
    assert!(world.state.open_window(key(GENERAL)), "357 to 360 are missing");
    world.answer(GENERAL, Page::Latest, page(311..361));
    assert_eq!(world.ids(GENERAL), ids(301..361));
}

#[test]
fn what_is_only_visible_here_hides_nothing_missing() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    // Dated by this computer, whose clock is ahead.
    let mut local = plain(900);
    local["flags"] = json!(MessageFlags::EPHEMERAL.bits());
    world.receive("MESSAGE_CREATE", local);
    moved(&mut world, 349);
    assert!(world.state.open_window(key(GENERAL)));
    world.answer(GENERAL, Page::Latest, page(300..350));
    assert_eq!(world.ids(GENERAL), ids(300..350).into_iter().chain([nth(900)]).collect::<Vec<_>>());
}

#[test]
fn deleting_the_last_message_does_not_look_like_missing_one() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    world.receive("MESSAGE_CREATE", plain(150));
    world.receive("MESSAGE_DELETE", json!({ "id": nth(150), "channel_id": GENERAL.to_string() }));
    assert!(!world.state.open_window(key(GENERAL)));
    world.receive("MESSAGE_CREATE", plain(151));
    assert!(!world.state.open_window(key(GENERAL)));
}

#[test]
fn a_failed_return_to_the_present_leaves_no_hole() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    world.answer(GENERAL, Page::Around(nth(20)), page(0..50));
    let epoch = world.begin(GENERAL, Page::Latest);
    world.receive("MESSAGE_CREATE", plain(150));
    let failure = Err(LoadFailure::Network);
    world.state.history_received(key(GENERAL), epoch, Page::Latest, failure, &mut world.fx);
    assert_eq!(world.ids(GENERAL), ids(0..50), "150 does not follow 49");
    assert!(world.window(GENERAL).has_newer);
}

#[test]
fn scrolling_far_away_from_a_hole_removes_it() {
    let mut world = World::new();
    world.open(GENERAL, page(1000..1050));
    for start in [950, 900, 850, 800, 750] {
        world.answer(GENERAL, Page::Before(nth(start + 50)), page(start..start + 50));
    }
    world.ready(ready());
    for n in 1200..1210 {
        world.receive("MESSAGE_CREATE", plain(n));
    }
    // The reload did not come yet, and the reader goes up.
    world.answer(GENERAL, Page::Before(nth(760)), page(755..760));
    assert_eq!(world.ids(GENERAL), ids(755..1050), "1200 does not follow 1049");
    assert!(world.window(GENERAL).has_newer);
}

#[test]
fn a_late_event_does_not_come_before_the_window() {
    let mut world = World::new();
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    world.state.open_window(key(GENERAL));
    // The gateway is still telling what the answer is far ahead of.
    world.answer(GENERAL, Page::Latest, page(300..350));
    world.receive("MESSAGE_CREATE", plain(100));
    world.receive("MESSAGE_CREATE", plain(349));
    world.receive("MESSAGE_CREATE", plain(350));
    assert_eq!(world.ids(GENERAL), ids(300..351));
}

/// Loads as many messages as a window holds, up to 1049, then reads the first ones.
fn full(world: &mut World) {
    world.open(GENERAL, page(1000..1050));
    for start in [950, 900, 850, 800, 750] {
        world.answer(GENERAL, Page::Before(nth(start + 50)), page(start..start + 50));
    }
    world.state.view.set_at_bottom(PaneId(0), false);
}

#[test]
fn what_does_not_fit_during_a_load_is_not_forgotten() {
    let mut world = World::new();
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    world.state.view.set_at_bottom(PaneId(0), false);
    assert!(world.state.open_window(key(GENERAL)));
    let epoch = world.begin(GENERAL, Page::Latest);
    // Answered here, then many messages come before we read it.
    for n in 100..405 {
        world.receive("MESSAGE_CREATE", plain(n));
    }
    world.answered(GENERAL, epoch, Page::Latest, page(50..100));
    if world.state.open_window(key(GENERAL)) {
        world.answer(GENERAL, Page::Latest, page(355..405));
    }
    let first = 405 - world.window(GENERAL).len() as u64;
    assert_eq!(world.ids(GENERAL), ids(first..405));
}

#[test]
fn ours_received_first_does_not_hide_the_one_before() {
    let mut world = World::new();
    full(&mut world);
    let window = world.state.instance_mut(ONE).unwrap().window_mut(Snowflake(GENERAL)).unwrap();
    window.remove(nth(750));
    world.receive("MESSAGE_CREATE", message(1051, GENERAL, ME, json!({})));
    world.receive("MESSAGE_CREATE", plain(1050));
    assert_eq!(world.ids(GENERAL), ids(751..1050), "1051 does not follow 1049");
    assert!(world.window(GENERAL).has_newer);
}

#[test]
fn trying_again_starts_from_where_the_window_is_now() {
    let mut world = World::new();
    full(&mut world);
    let epoch = world.begin(GENERAL, Page::Before(nth(750)));
    let failure = Err(LoadFailure::Network);
    world.state.history_received(key(GENERAL), epoch, Page::Before(nth(750)), failure, &mut world.fx);
    // Back at the end, where a message pushes the first one out.
    world.state.view.set_at_bottom(PaneId(0), true);
    world.receive("MESSAGE_CREATE", plain(1050));
    let page = world.window(GENERAL).to_retry();
    assert_eq!(page, Page::Before(nth(751)));
    let window = world.state.instance_mut(ONE).unwrap().window_mut(Snowflake(GENERAL)).unwrap();
    assert!(window.begin(Page::Before(nth(750))).is_none(), "it would leave a hole");
    assert!(window.begin(page).is_some());
}

#[test]
fn a_message_forwarded_somewhere_says_nothing_of_the_ones_before() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    world.state.saved.tabs.navigate(Location::Friends);
    // 150 to 159 were written there, which this guild has not said yet.
    world.receive("MESSAGE_CREATE", message(160, GENERAL, ME, json!({})));
    moved(&mut world, 160);
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    assert!(world.state.open_window(key(GENERAL)));
    world.answer(GENERAL, Page::Latest, page(111..161));
    assert_eq!(world.ids(GENERAL), ids(100..161));
}

#[test]
fn a_message_sent_while_offline_hides_nothing_missing() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    world.state.instance_mut(ONE).unwrap().connection = Connection::Connecting;
    // 150 to 349 were written; ours still leaves, without the gateway.
    world.receive("MESSAGE_CREATE", message(350, GENERAL, ME, json!({})));
    world.ready(ready());
    assert!(world.state.open_window(key(GENERAL)));
    world.answer(GENERAL, Page::Latest, page(311..361));
    assert_eq!(world.ids(GENERAL), ids(311..361));
}

#[test]
fn a_channel_left_before_its_first_answer_may_move_on_too() {
    let mut world = World::new();
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    world.state.open_window(key(GENERAL));
    let epoch = world.begin(GENERAL, Page::Latest);
    world.state.saved.tabs.navigate(Location::Friends);
    moved(&mut world, 159);
    world.receive("MESSAGE_CREATE", plain(160));
    world.answered(GENERAL, epoch, Page::Latest, page(100..150));
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    assert!(world.state.open_window(key(GENERAL)), "150 to 159 are missing");
    world.answer(GENERAL, Page::Latest, page(111..161));
    assert_eq!(world.ids(GENERAL), ids(100..161));
}

#[test]
fn what_comes_during_a_load_of_an_empty_channel_stays() {
    let mut world = World::new();
    // The answer holds nothing, or only what is deleted when it comes.
    for answer in [vec![], vec![plain(1)]] {
        let mut world = World::new();
        world.open(GENERAL, answer.clone());
        world.ready(ready());
        assert!(world.state.open_window(key(GENERAL)));
        let epoch = world.begin(GENERAL, Page::Latest);
        world.receive("MESSAGE_DELETE", json!({ "id": nth(1), "channel_id": GENERAL.to_string() }));
        world.receive("MESSAGE_CREATE", plain(2));
        assert_eq!(world.answered(GENERAL, epoch, Page::Latest, answer), [], "2 was not deleted");
        assert_eq!(world.ids(GENERAL), [nth(2)]);
    }
    // What was there before and is no longer listed was.
    world.open(GENERAL, vec![plain(1)]);
    world.ready(ready());
    assert!(world.state.open_window(key(GENERAL)));
    assert_eq!(world.answer(GENERAL, Page::Latest, vec![]), [nth(1)]);
}

#[test]
fn ours_received_before_the_connection_is_lost_hides_nothing_missing() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    // The events of 150 to 152 never come.
    world.receive("MESSAGE_CREATE", message(153, GENERAL, ME, json!({})));
    world.ready(ready());
    assert!(world.state.open_window(key(GENERAL)));
    world.answer(GENERAL, Page::Latest, page(153..203));
    assert_eq!(world.ids(GENERAL), ids(153..203), "149 does not precede 153");
}

#[test]
fn whoever_writes_alone_keeps_the_place_too() {
    let mut world = World::new();
    let mine = |range: std::ops::Range<u64>| range.rev().map(|n| message(n, GENERAL, ME, json!({}))).collect();
    world.open(GENERAL, mine(100..150));
    world.answer(GENERAL, Page::Before(nth(100)), mine(50..100));
    world.receive("MESSAGE_CREATE", message(150, GENERAL, ME, json!({})));
    world.ready(ready());
    assert!(world.state.open_window(key(GENERAL)));
    world.answer(GENERAL, Page::Latest, mine(101..151));
    assert_eq!(world.ids(GENERAL), ids(50..151));
}

#[test]
fn a_deletion_during_a_jump_does_not_look_like_the_end() {
    let mut world = World::new();
    world.open(GENERAL, page(200..250));
    let epoch = world.begin(GENERAL, Page::Around(nth(100)));
    world.receive("MESSAGE_DELETE", json!({ "id": nth(110), "channel_id": GENERAL.to_string() }));
    world.receive("MESSAGE_CREATE", plain(250));
    world.answered(GENERAL, epoch, Page::Around(nth(100)), page(75..125));
    assert_eq!(world.ids(GENERAL), ids(75..125).into_iter().filter(|i| *i != nth(110)).collect::<Vec<_>>());
    assert!(world.window(GENERAL).has_newer);
}

#[test]
fn a_message_received_twice_does_not_cut_the_window() {
    let mut world = World::new();
    full(&mut world);
    let ours = message(1049, GENERAL, ME, json!({}));
    world.receive("MESSAGE_CREATE", ours);
    assert_eq!(world.ids(GENERAL), ids(750..1050));
    assert!(world.window(GENERAL).is_live());
}

#[test]
fn an_older_page_is_not_glued_to_a_window_that_moved() {
    let mut world = World::new();
    world.open(GENERAL, page(1000..1050));
    for start in [950, 900, 850, 800, 750] {
        world.answer(GENERAL, Page::Before(nth(start + 50)), page(start..start + 50));
    }
    let epoch = world.begin(GENERAL, Page::Before(nth(750)));
    world.receive("MESSAGE_CREATE", plain(1050));
    world.answered(GENERAL, epoch, Page::Before(nth(750)), page(700..750));
    assert_eq!(world.ids(GENERAL), ids(751..1051), "750 left meanwhile");
}

#[test]
fn a_new_session_does_not_move_who_reads_something_old() {
    let mut world = World::new();
    world.open(GENERAL, page(100..150));
    world.answer(GENERAL, Page::Around(nth(20)), page(0..50));
    world.state.view.at_bottom.clear();
    world.ready(ready());
    assert!(!world.state.open_window(key(GENERAL)));
    assert_eq!((world.ids(GENERAL), world.window(GENERAL).target), (ids(0..50), Some(nth(20))));
    // The rest comes by scrolling, up to what was written during the last page.
    let epoch = world.begin(GENERAL, Page::After(nth(49)));
    world.receive("MESSAGE_CREATE", plain(60));
    world.answered(GENERAL, epoch, Page::After(nth(49)), page(50..60));
    world.receive("MESSAGE_CREATE", plain(61));
    assert!(world.state.open_window(key(GENERAL)), "60 is missing");
    world.answer(GENERAL, Page::Latest, page(12..62));
    assert_eq!(world.ids(GENERAL), ids(0..62));
}

#[test]
fn without_the_right_to_read_history_nothing_was_deleted() {
    let mut world = World::new();
    world.open(GENERAL, vec![]);
    world.receive("MESSAGE_CREATE", plain(4));
    world.receive("MESSAGE_CREATE", plain(5));
    world.ready(ready());
    assert!(world.state.open_window(key(GENERAL)));
    let epoch = world.begin(GENERAL, Page::Latest);
    let hidden = Ok(History::Hidden);
    let missing = world.state.history_received(key(GENERAL), epoch, Page::Latest, hidden, &mut world.fx);
    assert_eq!((missing, world.ids(GENERAL)), (vec![], vec![nth(4), nth(5)]));
    assert!(!world.state.open_window(key(GENERAL)) && world.window(GENERAL).is_live());
}

#[test]
fn what_failed_is_what_is_tried_again() {
    let mut world = World::new();
    world.open(GENERAL, vec![plain(3), plain(2)]);
    world.ready(ready());
    assert!(world.state.open_window(key(GENERAL)));
    let epoch = world.begin(GENERAL, Page::Latest);
    let failure = Err(LoadFailure::Network);
    world.state.history_received(key(GENERAL), epoch, Page::Latest, failure, &mut world.fx);
    assert!(!world.state.open_window(key(GENERAL)), "not in a loop");
    let window = world.window(GENERAL);
    assert_eq!((window.failure, window.failed), (Some(LoadFailure::Network), Some(Page::Latest)));
    world.answer(GENERAL, Page::Latest, vec![plain(4), plain(3), plain(2)]);
    let window = world.window(GENERAL);
    assert_eq!((window.failure, window.failed, window.len()), (None, None, 3));
}

#[test]
fn a_page_over_the_conversation_hides_it() {
    let mut world = World::new();
    world.open(GENERAL, vec![plain(3)]);
    world.state.view.covered = true;
    world.receive("MESSAGE_CREATE", calling(4, GENERAL));
    assert!(world.notified().is_some());
    assert_eq!(world.badge(), (true, 2), "with the one of the read state");
    world.state.view.covered = false;
    assert!(world.state.is_attended(key(GENERAL)));
}

#[test]
fn leaving_our_own_thread_lasts() {
    let mut world = World::new();
    let thread = json!({ "id": "41", "type": 11, "name": "mine", "guild_id": GUILD.to_string(),
        "parent_id": GENERAL.to_string(), "owner_id": ME.to_string(), "thread_metadata": { "archived": false } });
    let follows = |world: &World| world.state.instances[0].follows(Snowflake(41));
    world.receive("THREAD_CREATE", thread.clone());
    assert!(follows(&world));
    let left = json!({ "id": "41", "guild_id": GUILD.to_string(), "member_count": 1,
        "added_members": [], "removed_member_ids": [ME.to_string()] });
    world.receive("THREAD_MEMBERS_UPDATE", left);
    for event in ["THREAD_UPDATE", "THREAD_CREATE"] {
        world.receive(event, thread.clone());
        assert!(!follows(&world), "followed again by {event}");
    }
}

#[test]
fn a_deleted_channel_on_screen_is_gone_at_once() {
    let thread = json!({ "id": "40", "guild_id": GUILD.to_string(), "parent_id": GENERAL.to_string(), "type": 11 });
    let channel = json!({ "id": GENERAL.to_string(), "guild_id": GUILD.to_string(), "type": 0 });
    let private = json!({ "id": DM.to_string(), "type": 1 });
    for (shown, event, data) in [
        (GENERAL, "CHANNEL_DELETE", channel.clone()),
        (40, "CHANNEL_DELETE", channel.clone()),
        (40, "THREAD_DELETE", thread),
        (DM, "CHANNEL_DELETE", private),
    ] {
        let mut world = World::new();
        world.open(shown, vec![]);
        world.receive(event, data);
        assert!(world.state.is_gone(key(shown)), "{shown} after {event}");
        assert!(world.fx.changes.contains(&Change::Tabs), "{shown} after {event}");
    }
    // Given back, such as with a role: it has to be loaded.
    let mut world = World::new();
    world.open(GENERAL, vec![]);
    world.receive("CHANNEL_DELETE", channel.clone());
    world.receive("CHANNEL_CREATE", channel);
    assert!(!world.state.is_gone(key(GENERAL)) && world.fx.work.contains(&Work::Sync));
}

#[test]
fn the_card_of_a_deleted_thread_goes_with_it() {
    let mut world = World::new();
    let mut start = plain(3);
    start["flags"] = json!(MessageFlags::HAS_THREAD.bits());
    start["thread"] = json!({ "id": nth(3), "type": 11, "name": "Build talk" });
    world.open(GENERAL, vec![start]);
    let thread = json!({ "id": nth(3), "guild_id": GUILD.to_string(), "parent_id": GENERAL.to_string(), "type": 11 });
    world.receive("THREAD_CREATE", thread.clone());
    world.receive("THREAD_DELETE", thread);
    let message = &world.window(GENERAL).get(nth(3)).unwrap().message;
    assert!(message.thread.is_none() && !message.flags.contains(MessageFlags::HAS_THREAD));
    assert!(world.fx.changes.contains(&Change::Messages(key(GENERAL))));
}

#[test]
fn slow_mode_spares_who_may_bypass_it() {
    let mut world = World::new();
    let slow = |allowed: Permissions| {
        json!({ "id": GENERAL.to_string(), "guild_id": GUILD.to_string(), "type": 0, "rate_limit_per_user": 30,
            "permission_overwrites": [{ "id": ME.to_string(), "type": 1, "allow": allowed.bits().to_string(), "deny": "0" }] })
    };
    world.receive("CHANNEL_UPDATE", slow(Permissions::empty()));
    assert!(world.state.slow_mode(key(GENERAL)).is_some());
    world.receive("CHANNEL_UPDATE", slow(Permissions::BYPASS_SLOWMODE));
    assert!(world.state.slow_mode(key(GENERAL)).is_none());
}

#[test]
fn a_window_is_bounded_and_does_not_move_under_the_reader() {
    let mut world = World::new();
    world.open(GENERAL, (1000..1050).rev().map(plain).collect());
    for start in [950, 900, 850, 800, 750] {
        world.answer(GENERAL, Page::Before(nth(start + 50)), (start..start + 50).rev().map(plain).collect());
    }
    assert_eq!(world.window(GENERAL).len(), MAX_MESSAGES);
    world.receive("MESSAGE_CREATE", plain(1050));
    assert_eq!(world.window(GENERAL).oldest(), Some(nth(751)), "following the conversation");
    world.state.view.at_bottom.clear();
    world.receive("MESSAGE_CREATE", plain(1051));
    assert_eq!(world.window(GENERAL).oldest(), Some(nth(751)), "reading older messages");
    assert!(world.window(GENERAL).has_newer);
    world.answer(GENERAL, Page::Before(nth(751)), (701..751).rev().map(plain).collect());
    assert_eq!((world.window(GENERAL).len(), world.window(GENERAL).oldest()), (MAX_MESSAGES, Some(nth(701))));
}

#[test]
fn deletions_during_a_load_are_not_undone() {
    let mut world = World::new();
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    world.state.open_window(key(GENERAL));
    let window = world.state.instance_mut(ONE).unwrap().window_mut(Snowflake(GENERAL)).unwrap();
    let epoch = window.begin(Page::Latest).unwrap();
    assert!(window.begin(Page::Latest).is_none(), "asked once");
    world.receive("MESSAGE_CREATE", plain(5));
    world.receive("MESSAGE_DELETE", json!({ "id": nth(4), "channel_id": GENERAL.to_string() }));
    let answer = [4, 3, 2].map(|n| serde_json::from_value(plain(n)).unwrap()).to_vec();
    world.state.history_received(key(GENERAL), epoch, Page::Latest, Ok(History::Page(answer)), &mut world.fx);
    assert_eq!(world.ids(GENERAL), [nth(2), nth(3), nth(5)]);
    let late = vec![serde_json::from_value(plain(1)).unwrap()];
    world.state.history_received(key(GENERAL), epoch - 1, Page::Latest, Ok(History::Page(late)), &mut world.fx);
    assert_eq!(world.ids(GENERAL).len(), 3, "an answer for a former window");
}

#[test]
fn deleted_messages_can_stay() {
    let mut world = World::new();
    world.open(GENERAL, vec![plain(3), plain(2), plain(1)]);
    let delete = |world: &mut World, n, decision| {
        world.state.delete_message(key(GENERAL), nth(n), decision, &mut Fx::default());
    };
    delete(&mut world, 1, DeleteDecision::Remove);
    delete(&mut world, 2, DeleteDecision::Keep);
    assert_eq!(world.ids(GENERAL), [nth(2), nth(3)]);
    assert!(world.window(GENERAL).get(nth(2)).unwrap().deleted_at.is_some());
    // It survives a reload, at its place.
    world.ready(ready());
    assert!(world.state.open_window(key(GENERAL)));
    assert_eq!(world.answer(GENERAL, Page::Latest, vec![plain(4), plain(3)]), []);
    assert_eq!(world.ids(GENERAL), [nth(2), nth(3), nth(4)]);
    // And the eviction of its window.
    world.state.instance_mut(ONE).unwrap().windows.clear();
    world.open(GENERAL, vec![plain(4), plain(3)]);
    assert_eq!(world.ids(GENERAL), [nth(2), nth(3), nth(4)]);
    assert!(world.state.forget_ghost(key(GENERAL), nth(2)));
    assert_eq!((world.ids(GENERAL), world.state.ghosts()), (vec![nth(3), nth(4)], 0));

    let most = world.state.settings.features.keep_most as usize;
    for n in 0..most as u64 + 5 {
        world.receive("MESSAGE_CREATE", plain(1000 + n));
        delete(&mut world, 1000 + n, DeleteDecision::Keep);
    }
    assert_eq!(world.state.ghosts(), most);
    assert!(world.window(GENERAL).get(nth(1000)).is_none(), "the oldest left the screen too");
}

#[test]
fn recent_messages_make_deletions_elsewhere_visible() {
    let mut world = World::new();
    let received: Message = serde_json::from_value(plain(5)).unwrap();
    world.state.message_received(ONE, received, true, &mut Fx::default());
    assert!(world.state.messages(key(GENERAL)).is_none());
    let known = world.state.known_message(key(GENERAL), nth(5)).unwrap();
    assert_eq!(known.message.content, "message 5");
    let edit = MessagePatch { id: nth(5), content: Some("new".into()), ..Default::default() };
    world.state.edit_message(key(GENERAL), edit, true, &mut Fx::default());
    world.state.delete_message(key(GENERAL), nth(5), DeleteDecision::Keep, &mut Fx::default());
    world.open(GENERAL, vec![plain(6), plain(4)]);
    assert_eq!(world.ids(GENERAL), [nth(4), nth(5), nth(6)]);
    let ghost = world.window(GENERAL).get(nth(5)).unwrap();
    assert_eq!((ghost.message.content.as_str(), ghost.edits[0].content.as_str()), ("new", "message 5"));
}

#[test]
fn the_past_is_kept_as_the_settings_say() {
    let mut world = World::new();
    world.open(GENERAL, vec![plain(2), plain(1)]);
    let mut message = world.window(GENERAL).get(nth(1)).unwrap().message.clone();
    let asks = |world: &World, message: &Message| world.state.remembers(key(GENERAL), message);
    assert_eq!((asks(&world, &message), world.state.looks_back()), ((false, false), false), "nothing unless asked");
    let features =
        |world: &mut World, change: fn(&mut crate::FeatureSettings)| change(&mut world.state.settings.features);
    features(&mut world, |f| (f.keep_deleted, f.keep_edits) = (true, true));
    assert_eq!((asks(&world, &message), world.state.looks_back()), ((true, true), true));
    message.author.bot = true;
    assert_eq!(asks(&world, &message), (false, false));
    features(&mut world, |f| f.keep_bots = true);
    assert_eq!(asks(&world, &message), (true, true));
    message.author.id = world.state.instance(ONE).unwrap().me.id;
    assert_eq!(asks(&world, &message), (false, false), "ours");
    features(&mut world, |f| f.keep_own = true);
    assert_eq!(asks(&world, &message), (true, true));

    let edit = MessagePatch { id: nth(2), content: Some("new".into()), ..Default::default() };
    world.state.edit_message(key(GENERAL), edit, true, &mut Fx::default());
    world.state.delete_message(key(GENERAL), nth(1), DeleteDecision::Keep, &mut Fx::default());
    assert_eq!((world.ids(GENERAL).len(), world.window(GENERAL).get(nth(2)).unwrap().edits.len()), (2, 1));
    assert_eq!(world.state.forget_edits().into_iter().collect::<Vec<_>>(), [key(GENERAL)]);
    assert!(world.window(GENERAL).get(nth(2)).unwrap().edits.is_empty());
    assert_eq!(world.state.forget_ghosts().into_iter().collect::<Vec<_>>(), [key(GENERAL)]);
    assert_eq!((world.ids(GENERAL), world.state.ghosts()), (vec![nth(2)], 0));
}

#[test]
fn messages_in_memory_are_found_by_their_words() {
    let mut world = World::new();
    world.open(GENERAL, vec![plain(3), plain(2), plain(1)]);
    let found = |world: &World, words: &str| {
        world.state.known_messages(words, 2).into_iter().map(|(_, item)| item.message.id).collect::<Vec<_>>()
    };
    assert_eq!(found(&world, "MESS"), [nth(3), nth(2)], "the last ones first, and no more than asked");
    assert_eq!(found(&world, "message 1"), [nth(1)], "every word");
    assert!(found(&world, "nothing").is_empty() && found(&world, "  ").is_empty());
    world.state.delete_message(key(GENERAL), nth(3), DeleteDecision::Keep, &mut Fx::default());
    assert_eq!(found(&world, "message"), [nth(2), nth(1)], "a deleted one is not for searching");
}

#[test]
fn our_messages_are_reconciled_whatever_comes_first() {
    let mut world = World::new();
    world.open(GENERAL, vec![plain(1)]);
    let pending = |nonce: &str| Message { nonce: Some(nonce.into()), ..Default::default() };
    let mut fx = Fx::default();
    assert!(world.state.add_pending(key(GENERAL), pending("a"), &mut fx));
    assert!(world.state.add_pending(key(GENERAL), pending("b"), &mut fx));
    let ids = world.ids(GENERAL);
    assert!(ids.is_sorted() && ids.len() == 3);
    // Someone else's message goes above ours.
    world.receive("MESSAGE_CREATE", plain(2));
    assert_eq!(world.window(GENERAL).item(1).unwrap().message.id, nth(2));
    let sent = message(3, GENERAL, ME, json!({ "nonce": "a" }));
    world.receive("MESSAGE_CREATE", sent.clone());
    let answer = serde_json::from_value(sent).unwrap();
    world.state.message_received(ONE, answer, false, &mut fx);
    assert_eq!(world.window(GENERAL).len(), 4);
    world.state.set_delivery(key(GENERAL), "b", Delivery::Failed(SendFailure::Network), &mut fx);
    let last = world.window(GENERAL).iter().next_back().unwrap();
    assert_eq!(last.delivery, Delivery::Failed(SendFailure::Network));
    assert!(world.state.drop_pending(key(GENERAL), "b", &mut fx));
    assert_eq!(world.ids(GENERAL), [nth(1), nth(2), nth(3)]);
}

#[test]
fn unchanged_messages_are_shared() {
    let mut world = World::new();
    world.open(GENERAL, vec![plain(2), plain(1)]);
    let before: Vec<_> = world.window(GENERAL).iter().cloned().collect();
    world.receive("MESSAGE_UPDATE", json!({ "id": nth(1), "channel_id": GENERAL.to_string(), "content": "edited" }));
    let after: Vec<_> = world.window(GENERAL).iter().cloned().collect();
    assert!(!std::sync::Arc::ptr_eq(&before[0], &after[0]) && std::sync::Arc::ptr_eq(&before[1], &after[1]));
    assert_eq!((before[0].message.content.as_str(), after[0].message.content.as_str()), ("message 1", "edited"));
}

#[test]
fn reactions_and_votes_are_counted_once() {
    let mut world = World::new();
    let poll = json!({ "poll": { "question": { "text": "?" }, "answers": [{ "answer_id": 1 }] } });
    world.open(GENERAL, vec![message(1, GENERAL, FRIEND, poll)]);
    let event = |user: u64, emoji: &str| json!({ "user_id": user.to_string(), "channel_id": GENERAL.to_string(), "message_id": nth(1), "emoji": { "name": emoji } });
    let reactions = |world: &World| {
        let item = world.window(GENERAL).get(nth(1)).unwrap();
        item.message.reactions.iter().map(|r| (r.count, r.me)).collect::<Vec<_>>()
    };
    world.receive("MESSAGE_REACTION_ADD", event(FRIEND, "👍"));
    world.receive("MESSAGE_REACTION_ADD", event(ME, "👍"));
    world.receive("MESSAGE_REACTION_ADD", event(ME, "👍"));
    world.receive("MESSAGE_REACTION_ADD", event(FRIEND, "🎉"));
    assert_eq!(reactions(&world), [(2, true), (1, false)]);
    world.receive("MESSAGE_REACTION_REMOVE", event(ME, "👍"));
    world.receive("MESSAGE_REACTION_REMOVE", event(ME, "👍"));
    world.receive("MESSAGE_REACTION_REMOVE", event(FRIEND, "🎉"));
    assert_eq!(reactions(&world), [(1, false)]);
    world.receive("MESSAGE_REACTION_REMOVE_EMOJI", event(0, "👍"));
    assert!(reactions(&world).is_empty());

    let vote =
        json!({ "user_id": ME.to_string(), "channel_id": GENERAL.to_string(), "message_id": nth(1), "answer_id": 1 });
    world.receive("MESSAGE_POLL_VOTE_ADD", vote.clone());
    world.receive("MESSAGE_POLL_VOTE_ADD", vote);
    let poll = world.window(GENERAL).get(nth(1)).unwrap().message.poll.clone().unwrap();
    assert_eq!(poll.results.unwrap().answer_counts[0].count, 1);
}

#[test]
fn a_message_only_moves_a_badge_that_changes() {
    let mut world = World::new();
    world.open(GENERAL, vec![]);
    let written = |n, channel| message(n, channel, 200, json!({ "guild_id": GUILD.to_string() }));
    // In another channel of the guild on screen: the first one makes it unread.
    world.receive("MESSAGE_CREATE", written(20, NESTED));
    assert!(world.fx.changes.contains(&Change::Unread(key(NESTED))));
    world.receive("MESSAGE_CREATE", written(21, NESTED));
    assert_eq!(world.fx.changes, [].into());

    // In the channel being read: only its messages are drawn again.
    let view = &mut world.state.view;
    (view.visible, view.focused) = (true, true);
    view.set_at_bottom(PaneId(0), true);
    world.state.read(key(GENERAL), &mut Fx::default());
    world.receive("MESSAGE_CREATE", written(22, GENERAL));
    assert_eq!(world.fx.changes, [Change::Messages(key(GENERAL))].into());
    assert_eq!(world.fx.work, [Work::Ack(key(GENERAL), nth(22))]);
}

#[test]
fn a_forum_on_screen_follows_its_posts() {
    const FORUM: u64 = 16;
    let mut ready = ready();
    let guild = &mut ready["guilds"][0];
    let forum = json!({ "id": FORUM.to_string(), "type": 15, "name": "help" });
    guild["channels"].as_array_mut().unwrap().push(forum);
    let post = json!({ "id": "42", "type": 11, "name": "a post", "parent_id": FORUM.to_string(),
        "last_message_id": nth(1), "thread_metadata": { "archived": false } });
    guild["threads"].as_array_mut().unwrap().push(post);
    let mut world = World::with(server(), ready);
    world.state.saved.tabs.navigate(Location::Channel(key(FORUM)));
    let written = |n| message(n, 42, 200, json!({ "guild_id": GUILD.to_string() }));
    for n in [20, 21] {
        world.receive("MESSAGE_CREATE", written(n));
        assert!(world.fx.changes.contains(&Change::Unread(key(42))));
    }
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    world.receive("MESSAGE_CREATE", written(22));
    assert_eq!(world.fx.changes, [].into());
}

#[test]
fn a_tab_of_another_guild_shows_its_own_badge() {
    let mut world = World::new();
    world.state.saved.tabs.navigate(Location::Friends);
    let read = |n: u64| json!({ "channel_id": GENERAL.to_string(), "message_id": nth(n), "mention_count": 0 });
    world.receive("MESSAGE_ACK", read(3));
    world.receive("MESSAGE_CREATE", message(20, NESTED, FRIEND, json!({})));
    assert!(world.badge().0, "the guild is unread already");
    world.receive("MESSAGE_CREATE", plain(21));
    assert_eq!(world.fx.changes, [Change::Unread(key(GENERAL))].into());
    world.receive("MESSAGE_CREATE", plain(22));
    assert_eq!(world.fx.changes, [].into());
    // Read on another computer.
    world.receive("MESSAGE_ACK", read(22));
    assert_eq!(world.fx.changes, [Change::Unread(key(GENERAL))].into());
}

#[test]
fn floods_do_not_wake_for_what_is_not_shown() {
    let mut world = World::new();
    world.open(GENERAL, vec![]);
    let typing = |channel: u64| json!({ "channel_id": channel.to_string(), "guild_id": GUILD.to_string(), "user_id": "200", "timestamp": 1 });
    let presence = |user: u64, status: &str| json!({ "user": { "id": user.to_string() }, "status": status });

    world.receive("TYPING_START", typing(NESTED));
    assert_eq!(world.fx.changes.len(), 0);
    assert_eq!(world.state.typing(key(NESTED)).count(), 1, "known nevertheless");
    world.receive("TYPING_START", typing(GENERAL));
    assert_eq!(world.fx.changes, [Change::Typing(key(GENERAL))].into());
    world.receive("TYPING_START", typing(GENERAL));
    assert_eq!(world.fx.changes.len(), 0, "still typing");
    world.receive("MESSAGE_CREATE", plain(9));
    assert_eq!(world.state.typing(key(GENERAL)).count(), 0, "wrote");

    world.receive("PRESENCE_UPDATE", presence(FRIEND, "idle"));
    world.receive("PRESENCE_UPDATE", presence(12345, "idle"));
    assert_eq!(world.fx.changes.len(), 0);
    assert_eq!(world.state.instance(ONE).unwrap().presences.len(), 1);
    world.state.saved.tabs.navigate(Location::Friends);
    world.receive("PRESENCE_UPDATE", presence(FRIEND, "idle"));
    assert_eq!(world.fx.changes.len(), 0, "the same status");
    world.receive("PRESENCE_UPDATE", presence(FRIEND, "online"));
    assert_eq!(world.fx.changes, [Change::Presence].into());

    // With the window closed only badges matter.
    world.state.view.visible = false;
    world.receive("PRESENCE_UPDATE", presence(FRIEND, "dnd"));
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    world.receive("TYPING_START", typing(GENERAL));
    world.receive("MESSAGE_CREATE", plain(10));
    assert_eq!(world.fx.changes, [Change::Unread(key(GUILD))].into());
    world.receive("MESSAGE_CREATE", plain(11));
    assert_eq!(world.fx.changes.len(), 0);
}

#[test]
fn typing_everywhere_and_its_end() {
    let mut world = World::new();
    world.state.typing_everywhere = true;
    let typing = json!({ "channel_id": NESTED.to_string(), "guild_id": GUILD.to_string(), "user_id": "200",
        "member": { "user": { "id": "200", "username": "ana" }, "nick": "Nana", "roles": [] } });
    world.receive("TYPING_START", typing);
    assert_eq!(world.fx.changes, [Change::Typing(key(NESTED))].into());
    assert!(world.fx.work.contains(&Work::Typing));
    assert_eq!(world.state.typing_in_guild(key(GUILD)), [key(NESTED)]);
    let mut fx = Fx::default();
    assert!(world.state.expire_typing(&mut fx).is_some());
    let list = world.state.instance_mut(ONE).unwrap().typing.get_mut(&Snowflake(NESTED)).unwrap();
    list[0].until = Instant::now() - std::time::Duration::from_millis(1);
    assert_eq!(world.state.expire_typing(&mut fx), None, "nothing to wait for");
    assert!(fx.changes.contains(&Change::Typing(key(NESTED))));
}

#[test]
fn member_lists_of_other_channels_are_ignored() {
    let sync = |id: &str| {
        json!({ "guild_id": GUILD.to_string(), "id": id, "member_count": 9, "online_count": 1,
            "groups": [{ "id": "online", "count": 1 }],
            "ops": [{ "op": "SYNC", "range": [0, 99], "items": [
                // As on Discord, without the number.
                { "group": { "id": "online" } },
                { "member": { "user": { "id": "777", "username": "zoe" }, "nick": "Zoé", "roles": [], "presence": { "status": "idle" } } },
            ]}] })
    };
    let mut world = World::with(Endpoints::discord(), ready());
    world.open(GENERAL, vec![]);
    world.receive("GUILD_MEMBER_LIST_UPDATE", sync("123456"));
    assert_eq!(world.fx.changes.len(), 0);
    world.receive("GUILD_MEMBER_LIST_UPDATE", sync("everyone"));
    assert!(world.fx.changes.contains(&Change::Members(key(GUILD))));
    let guild = world.state.guild(key(GUILD)).unwrap();
    let list = guild.member_list.as_ref().unwrap();
    assert_eq!((list.len(), list.row(1)), (2, Some(&MemberRow::Member(Snowflake(777)))));
    assert_eq!((list.count("online"), list.count("offline")), (1, 0));
    let instance = world.state.instance(ONE).unwrap();
    assert_eq!(instance.presences[&Snowflake(777)].status, turbocord_model::Status::Idle);
    // On official Discord every thread received at first is followed.
    assert!(instance.follows(Snowflake(40)));
}

#[test]
fn threads_come_and_go() {
    let mut world = World::new();
    let thread = |id: u64, archived: bool| {
        json!({ "id": id.to_string(), "guild_id": GUILD.to_string(), "parent_id": GENERAL.to_string(), "type": 11,
            "name": format!("t{id}"), "owner_id": ME.to_string(), "thread_metadata": { "archived": archived } })
    };
    world.receive("THREAD_CREATE", thread(41, false));
    let rows = world.state.channel_rows(key(GUILD), false);
    assert!(rows.iter().any(|r| r.key == key(41) && r.kind == RowKind::Thread), "our own thread is followed");
    let sync = json!({ "guild_id": GUILD.to_string(), "channel_ids": [NESTED.to_string()], "threads": [] });
    world.receive("THREAD_LIST_SYNC", sync);
    assert!(world.state.channel(key(41)).is_some(), "another channel's list");
    world.receive("THREAD_LIST_SYNC", json!({ "guild_id": GUILD.to_string(), "threads": [thread(42, false)] }));
    assert!(world.state.channel(key(41)).is_none() && world.state.channel(key(40)).is_none());
    assert_eq!(world.state.posts(key(GENERAL), PostOrder::Creation, &[]), [key(42)]);
    world.receive("THREAD_UPDATE", thread(42, true));
    assert!(world.state.channel(key(42)).is_none());
    world.receive("CHANNEL_DELETE", json!({ "id": GENERAL.to_string(), "guild_id": GUILD.to_string(), "type": 0 }));
    assert_eq!(world.state.guild_of(key(GENERAL)), None);
}

#[test]
fn threads_are_joined_and_left_from_anywhere() {
    let mut world = World::new();
    let follows = |world: &World| world.state.instance(ONE).unwrap().follows(Snowflake(40));
    assert!(!follows(&world));
    let update = |added: Value, removed: Value| {
        json!({ "id": "40", "guild_id": GUILD.to_string(), "member_count": 7,
                "added_members": added, "removed_member_ids": removed })
    };
    world.receive("THREAD_MEMBERS_UPDATE", update(json!([{ "id": "40", "user_id": "5" }]), json!(null)));
    assert!(!follows(&world), "someone else");
    assert_eq!(world.state.channel(key(40)).unwrap().member_count, 7);
    world.receive("THREAD_MEMBERS_UPDATE", update(json!([{ "id": "40", "user_id": ME.to_string() }]), json!([])));
    assert!(follows(&world));
    world.receive("THREAD_MEMBERS_UPDATE", update(json!([]), json!([ME.to_string()])));
    assert!(!follows(&world));
    world.receive("THREAD_MEMBER_UPDATE", json!({ "id": "40", "guild_id": GUILD.to_string(), "flags": 1 }));
    assert!(follows(&world));

    // A list of threads that says which ones are ours is right about all of them.
    let thread = json!({ "id": "40", "guild_id": GUILD.to_string(), "parent_id": GENERAL.to_string(), "type": 11 });
    let sync = |members: Value| json!({ "guild_id": GUILD.to_string(), "threads": [thread], "members": members });
    world.receive("THREAD_LIST_SYNC", sync(json!(null)));
    assert!(follows(&world));
    world.receive("THREAD_LIST_SYNC", sync(json!([])));
    assert!(!follows(&world));

    let mut again = ready();
    again["guilds"][0]["threads"][0]["member"] = json!({ "flags": 0 });
    world.ready(again);
    assert!(follows(&world));
}

#[test]
fn scheduled_events_follow_their_guild() {
    let mut world = World::new();
    let guild = GUILD.to_string();
    let event = |status: u8| json!({ "id": "70", "guild_id": guild, "name": "Party", "status": status });
    let events = |world: &World| world.state.guild(key(GUILD)).unwrap().info.guild_scheduled_events.clone();
    let user = json!({ "guild_id": guild, "guild_scheduled_event_id": "70", "user_id": "5" });
    world.receive("GUILD_SCHEDULED_EVENT_CREATE", event(1));
    world.receive("GUILD_SCHEDULED_EVENT_USER_ADD", user.clone());
    world.receive("GUILD_SCHEDULED_EVENT_USER_ADD", user.clone());
    world.receive("GUILD_SCHEDULED_EVENT_USER_REMOVE", user);
    world.receive("GUILD_SCHEDULED_EVENT_UPDATE", event(2));
    assert_eq!((events(&world)[0].status, events(&world)[0].user_count), (2, 1));
    assert!(world.fx.changes.contains(&Change::Guild(key(GUILD))));
    // The events are not repeated with the rest of the guild.
    world.receive("GUILD_UPDATE", json!({ "id": guild, "name": "New name" }));
    assert_eq!(events(&world).len(), 1);
    world.receive("GUILD_SCHEDULED_EVENT_UPDATE", event(4));
    assert!(events(&world).is_empty());
}

#[test]
fn groups_have_nicknames() {
    let mut world = World::new();
    let ana = json!({ "id": FRIEND.to_string(), "username": "ana" });
    let group =
        json!({ "id": "301", "type": 3, "recipients": [ana], "nicks": [{ "id": FRIEND.to_string(), "nick": "Chef" }] });
    world.receive("CHANNEL_CREATE", group);
    let user = world.state.user(key(FRIEND)).unwrap();
    assert_eq!(world.state.display_name(key(301), user), "Chef");
    assert_ne!(world.state.display_name(key(DM), user), "Chef");
}

#[test]
fn an_outage_keeps_the_guild() {
    let mut world = World::new();
    world.receive("GUILD_DELETE", json!({ "id": GUILD.to_string(), "unavailable": true }));
    assert!(world.state.guild(key(GUILD)).unwrap().info.unavailable);
    let mut again = ready();
    again["guilds"][0] = json!({ "id": GUILD.to_string(), "unavailable": true });
    world.ready(again);
    assert_eq!(world.state.channel_name(key(GENERAL)), "general", "still readable");
    let mut back = ready()["guilds"][0].clone();
    back["channels"].as_array_mut().unwrap().truncate(3);
    world.receive("GUILD_CREATE", back);
    assert!(!world.state.guild(key(GUILD)).unwrap().info.unavailable);
    assert!(world.state.channel(key(SECRET)).is_none());
    world.receive("GUILD_DELETE", json!({ "id": GUILD.to_string() }));
    assert!(world.state.guild(key(GUILD)).is_none() && world.state.guild_of(key(GENERAL)).is_none());
}

#[test]
fn windows_leave_the_least_used_first() {
    let mut raw = ready();
    let channels = raw["guilds"][0]["channels"].as_array_mut().unwrap();
    channels.extend((1000..1030).map(|n| json!({ "id": n.to_string(), "type": 0, "name": format!("c{n}") })));
    let mut world = World::with(server(), raw);
    for n in 1000..1030 {
        world.state.saved.tabs.navigate(Location::Channel(key(n)));
        world.state.open_window(key(n));
        world.state.open_window(key(1000));
    }
    let windows = &world.state.instance(ONE).unwrap().windows;
    assert_eq!(windows.len(), MAX_WINDOWS);
    assert!(windows.contains_key(&Snowflake(1000)) && windows.contains_key(&Snowflake(1029)));
}

#[test]
fn strangers_are_forgotten() {
    let mut world = World::new();
    world.open(GENERAL, vec![message(1, GENERAL, 5_000_000, json!({}))]);
    for n in 0..5000 {
        let member = json!({ "nick": "x", "roles": [] });
        world.receive("MESSAGE_CREATE", message(10 + n, NESTED, 1_000_000 + n, json!({ "member": member })));
    }
    let instance = world.state.instance(ONE).unwrap();
    assert!(instance.users.len() < 4500, "{}", instance.users.len());
    assert!(instance.guilds[&Snowflake(GUILD)].members.len() < 4500);
    assert!(instance.users.contains_key(&Snowflake(FRIEND)) && instance.users.contains_key(&Snowflake(5_000_000)));
    assert_eq!(world.state.permissions(key(GENERAL)), Permissions::DEFAULT_EVERYONE);
}

#[test]
fn quick_switcher_and_completions() {
    let mut world = World::new();
    let names = |world: &World, query: &str| {
        world.state.quick_switch(query, 10).into_iter().map(|f| f.name).collect::<Vec<_>>()
    };
    assert_eq!(names(&world, "gene"), ["general"]);
    assert_eq!(names(&world, "gen rust"), ["general"]);
    assert_eq!(names(&world, "*rust"), ["Rust FR"]);
    assert_eq!(names(&world, "@ana"), ["Ana"]);
    assert_eq!(names(&world, "!lou"), ["Lounge"]);
    assert!(names(&world, "secret").is_empty(), "hidden channels stay hidden");
    assert_eq!(names(&world, ""), ["Ana"]);
    let sought = |world: &World, query: &str, sought, order| {
        world.state.find(query, sought, order, 10).into_iter().map(|f| f.name).collect::<Vec<_>>()
    };
    assert_eq!(sought(&world, "", Sought::Guilds, Order::Best), ["Rust FR"]);
    assert_eq!(sought(&world, "rust", Sought::Guilds, Order::Name), ["Rust FR"]);
    assert!(sought(&world, "rust", Sought::People, Order::Best).is_empty());
    let names_of = |order| sought(&world, "", Sought::Channels, order);
    let (named, recent) = (names_of(Order::Name), names_of(Order::Recent));
    let mut sorted = named.clone();
    sorted.sort_by_key(|name| name.to_lowercase());
    assert!(named.len() > 1 && named == sorted && recent.len() == named.len());
    assert_eq!(sought(&world, "@ana", Sought::Channels, Order::Best), ["Ana"], "a first character decides");
    let found = world.state.quick_switch("rust", 1).remove(0);
    assert_eq!(found.location(&world.state), Some(Location::Channel(key(GENERAL))));

    let member = json!({ "guild_id": GUILD.to_string(), "members": [
        { "user": { "id": "777", "username": "zoe" }, "nick": "Zoé", "roles": [] } ] });
    world.receive("GUILD_MEMBERS_CHUNK", member);
    let complete = |text: &str| {
        let query = query_at(text, text.len()).unwrap();
        let found = world.state.complete(key(GENERAL), &query, 5);
        found.into_iter().map(|c| (c.label, c.wire)).collect::<Vec<_>>()
    };
    assert_eq!(complete("hi @zo"), [("@Zoé".into(), "<@777>".into())]);
    assert_eq!(complete("#gen"), [("#general".into(), format!("<#{GENERAL}>"))]);
    assert_eq!(complete(":par"), [(":party:".into(), "<:party:50>".into())]);
    assert!(complete("@everyone").is_empty(), "not allowed here");
}

#[test]
fn emoji_that_cannot_be_used_are_hidden_or_explained() {
    let mut ready = ready();
    ready["guilds"][0]["emojis"] = json!([
        { "id": "50", "name": "cat_still" },
        { "id": "51", "name": "cat_moves", "animated": true },
        { "id": "52", "name": "cat_blue", "roles": ["21"] },
        { "id": "53", "name": "cat_mod", "roles": [MOD.to_string()] },
        { "id": "54", "name": "cat_gone", "available": false },
    ]);
    ready["guilds"][1] = json!({ "id": "60", "joined_at": to_iso(START), "properties": { "name": "Away" },
        "emojis": [{ "id": "61", "name": "cat_away" }], "stickers": [{ "id": "62", "name": "s", "format_type": 1 }] });
    // By name, and why they are locked.
    let found = |world: &World| {
        let found = world.state.complete(key(GENERAL), &query_at(":cat", 4).unwrap(), 9);
        found.into_iter().map(|c| (c.label.trim_matches(':').to_owned(), c.locked)).collect::<Vec<_>>()
    };
    let usable = |world: &World| {
        let mut names: Vec<_> = found(world).into_iter().filter(|(_, l)| l.is_none()).map(|(n, _)| n).collect();
        names.sort();
        names
    };
    let sticker = |world: &World| {
        let away = &world.state.instance(ONE).unwrap().guilds[&Snowflake(60)];
        world.state.expression_rules(key(GENERAL)).unwrap().sticker(away, &away.info.stickers[0])
    };

    // Nothing is sold on our own servers.
    let mut world = World::with(server(), ready.clone());
    assert_eq!(usable(&world), ["cat_away", "cat_blue", "cat_moves", "cat_still"]);
    assert_eq!(found(&world).len(), 4, "the others are hidden");
    assert_eq!(sticker(&world), Some(Locked::Permission), "that everyone lacks there");
    world.state.settings.features.hide_locked_emojis = false;
    let mut locked = found(&world).split_off(4);
    locked.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(locked, [("cat_gone".into(), Some(Locked::Unavailable)), ("cat_mod".into(), Some(Locked::Role))]);

    let mut official = World::with(Endpoints::discord(), ready.clone());
    assert_eq!(usable(&official), ["cat_blue", "cat_still"]);
    assert_eq!(sticker(&official), Some(Locked::Nitro));
    official.state.settings.features.hide_locked_emojis = false;
    let why = |name: &str| found(&official).into_iter().find(|(n, _)| n == name).unwrap().1;
    assert_eq!(
        [why("cat_moves"), why("cat_away"), why("cat_mod")],
        [Some(Locked::Nitro), Some(Locked::Nitro), Some(Locked::Role)]
    );

    ready["user"]["premium_type"] = json!(1);
    assert_eq!(
        usable(&World::with(Endpoints::discord(), ready.clone())),
        ["cat_away", "cat_blue", "cat_moves", "cat_still"]
    );
    ready["guilds"][0]["channels"][2]["permission_overwrites"] = json!([{ "id": GUILD.to_string(), "type": 0, "allow": "0",
        "deny": Permissions::USE_EXTERNAL_EMOJIS.bits().to_string() }]);
    assert_eq!(usable(&World::with(server(), ready)), ["cat_blue", "cat_moves", "cat_still"]);
}

#[test]
fn everything_new_is_known_even_when_muted_but_not_when_hidden() {
    let mut world = World::new();
    let read = |world: &mut World| {
        let channels = world.state.unread_channels();
        world.fx = Fx::default();
        world.state.read_many(channels, &mut world.fx)
    };
    assert!(world.state.has_unread());
    let former = read(&mut world);
    assert_eq!(former.keys().map(|k| k.id.0).collect::<Vec<_>>(), [GENERAL], "not the secret channel");
    assert!(!world.state.unread_channels().contains(&key(305)));
    assert_eq!(world.state.unread_again(former, &mut world.fx), []);
    let instance = world.state.instance(ONE).unwrap();
    assert_eq!((instance.read_state(Snowflake(GENERAL)), instance.mentions(Snowflake(GENERAL))), (nth(2), 1));
    assert_eq!(instance.guilds[&Snowflake(GUILD)].badge, Badge { unread: true, mentions: 1 });

    // What we wrote there since is read.
    let former = read(&mut world);
    world.receive("MESSAGE_CREATE", message(8, GENERAL, ME, json!({})));
    world.state.unread_again(former, &mut world.fx);
    assert!(!world.state.unread_channels().contains(&key(305)));

    world.state.instance_mut(ONE).unwrap().connection = Connection::Off;
    world.receive("MESSAGE_CREATE", plain(9));
    assert!(!world.state.has_unread(), "nobody could be told");
}

#[test]
fn the_rail_follows_the_account_until_changed_here() {
    let mut world = World::new();
    let guilds = |world: &World| {
        let items = world.state.rail().remove(0).items;
        items
            .into_iter()
            .map(|i| match i {
                RailItem::Guild { key, .. } => key.id.0.to_string(),
                RailItem::Folder { folder, guilds, .. } => {
                    format!("{}:{}", folder.name.unwrap_or_default(), guilds.len())
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(guilds(&world), ["10", "60"]);
    let instance = world.state.instance_mut(ONE).unwrap();
    instance.account = serde_json::from_value(json!({ "guild_folders": [
        { "id": null, "guild_ids": ["60"] }, { "id": "7", "name": "Work", "guild_ids": ["10", "999"] } ] }))
    .unwrap();
    assert_eq!(guilds(&world), ["60", "Work:1"]);
    let entries = vec![RailEntry::Guild(Snowflake(GUILD))];
    world.state.saved.rail = vec![crate::config::RailSection { instance: ONE, custom: true, entries }];
    assert_eq!(guilds(&world), ["60", "10"], "a guild placed nowhere comes first");
}

#[test]
fn slow_mode_counts_from_our_last_message() {
    let mut world = World::new();
    assert_eq!(world.state.slow_mode(key(GENERAL)), None);
    let slow =
        json!({ "id": GENERAL.to_string(), "guild_id": GUILD.to_string(), "type": 0, "rate_limit_per_user": 30 });
    world.receive("CHANNEL_UPDATE", slow);
    assert_eq!(world.state.slow_mode(key(GENERAL)), Some(SlowMode { interval: 30, until: 0 }));
    world.receive("MESSAGE_CREATE", message(50, GENERAL, ME, json!({})));
    let until = nth(50).timestamp_ms() + 30_000;
    assert_eq!(world.state.slow_mode(key(GENERAL)), Some(SlowMode { interval: 30, until }));
}

#[test]
fn passive_updates_move_channels_we_do_not_receive() {
    let mut world = World::new();
    world.receive("MESSAGE_ACK", json!({ "channel_id": GENERAL.to_string(), "message_id": nth(3) }));
    world.open(GENERAL, vec![plain(3)]);
    world.state.saved.tabs.navigate(Location::Friends);
    let moved = json!([{ "id": GENERAL.to_string(), "last_message_id": nth(8) }]);
    let voice = json!([{ "user_id": "5", "channel_id": LOUNGE.to_string() }]);
    let update = json!({ "guild_id": GUILD.to_string(), "updated_channels": moved, "updated_voice_states": voice });
    world.receive("PASSIVE_UPDATE_V2", update);
    assert_eq!(world.badge(), (true, 0));
    assert_eq!(world.state.guild(key(GUILD)).unwrap().voice.len(), 1);
    assert!(world.fx.changes.contains(&Change::Unread(key(GUILD))));
    // The window has to catch up, once.
    world.state.saved.tabs.navigate(Location::Channel(key(GENERAL)));
    assert!(world.state.open_window(key(GENERAL)));
    world.answer(GENERAL, Page::Latest, vec![plain(7), plain(3)]);
    assert!(!world.state.open_window(key(GENERAL)), "the last message was deleted");
}

#[test]
fn permissions_are_explained_as_they_are_decided() {
    use crate::devtools::{Reason, explain_permissions};
    let send = |id: u64, allow: &str, deny: &str, kind: u8| json!({ "id": id.to_string(), "type": kind, "allow": allow, "deny": deny });
    let bits = |p: Permissions| p.bits().to_string();
    let (view, write) = (bits(Permissions::VIEW_CHANNEL), bits(Permissions::SEND_MESSAGES));
    let mut world = World::new();
    let secret = |overwrites: Value| json!({ "id": SECRET.to_string(), "guild_id": GUILD.to_string(), "type": 0, "name": "secret", "permission_overwrites": overwrites });
    world.receive(
        "CHANNEL_UPDATE",
        secret(json!([send(GUILD, "0", &view, 0), send(21, &view, "0", 0), send(ME, "0", &write, 1)])),
    );
    let explain = |world: &World, channel: u64| explain_permissions(&world.state, key(channel), Snowflake(ME));
    let find = |all: &[crate::devtools::Explained], name: &str| {
        let found = all.iter().find(|e| e.name == name).unwrap();
        (found.held, found.reason.clone())
    };
    let all = explain(&world, SECRET);
    assert_eq!(find(&all, "VIEW_CHANNEL"), (true, Reason::ChannelRoles(vec!["blue".into()])));
    assert_eq!(find(&all, "SEND_MESSAGES"), (false, Reason::Member));
    assert_eq!(find(&all, "ADD_REACTIONS"), (true, Reason::Roles(vec!["@everyone".into()])));
    assert_eq!(find(&all, "BAN_MEMBERS"), (false, Reason::Nowhere));
    // Whatever explains it, the answer is the one everything else uses.
    let held = world.state.permissions(key(SECRET));
    assert!(all.iter().all(|e| held.iter_names().any(|(name, _)| name == e.name) == e.held));

    world.receive("CHANNEL_UPDATE", secret(json!([send(GUILD, "0", &view, 0)])));
    assert_eq!(find(&explain(&world, SECRET), "VIEW_CHANNEL"), (false, Reason::Everyone));
    assert_eq!(find(&explain(&world, DM), "SEND_MESSAGES"), (true, Reason::Private));
    world.receive("GUILD_UPDATE", json!({ "id": GUILD.to_string(), "name": "Rust FR", "owner_id": ME.to_string() }));
    assert_eq!(find(&explain(&world, SECRET), "BAN_MEMBERS"), (true, Reason::Owner));
}

#[test]
fn video_stays_within_what_a_server_allows() {
    use turbocord_model::gateway::VideoLimits;
    use turbocord_video::{Settings, Source, SourceId};
    let limits = |world: &World, camera| {
        let VideoLimits { width, height, framerate, bitrate } =
            world.state.instances[0].video_limits(camera, Snowflake(LOUNGE));
        (width, height, framerate, bitrate)
    };
    let told = |limits: Value| {
        let mut ready = ready();
        ready["video_limits"] = limits;
        ready
    };
    let world = World::with(server(), ready());
    assert_eq!(limits(&world, false), (1920, 1080, 30, 4_000_000), "nothing said");
    assert_eq!(limits(&world, true), (1280, 720, 30, 2_500_000));

    let generous = told(json!({ "width": 9999, "height": 1440, "framerate": 60, "bitrate": 8_000_000 }));
    assert_eq!(limits(&World::with(server(), generous.clone()), false), (3840, 1440, 60, 8_000_000));
    // What official Discord sells is not taken, even if it were offered.
    let free = (1280, 720, 30, 2_500_000);
    assert_eq!(limits(&World::with(Endpoints::discord(), generous), false), free);
    // What was paid for is there: by the account, or for the server, and the better of the two.
    let paid = |plan: Value, tier: u8| {
        let mut ready = ready();
        ready["user"]["premium_type"] = plan;
        let mut world = World::with(Endpoints::discord(), ready);
        world.state.instances[0].guilds.get_mut(&Snowflake(GUILD)).unwrap().info.premium_tier = tier;
        let (_, height, framerate, _) = limits(&world, false);
        (height, framerate)
    };
    let basic = json!(3);
    assert_eq!([paid(json!(null), 0), paid(json!(0), 0), paid(basic.clone(), 0)], [(720, 30); 3]);
    assert_eq!([paid(json!(null), 1), paid(basic, 2), paid(json!(null), 3)], [(720, 60), (1080, 60), (1080, 60)]);
    assert_eq!(
        [paid(json!(1), 0), paid(json!(1), 1), paid(json!(2), 0), paid(json!(2), 3)],
        [(1080, 60), (1080, 60), (1440, 60), (1440, 60)]
    );
    assert_eq!(limits(&World::with(server(), told(json!("many"))), false), (1920, 1080, 30, 4_000_000));
    assert_eq!(
        limits(&World::with(server(), told(json!({ "width": 0, "bitrate": 0 }))), false),
        (160, 1080, 30, 100_000)
    );

    let asked = Settings { width: 3840, height: 2160, framerate: 144, ..Settings::default() };
    let discord = World::with(Endpoints::discord(), ready());
    let screen =
        discord.state.instances[0].allowed_video(&Source::Screen(SourceId("1".into())), asked, Snowflake(LOUNGE));
    assert_eq!((screen.width, screen.height, screen.framerate, screen.layers), (1280, 720, 30, 1));
    assert_eq!(discord.state.instances[0].allowed_video(&Source::Camera(None), asked, Snowflake(LOUNGE)).layers, 2);
}

#[test]
fn video_needs_a_call_a_permission_and_something_to_watch() {
    let stream = Permissions::STREAM.bits().to_string();
    let mut world = World::with(server(), ready());
    assert_eq!(world.state.sharing_refused(), Some(VideoEnd::NoCall));
    let call = Call {
        channel: key(LOUNGE),
        guild: Some(key(GUILD)),
        status: CallStatus::Connected,
        since: None,
        encrypted: None,
        code: None,
        people: Default::default(),
        speaking: false,
    };
    world.state.call = Some(call);
    assert_eq!(world.state.sharing_refused(), None);
    assert_eq!(world.state.watching_refused(key(FRIEND)), Some(VideoEnd::NothingShared));
    let elsewhere = Key::new(InstanceId(2), Snowflake(FRIEND));
    assert_eq!(world.state.watching_refused(elsewhere), Some(VideoEnd::NoCall));
    let place = |channel: u64| {
        json!({
            "guild_id": GUILD.to_string(), "channel_id": channel.to_string(), "user_id": FRIEND.to_string(),
            "session_id": "x", "self_stream": true,
        })
    };
    world.receive("VOICE_STATE_UPDATE", place(LOUNGE));
    assert_eq!(world.state.watching_refused(key(FRIEND)), None);
    world.receive("VOICE_STATE_UPDATE", place(GENERAL));
    assert_eq!(world.state.watching_refused(key(FRIEND)), Some(VideoEnd::NothingShared));

    world.receive(
        "CHANNEL_UPDATE",
        json!({ "id": LOUNGE.to_string(), "guild_id": GUILD.to_string(), "type": 2, "name": "Lounge",
            "permission_overwrites": [{ "id": GUILD.to_string(), "type": 0, "allow": "0", "deny": stream }] }),
    );
    assert_eq!(world.state.sharing_refused(), Some(VideoEnd::Forbidden));
    // Nobody can refuse it in a private conversation.
    assert!(world.state.permissions(key(DM)).contains(Permissions::STREAM));
}

/// Our own state in the call of a conversation, or that of the other one.
fn in_dm(user: u64, channel: Option<u64>) -> Value {
    json!({ "guild_id": null, "channel_id": channel.map(|c| c.to_string()), "user_id": user.to_string(), "session_id": "x" })
}

#[test]
fn a_call_rings_until_it_is_answered_refused_or_given_up() {
    let mut world = World::new();
    world.state.view.focused = false;
    let call = |ringing: &[u64]| {
        let ringing: Vec<_> = ringing.iter().map(u64::to_string).collect();
        json!({ "channel_id": DM.to_string(), "message_id": nth(20), "ringing": ringing })
    };
    let create = |ringing: &[u64]| {
        let mut call = call(ringing);
        call["voice_states"] = json!([in_dm(FRIEND, Some(DM))]);
        call
    };
    let ringing = |world: &World| world.state.incoming().iter().map(|c| c.channel).collect::<Vec<_>>();
    // It exists before anybody is called.
    world.receive("CALL_CREATE", create(&[]));
    assert_eq!((ringing(&world), world.state.telephone()), (vec![], None));
    assert_eq!(world.state.voice_state(key(DM), Snowflake(FRIEND)).unwrap().user_id, Snowflake(FRIEND));
    world.receive("CALL_UPDATE", call(&[ME]));
    assert_eq!((ringing(&world), world.state.telephone()), (vec![key(DM)], Some(Ring::Called)));
    let told = world.notified().unwrap();
    assert_eq!((told.kind, told.author.as_str()), (NotificationKind::Call, "Ana"));
    // Only told once.
    world.receive("CALL_UPDATE", call(&[ME]));
    assert_eq!(world.notified(), None);
    // Refused: what the server still says of the former moment changes nothing.
    world.state.refuse(key(DM), &mut Fx::default());
    world.receive("CALL_UPDATE", call(&[ME]));
    assert!(ringing(&world).is_empty());
    world.receive("CALL_UPDATE", call(&[]));
    world.receive("CALL_UPDATE", call(&[ME]));
    assert_eq!(ringing(&world), [key(DM)], "called again");
    // Not while the server is away, and never for ever.
    world.state.set_connection(ONE, Connection::Connecting, &mut Fx::default());
    assert!(ringing(&world).is_empty() && world.state.telephone().is_none());
    world.state.set_connection(ONE, Connection::Online, &mut Fx::default());
    assert_eq!(ringing(&world), [key(DM)]);
    assert!(world.state.expire_rings(&mut Fx::default()).is_some());
    // They give up.
    world.receive("CALL_DELETE", json!({ "channel_id": DM.to_string() }));
    assert_eq!(world.notified().unwrap().kind, NotificationKind::MissedCall);
    assert!(world.state.private_call(key(DM)).is_none());
    // Answered on another device: nothing was missed.
    world.receive("CALL_CREATE", create(&[ME]));
    world.receive("VOICE_STATE_UPDATE", in_dm(ME, Some(DM)));
    assert!(ringing(&world).is_empty());
    world.receive("CALL_DELETE", json!({ "channel_id": DM.to_string() }));
    assert_eq!(world.notified(), None);
}

#[test]
fn a_call_disturbs_nobody_who_does_not_want_it() {
    let quiet = |change: &dyn Fn(&mut World)| {
        let mut world = World::new();
        world.state.view.focused = false;
        change(&mut world);
        let state = in_dm(FRIEND, Some(DM));
        let ringing = [ME.to_string()];
        let call = json!({ "channel_id": DM.to_string(), "ringing": ringing, "voice_states": [state] });
        world.receive("CALL_CREATE", call);
        let shown = !world.state.incoming().is_empty();
        assert_eq!((world.state.telephone(), world.notified()), (None, None));
        world.receive("CALL_DELETE", json!({ "channel_id": DM.to_string() }));
        assert_eq!(world.notified(), None);
        shown
    };
    assert!(quiet(&|w| w.state.instances[0].account.status = Some(Status::Dnd)));
    assert!(quiet(&|w| w.state.settings.notifications.enabled = false));
    assert!(quiet(&|w| _ = w.state.settings.notifications.muted_instances.insert(ONE)));
    let muted = json!({ "channel_overrides": [{ "channel_id": DM.to_string(), "muted": true }] });
    assert!(quiet(&|w| w.settings(muted.clone())));
    let blocked = json!({ "id": FRIEND.to_string(), "type": 2, "user_id": FRIEND.to_string() });
    assert!(!quiet(&|w| w.receive("RELATIONSHIP_ADD", blocked.clone())), "not even shown");
}

#[test]
fn the_calls_of_a_hostile_server_are_bounded() {
    let mut world = World::new();
    for n in 0..5000u64 {
        world.receive("CALL_CREATE", json!({ "channel_id": (n + 10_000).to_string(), "ringing": [ME.to_string()] }));
        world.receive("VOICE_STATE_UPDATE", in_dm(n, Some(n + 20_000)));
    }
    assert_eq!(world.state.instances[0].calls.len(), 200);
    // One place for each account, whatever is said.
    world.receive("VOICE_STATE_UPDATE", in_dm(FRIEND, Some(DM)));
    world.receive("CALL_CREATE", json!({ "channel_id": DM.to_string(), "voice_states": null, "ringing": null }));
    world.ready(ready());
    assert!(world.state.instances[0].calls.is_empty());
    world.receive("VOICE_STATE_UPDATE", in_dm(FRIEND, Some(DM)));
    assert_eq!(world.state.voice_states(key(DM)).len(), 1);
    let lounge =
        json!({ "guild_id": GUILD.to_string(), "channel_id": LOUNGE.to_string(), "user_id": FRIEND.to_string() });
    world.receive("VOICE_STATE_UPDATE", lounge);
    assert!(world.state.voice_states(key(DM)).is_empty());
    assert_eq!(world.state.voice_states(key(LOUNGE)).len(), 1);
}

/// A stranger who wrote to us, as the official server tells it.
fn request(id: u64, user: &str, spam: bool) -> Value {
    let recipient = json!({ "id": user, "username": format!("stranger{user}") });
    json!({ "id": id.to_string(), "type": 1, "recipients": [recipient], "is_message_request": !spam, "is_spam": spam, "last_message_id": nth(id) })
}

#[test]
fn strangers_wait_apart_and_in_silence() {
    let mut world = World::new();
    world.receive("CHANNEL_CREATE", request(310, "900", true));
    world.receive("CHANNEL_CREATE", request(305, "901", false));
    let listed = |world: &World| world.state.conversations(None).iter().map(|c| c.key.id.0).collect::<Vec<_>>();
    let waiting = |world: &World| world.state.message_requests(None).iter().map(|c| c.key.id.0).collect::<Vec<_>>();
    assert_eq!((listed(&world), waiting(&world)), (vec![DM], vec![305, 310]), "spam comes last");
    world.receive("MESSAGE_CREATE", message(700, 305, 901, json!({})));
    assert!(world.notified().is_none());
    assert_eq!(world.state.badge(ONE, None), Badge::default());
    assert!(!world.state.unread_channels().contains(&key(305)));

    let mut accepted = request(305, "901", false);
    accepted["is_message_request"] = false.into();
    world.receive("CHANNEL_UPDATE", accepted);
    assert_eq!((listed(&world), waiting(&world)), (vec![305, DM], vec![310]));
    world.receive("MESSAGE_CREATE", message(701, 305, 901, json!({})));
    assert!(world.notified().is_some());
    assert_eq!(world.state.badge(ONE, None).mentions, 1);
    world.receive("CHANNEL_DELETE", request(310, "900", true));
    assert!(waiting(&world).is_empty());
}

#[test]
fn someone_ignored_says_nothing_but_can_write() {
    let mut world = World::new();
    world.state.saved.tabs.navigate(Location::Friends);
    let relation = |ignored: bool| json!({ "id": FRIEND.to_string(), "type": 1, "user_ignored": ignored });
    world.receive("RELATIONSHIP_UPDATE", relation(true));
    assert!(world.fx.changes.contains(&Change::PrivateChannels));
    let instance = |world: &World| world.state.instance(ONE).unwrap().is_silenced(Snowflake(FRIEND));
    assert!(instance(&world));
    assert_eq!(world.state.friends(FriendList::Ignored, None).len(), 1);
    assert_eq!(world.state.friends(FriendList::All, None).len(), 1, "still a friend");
    world.receive("MESSAGE_CREATE", message(5, DM, FRIEND, json!({})));
    assert!(world.notified().is_none());
    world.receive(
        "TYPING_START",
        json!({ "channel_id": DM.to_string(), "user_id": FRIEND.to_string(), "timestamp": 1 }),
    );
    let called = json!({ "mentions": [{ "id": ME.to_string(), "username": "loic" }] });
    world.receive("MESSAGE_CREATE", message(6, GENERAL, FRIEND, called));
    assert!(world.notified().is_none());
    assert_eq!(world.state.typing(key(DM)).count(), 0);
    assert_eq!(world.state.badge(ONE, None), Badge::default());
    assert_eq!(world.state.instance(ONE).unwrap().mentions(Snowflake(GENERAL)), 1, "the one from before");

    world.receive("RELATIONSHIP_UPDATE", relation(false));
    assert!(!instance(&world) && world.state.friends(FriendList::Ignored, None).is_empty());
    assert!(world.state.badge(ONE, None).unread, "what was written meanwhile");
    // Someone who is nothing else to us.
    world.receive(
        "RELATIONSHIP_ADD",
        json!({ "id": "901", "type": 0, "user_ignored": true, "user": { "id": "901", "username": "eve" } }),
    );
    assert_eq!(world.state.friends(FriendList::Ignored, None).len(), 1);
    world.receive("RELATIONSHIP_REMOVE", json!({ "id": "901", "type": 0, "user_ignored": true }));
    assert!(world.state.friends(FriendList::Ignored, None).is_empty());
}

#[test]
fn super_reactions_are_counted_beside_the_others() {
    let mut world = World::new();
    let known = json!({ "reactions": [{ "count": 2, "me": true, "me_burst": false, "emoji": { "name": "🔥" },
        "count_details": { "normal": 2, "burst": 0 }, "burst_colors": [] }] });
    world.open(GENERAL, vec![message(1, GENERAL, FRIEND, known)]);
    let event = |user: u64, kind: u8| {
        json!({ "user_id": user.to_string(), "channel_id": GENERAL.to_string(), "message_id": nth(1),
        "emoji": { "name": "🔥" }, "type": kind, "burst_colors": ["#f0ca59", "#4c704f"] })
    };
    let reaction = |world: &World| world.window(GENERAL).get(nth(1)).unwrap().message.reactions[0].clone();
    world.receive("MESSAGE_REACTION_ADD", event(FRIEND, 1));
    world.receive("MESSAGE_REACTION_ADD", event(ME, 1));
    world.receive("MESSAGE_REACTION_ADD", event(ME, 1));
    let now = reaction(&world);
    assert_eq!((now.count, now.counts().normal, now.counts().burst), (4, 2, 2));
    assert!(now.me && now.me_burst && now.burst_colors.len() == 2);
    world.receive("MESSAGE_REACTION_REMOVE", event(ME, 1));
    let now = reaction(&world);
    assert_eq!((now.count, now.me, now.me_burst), (3, true, false));

    // Where they exist, and where they are paid for.
    let item = world.window(GENERAL).get(nth(1)).unwrap().message.clone();
    let plain = Message::default();
    assert_eq!(world.state.super_reactions(key(GENERAL), &item), Some(Ok(())));
    assert_eq!(world.state.super_reactions(key(GENERAL), &plain), None);
    let mut official = World::with(Endpoints::discord(), ready());
    assert_eq!(official.state.super_reactions(key(GENERAL), &plain), Some(Err(Locked::Nitro)));
    official.state.instances[0].me.premium_type = Some(2);
    assert_eq!(official.state.super_reactions(key(GENERAL), &plain), Some(Ok(())));
}

#[test]
fn what_people_show_with_their_name() {
    let mut start = ready();
    let worn = json!({
        "primary_guild": { "identity_guild_id": GUILD.to_string(), "identity_enabled": true, "tag": "RUST", "badge": "b1" },
        "avatar_decoration_data": { "asset": "a_ring", "sku_id": "1" },
        "collectibles": { "nameplate": { "asset": "nameplates/x/", "palette": "sky" } },
    });
    for (field, value) in worn.as_object().unwrap() {
        start["users"][0][field] = value.clone();
    }
    start["guilds"][0]["properties"]["profile"] = json!({ "tag": "RUST", "badge": "b1" });
    start["guilds"][0]["roles"][2]["colors"] =
        json!({ "primary_color": 7, "secondary_color": 9, "tertiary_color": null });
    start["merged_members"][0].as_array_mut().unwrap().push(json!({ "user_id": FRIEND.to_string(), "roles": ["21"],
        "avatar_decoration_data": { "asset": "here" } }));
    let world = World::with(server(), start);
    let instance = world.state.instance(ONE).unwrap();
    // As an old message tells her, without any of it.
    let ana: User = serde_json::from_value(json!({ "id": FRIEND.to_string(), "username": "ana" })).unwrap();
    let tag = instance.guild_tag(&ana).unwrap();
    assert_eq!((tag.tag.as_str(), tag.name.as_deref(), tag.guild), ("RUST", Some("Rust FR"), key(GUILD)));
    assert_eq!(instance.own_tags(), [tag]);
    assert_eq!(instance.avatar_decoration(None, &ana).unwrap().asset, "a_ring");
    assert_eq!(instance.avatar_decoration(Some(Snowflake(GUILD)), &ana).unwrap().asset, "here");
    assert_eq!(instance.nameplate(Some(Snowflake(GUILD)), &ana).unwrap().palette, "sky");
    let gradient = world.state.name_gradient(key(GENERAL), Snowflake(FRIEND)).unwrap();
    assert_eq!((gradient.primary_color, gradient.secondary_color), (7, Some(9)));
    assert_eq!(world.state.name_color(key(GENERAL), Snowflake(FRIEND)), Some(7));
    assert!(instance.guild_tag(&instance.me).is_none() && instance.avatar_decoration(None, &instance.me).is_none());
}
