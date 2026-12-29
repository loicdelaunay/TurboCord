//! Several applications and the real server, on this computer.

use aws_lc_rs::hmac;
use serde_json::json;
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use turbocord_core::{
    ChangeReceiver, Core, CoreConfig, Error, InstanceId, Key, Location, LoginStep, MemoryStore, NoHooks, Notice,
    Outgoing, PaneId, RailEntry, RailFolder, State,
    client::{
        self, AuditQuery, GuildEdit, ImageData, MemberEdit, MemberOrder, MemberQuery, MfaMethod, NewInstanceInvite,
        NewThread, OwnMemberEdit, Password, ScheduledEventEdit, SettingsEdit, WebhookEdit, auth,
    },
    clock,
    state::{Connection, RailItem},
};
use turbocord_model::{ChannelKind, Snowflake, audit};
use turbocord_server::{Server, admin::Admin, config::Config};

const PASSWORD: &str = "correct horse battery";
/// The smallest PNG there is.
const PIXEL: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 58, 126, 155,
    85, 0, 0, 0, 10, 73, 68, 65, 84, 120, 156, 99, 104, 0, 0, 0, 130, 0, 129, 119, 205, 114, 182, 0, 0, 0, 0, 73, 69,
    78, 68, 174, 66, 96, 130,
];

struct World {
    admin: Admin,
    address: String,
    guild: Snowflake,
    dir: tempfile::TempDir,
}

struct Device {
    core: Core,
    changes: ChangeReceiver,
    id: InstanceId,
}

impl World {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("server");
        let config = Config { data_dir, bind: Some("127.0.0.1:0".parse().unwrap()), ..Default::default() };
        let server = Server::bind(config).unwrap();
        let (admin, address) = (server.admin(), server.address().to_string());
        tokio::spawn(server.run(std::future::pending()));
        let owner = admin.add_user("alice", PASSWORD, true).unwrap();
        let guild = admin.create_guild(owner, "Home").unwrap();
        Self { admin, address, guild, dir }
    }

    async fn open(&self, name: &str) -> (Core, ChangeReceiver) {
        let mut config = CoreConfig::new(self.dir.path().join(name), "en-US");
        config.runtime = Some(tokio::runtime::Handle::current());
        config.secrets = Arc::new(MemoryStore::default());
        Core::start(config, Arc::new(NoHooks)).await.unwrap()
    }

    /// Someone new, who joins the guild.
    async fn guest(&self, name: &str) -> Device {
        let (core, changes) = self.open(name).await;
        let invite = self.admin.invite(1, 60, Some(self.guild)).unwrap();
        let endpoints = core.discover(&self.address).await.unwrap();
        assert!(endpoints.quirks.cdn_resize, "recognized as one that resizes pictures");
        let registration = auth::Registration {
            username: name.into(),
            password: Password::new(PASSWORD),
            email: None,
            invite: Some(invite),
            date_of_birth: None,
            consent: true,
        };
        let id = core.log_in(endpoints).unwrap().register(registration).await.unwrap();
        Device { core, changes, id }.ready().await
    }

    async fn device(&self, user: &str, name: &str) -> Device {
        let (core, changes) = self.open(name).await;
        let endpoints = core.discover(&self.address).await.unwrap();
        let step = core.log_in(endpoints).unwrap().password(user, PASSWORD).await.unwrap();
        let LoginStep::Done(id) = step else { panic!("{step:?}") };
        Device { core, changes, id }.ready().await
    }
}

impl Device {
    async fn ready(self) -> Self {
        let id = self.id;
        self.until("ready", |s| s.instance(id).is_some_and(|i| i.ready && !i.guilds.is_empty())).await;
        self
    }

    fn key(&self, id: Snowflake) -> Key {
        Key::new(self.id, id)
    }

    fn me(&self) -> Snowflake {
        self.core.read(|s| s.instance(self.id).unwrap().me.id)
    }

    async fn until(&self, what: &str, check: impl Fn(&State) -> bool) {
        for _ in 0..1000 {
            if self.core.read(&check) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("never happened: {what}");
    }

    /// Opens the first channel of the guild.
    async fn enter(&self, guild: Snowflake) -> Key {
        self.core.go_to_guild(self.key(guild));
        let channel = self.core.read(|s| s.shown_channel()).expect("a channel");
        self.until("history", |s| s.messages(channel).is_some_and(|w| w.ready)).await;
        // What the interface says once the end is on screen.
        self.core.view(|v| v.set_at_bottom(PaneId(0), true));
        channel
    }
}

#[tokio::test]
async fn running_a_guild() {
    let world = World::start();
    let (alice, bob) = (world.device("alice", "a").await, world.guest("bob").await);
    let (ga, gb) = (alice.key(world.guild), bob.key(world.guild));
    let channel = alice.enter(world.guild).await;
    let seen = bob.enter(world.guild).await;

    // A webhook, used by something that only knows its address.
    let picture = ImageData::new(PIXEL).unwrap();
    let hook = alice.core.create_webhook(channel, "CI".into(), Some(picture.clone())).await.unwrap();
    let edit = WebhookEdit { name: Some("Builds".into()), ..Default::default() };
    alice.core.edit_webhook(alice.key(hook.id), edit).await.unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let body = json!({ "content": "", "embeds": [{ "title": "Broken", "footer": { "text": "main" } }] });
    let sent = http.post(hook.url.unwrap()).json(&body).send().await.unwrap();
    assert_eq!(sent.status(), 204);
    bob.until("the message of the webhook", |s| {
        s.messages(seen).unwrap().iter().any(|i| {
            let m = &i.message;
            m.author.username == "Builds" && m.author.avatar.is_some() && m.embeds[0].title.as_deref() == Some("Broken")
        })
    })
    .await;
    alice.core.delete_webhook(alice.key(hook.id)).await.unwrap();
    assert!(alice.core.guild_webhooks(ga).await.unwrap().is_empty());
    assert!(bob.core.guild_webhooks(gb).await.is_err());

    // An event.
    let party = ScheduledEventEdit {
        name: Some("Party".into()),
        entity_type: Some(3),
        location: Some("Garden".into()),
        scheduled_start_time: Some(clock::to_iso(clock::now_ms() + 3_600_000)),
        scheduled_end_time: Some(Some(clock::to_iso(clock::now_ms() + 7_200_000))),
        ..Default::default()
    };
    let event = alice.core.create_scheduled_event(ga, party).await.unwrap();
    let events = |s: &State, guild: Key| s.guild(guild).unwrap().info.guild_scheduled_events.clone();
    bob.until("the event", |s| events(s, gb).len() == 1).await;
    bob.core.follow_scheduled_event(gb, event.id, true).await.unwrap();
    alice.until("an interested person", |s| events(s, ga).first().is_some_and(|e| e.user_count == 2)).await;
    assert_eq!(bob.core.followed_scheduled_events(gb).await.unwrap(), [event.id]);
    assert_eq!(alice.core.scheduled_event_users(ga, event.id, None).await.unwrap().len(), 2);
    let cancel = ScheduledEventEdit { status: Some(4), ..Default::default() };
    alice.core.edit_scheduled_event(ga, event.id, cancel).await.unwrap();
    bob.until("no more event", |s| events(s, gb).is_empty()).await;

    // A face for this guild only.
    let edit = OwnMemberEdit { avatar: Some(Some(picture)), nick: Some(Some("Bobby".into())) };
    let member = bob.core.edit_own_member(gb, edit).await.unwrap();
    assert!(member.avatar.is_some() && member.nick.as_deref() == Some("Bobby"));

    // Threads: written in, left, brought back by someone else.
    let thread = NewThread {
        name: "side".into(),
        kind: ChannelKind::PublicThread,
        auto_archive_duration: None,
        invitable: None,
    };
    let thread = bob.core.create_thread(seen, thread).await.unwrap().id;
    let follows = |s: &State, d: &Device| s.instance(d.id).unwrap().follows(thread);
    alice.until("the thread", |s| s.channel(alice.key(thread)).is_some()).await;
    assert!(!alice.core.read(|s| follows(s, &alice)));
    alice.core.send(alice.key(thread), Outgoing::text("hi")).await.unwrap();
    alice.until("in the thread", |s| follows(s, &alice)).await;
    alice.core.leave_thread(alice.key(thread)).await.unwrap();
    assert_eq!(bob.core.thread_members(bob.key(thread)).await.unwrap().len(), 1);
    bob.core.add_thread_member(bob.key(thread), alice.me()).await.unwrap();
    alice.until("back in the thread", |s| follows(s, &alice)).await;

    // Moderation, and what remains of it.
    let mut spam = Vec::new();
    for text in ["one", "two"] {
        spam.push(bob.core.send(seen, Outgoing::text(text)).await.unwrap());
    }
    alice.core.delete_messages(channel, spam.clone()).await.unwrap();
    bob.until("messages deleted", |s| spam.iter().all(|id| s.message(seen, *id).is_none())).await;
    let quiet = MemberEdit {
        communication_disabled_until: Some(Some(clock::to_iso(clock::now_ms() + 60_000))),
        ..Default::default()
    };
    alice.core.edit_member(ga, bob.me(), quiet, "too loud".into()).await.unwrap();
    alice.core.kick(ga, bob.me(), "é à".into()).await.unwrap();
    bob.until("kicked", |s| s.instance(bob.id).unwrap().guilds.is_empty()).await;
    let log = alice.core.audit_log(ga, AuditQuery::default()).await.unwrap();
    let entry = |action: u32| log.audit_log_entries.iter().find(|e| e.action_type == action).expect("an entry");
    assert_eq!(entry(audit::MEMBER_KICK).reason.as_deref(), Some("é à"));
    assert_eq!(entry(audit::MEMBER_KICK).target_id, Some(bob.me().to_string()));
    let changed = log.audit_log_entries.iter().find(|e| e.reason.as_deref() == Some("too loud")).unwrap();
    assert_eq!(changed.changes[0]["key"], "communication_disabled_until");
    let actions: BTreeSet<_> = log.audit_log_entries.iter().map(|e| e.action_type).collect();
    let expected = [
        audit::MEMBER_KICK,
        audit::MEMBER_UPDATE,
        audit::WEBHOOK_CREATE,
        audit::WEBHOOK_UPDATE,
        audit::WEBHOOK_DELETE,
        audit::MESSAGE_BULK_DELETE,
        audit::EVENT_CREATE,
        audit::EVENT_UPDATE,
    ];
    assert_eq!(actions, BTreeSet::from(expected));
    assert!(log.users.iter().any(|u| u.username == "bob"));
}

#[tokio::test]
async fn two_devices_of_one_account() {
    let world = World::start();
    let (desk, laptop, bob) =
        (world.device("alice", "desk").await, world.device("alice", "laptop").await, world.guest("bob").await);
    let (channel, other) = (desk.enter(world.guild).await, bob.enter(world.guild).await);
    let away = laptop.key(channel.id);

    // Muted there for a moment, and lifted by itself everywhere.
    let muted = |s: &State| s.instance(laptop.id).unwrap().channel_settings(channel.id).muted;
    desk.core.mute(channel, Some(Duration::from_millis(700))).await.unwrap();
    laptop.until("muted from the desk", |s| muted(s) && s.muted_until(away).is_some()).await;
    laptop.until("no longer muted", |s| !muted(s)).await;

    let first = bob.core.send(other, Outgoing::text("read me")).await.unwrap();
    let unread = |s: &State| s.instance(laptop.id).unwrap().is_unread(channel.id);
    laptop.until("read at the desk", |s| s.channel(away).unwrap().last_message_id == Some(first) && !unread(s)).await;
    desk.core.mark_unread(channel, first).await.unwrap();
    laptop.until("unread again", unread).await;

    let folder = RailFolder { id: 9, name: Some("Mine".into()), guilds: vec![world.guild], ..RailFolder::default() };
    desk.core.edit_rail(desk.id, |rail| *rail = vec![RailEntry::Folder(folder)]);
    let named = |s: &State| matches!(&s.rail()[0].items[..], [RailItem::Folder { folder, .. }] if folder.id == 9);
    laptop.until("the folder", named).await;
    desk.until("kept by the account", |s| s.saved.rail.iter().all(|r| !r.custom)).await;
    desk.core.set_status(desk.id, turbocord_model::Status::Dnd, None).await.unwrap();
    laptop
        .until("the status", |s| s.instance(laptop.id).unwrap().account.status == Some(turbocord_model::Status::Dnd))
        .await;
}

#[tokio::test]
async fn everything_read_here_is_read_on_the_other_device() {
    let world = World::start();
    let (desk, laptop, bob) =
        (world.device("alice", "desk").await, world.device("alice", "laptop").await, world.guest("bob").await);
    let general = bob.enter(world.guild).await;
    let private = bob.core.open_private_channel(bob.id, vec![desk.me()]).await.unwrap();
    for channel in [general, private] {
        bob.core.send(channel, Outgoing::text("read me")).await.unwrap();
    }
    let unread = |device: &Device| {
        let id = device.id;
        move |s: &State| [general, private].map(|c| s.instance(id).is_some_and(|i| i.is_unread(c.id)))
    };
    laptop.until("two unread", |s| unread(&laptop)(s) == [true; 2]).await;
    desk.until("two unread", |s| unread(&desk)(s) == [true; 2]).await;
    let core = desk.core.clone();
    tokio::spawn(async move { core.read_everything(Duration::from_secs(60)).await });
    desk.until("read at the desk", |s| unread(&desk)(s) == [false; 2]).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    laptop.core.read(|s| assert_eq!(unread(&laptop)(s), [true; 2], "still time to undo"));
    // Closing tells it at once.
    desk.core.shutdown().await;
    laptop.until("read everywhere", |s| unread(&laptop)(s) == [false; 2]).await;
}

#[tokio::test]
async fn names_within_a_group() {
    let world = World::start();
    let alice = world.device("alice", "a").await;
    let (bob, carol) = (world.guest("bob").await, world.guest("carol").await);
    for guest in [&bob, &carol] {
        guest.core.request_friend(guest.id, "alice".into()).await.unwrap();
        alice.core.add_friend(alice.key(guest.me())).await.unwrap();
    }
    let group = alice.core.open_private_channel(alice.id, vec![bob.me(), carol.me()]).await.unwrap();
    alice.core.set_group_nick(group, bob.me(), Some("Captain".into())).await.unwrap();
    let (there, who) = (carol.key(group.id), carol.key(bob.me()));
    carol.until("the nickname", |s| s.user(who).is_some_and(|u| s.display_name(there, u) == "Captain")).await;
}

fn totp(secret: &str) -> String {
    let mut bits = String::new();
    for c in secret.bytes() {
        let value = if c.is_ascii_uppercase() { c - b'A' } else { c - b'2' + 26 };
        bits += &format!("{value:05b}");
    }
    let bytes: Vec<_> =
        bits.as_bytes().as_chunks::<8>().0.iter().map(|b| b.iter().fold(0, |n, c| n << 1 | (c - b'0'))).collect();
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &bytes);
    let tag = hmac::sign(&key, &(clock::now_ms() / 30_000).to_be_bytes());
    let at = usize::from(tag.as_ref()[19] & 15);
    let number = u32::from_be_bytes(tag.as_ref()[at..at + 4].try_into().unwrap()) & 0x7fff_ffff;
    format!("{:06}", number % 1_000_000)
}

#[tokio::test]
async fn protecting_and_leaving_an_account() {
    let world = World::start();
    let (mut desk, mut laptop) = (world.device("alice", "desk").await, world.device("alice", "laptop").await);
    let secret = auth::totp_secret().unwrap();
    assert!(auth::totp_address("My chat", "alice", &secret).starts_with("otpauth://totp/My%20chat:alice?secret="));
    let password = || Password::new(PASSWORD);
    let wrong = desk.core.enable_totp(desk.id, password(), secret.clone(), "000000".into()).await;
    assert!(matches!(wrong, Err(Error::Client(e)) if e.api_code() == 60008));
    let codes = desk.core.enable_totp(desk.id, password(), secret.clone(), totp(&secret)).await.unwrap();

    // The other device has to log in again, this one stays.
    laptop.until("signed out", |s| s.instance(laptop.id).unwrap().connection == Connection::LoggedOut).await;
    let notices = laptop.changes.recv().await.unwrap().notices;
    assert!(notices.contains(&Notice::LoginExpired(laptop.id)));
    desk.until("protected", |s| s.instance(desk.id).unwrap().me.mfa_enabled == Some(true)).await;
    assert!(desk.core.read(|s| s.instance(desk.id).unwrap().connection == Connection::Online));
    assert!(desk.changes.try_recv().unwrap().notices.is_empty());

    let session = laptop.core.log_in(laptop.core.discover(&world.address).await.unwrap()).unwrap();
    let LoginStep::MfaRequired(pending) = session.password("alice", PASSWORD).await.unwrap() else { panic!() };
    assert_eq!(pending.methods, [MfaMethod::Totp, MfaMethod::Backup]);
    assert!(session.verify(pending.clone(), MfaMethod::Totp, "123456").await.is_err());
    let id = session.verify(pending, MfaMethod::Backup, &codes[0].code).await.unwrap();
    assert_eq!(id, laptop.id, "the same account");
    laptop.until("back", |s| s.instance(id).unwrap().connection == Connection::Online).await;

    // Deleting a guild asks for the second factor, once.
    let guild = desk.key(world.guild);
    let Err(Error::Client(client::Error::MfaRequired(challenge))) = desk.core.delete_guild(guild).await else {
        panic!("not asked")
    };
    desk.core.verify_mfa(desk.id, challenge, MfaMethod::Backup, codes[1].code.clone()).await.unwrap();
    desk.core.delete_guild(guild).await.unwrap();
    laptop.until("no guild", |s| s.instance(id).unwrap().guilds.is_empty()).await;
    desk.core.disable_totp(desk.id).await.unwrap();
    desk.until("not protected", |s| s.instance(desk.id).unwrap().me.mfa_enabled == Some(false)).await;

    // The connection made with the first token is still this one's.
    desk.core.go(Location::Friends);
    desk.core.delete_account(desk.id, password()).await.unwrap();
    assert!(desk.core.read(|s| s.instances.is_empty()));
    let session = laptop.core.log_in(laptop.core.discover(&world.address).await.unwrap()).unwrap();
    assert!(session.password("alice", PASSWORD).await.is_err());
}

/// What the screens of settings ask a server for.
#[tokio::test]
async fn servers_are_found_and_managed() {
    let world = World::start();
    let alice = world.device("alice", "alice").await;
    let bob = world.guest("bob").await;

    let club = alice.core.create_guild(alice.id, "Bike club".into(), None).await.unwrap().id;
    assert!(bob.core.discover_guilds(bob.id, String::new(), 0).await.unwrap().guilds.is_empty());
    assert!(matches!(bob.core.join_guild(bob.key(club)).await, Err(Error::Client(client::Error::Api { .. }))));
    let listed = GuildEdit { features: Some(vec!["DISCOVERABLE".into()]), ..Default::default() };
    alice.core.edit_guild(alice.key(club), listed).await.unwrap();
    let found = bob.core.discover_guilds(bob.id, "bike".into(), 0).await.unwrap().guilds;
    assert_eq!(found.iter().map(|g| g.id).collect::<Vec<_>>(), [club]);
    bob.core.join_guild(bob.key(club)).await.unwrap();
    bob.until("the guild", |s| s.guild(bob.key(club)).is_some()).await;

    let oldest = MemberQuery { order: MemberOrder::FirstJoined, ..Default::default() };
    let page = alice.core.browse_members(alice.key(club), oldest).await.unwrap();
    let ids: Vec<_> = page.members.iter().filter_map(|m| m.id()).collect();
    assert_eq!((ids, page.total), (vec![alice.me(), bob.me()], Some(2)));
    let named = MemberQuery { name: "BOB".into(), ..Default::default() };
    assert_eq!(alice.core.browse_members(alice.key(club), named).await.unwrap().members.len(), 1);

    // Only administrators let new people in.
    let invite = NewInstanceInvite::default();
    assert!(bob.core.create_instance_invite(bob.id, invite.clone()).await.is_err());
    let code = alice.core.create_instance_invite(alice.id, invite).await.unwrap().code;
    assert!(alice.core.instance_invites(alice.id).await.unwrap().iter().any(|i| i.code == code));

    let closed = SettingsEdit { restricted_guilds: Some(vec![club, world.guild]), ..Default::default() };
    bob.core.edit_privacy(bob.id, closed).await.unwrap();
    let refused = alice.core.open_private_channel(alice.id, vec![bob.me()]).await.unwrap_err();
    assert!(matches!(&refused, Error::Client(e) if e.api_code() == 50007), "{refused:?}");

    let elsewhere = world.device("bob", "second").await;
    let sessions = bob.core.login_sessions(bob.id).await.unwrap();
    let others: Vec<_> = sessions.iter().filter(|s| !s.current).map(|s| s.id.clone()).collect();
    assert_eq!((sessions.len(), others.len()), (2, 1));
    bob.core.end_login_sessions(bob.id, others, Password::new(PASSWORD)).await.unwrap();
    elsewhere.until("logged out", |s| s.instance(elsewhere.id).unwrap().connection == Connection::LoggedOut).await;
}
