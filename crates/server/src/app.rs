//! Shared state, and the two ways of using the database: `read` and `write`.

use crate::{
    config::{Config, Urls},
    db::Db,
    error::{Error, Result},
    gateway::session::Packet,
    guild::GuildState,
    hub::{Audience, Hub},
    id::Ids,
    limit::Limiter,
    media::Cache,
    mfa::Signer,
    store::{self, RowExt, Sql, ToDb},
    voice::{self, Voice},
};
use anyhow::Context;
use rusqlite::{Connection, TransactionBehavior};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashMap},
    ops::Deref,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use turbocord_model::*;

/// Messages sent lately, by author, channel and nonce: whoever got no answer sends
/// again, and must not write twice.
#[derive(Default)]
pub struct Sent(parking_lot::Mutex<HashMap<Sending, (Snowflake, Instant)>>);

type Sending = (Snowflake, Snowflake, String);

impl Sent {
    const KEPT: Duration = Duration::from_secs(300);
    const MAX: usize = 20_000;

    /// The message may be gone since, or never have been saved.
    pub fn find(&self, author: Snowflake, channel: Snowflake, nonce: &str) -> Option<Snowflake> {
        let sent = self.0.lock();
        sent.get(&(author, channel, nonce.to_owned())).filter(|(_, at)| at.elapsed() < Self::KEPT).map(|(id, _)| *id)
    }

    pub fn remember(&self, author: Snowflake, channel: Snowflake, nonce: String, id: Snowflake) {
        let mut sent = self.0.lock();
        if sent.len() >= Self::MAX {
            sent.retain(|_, (_, at)| at.elapsed() < Self::KEPT);
            if sent.len() >= Self::MAX {
                sent.clear();
            }
        }
        sent.insert((author, channel, nonce), (id, Instant::now()));
    }
}

pub struct App {
    pub config: Config,
    pub urls: Urls,
    pub db: Db,
    pub hub: Hub,
    pub ids: Ids,
    pub limits: Limiter,
    pub sent: Sent,
    pub signer: Signer,
    pub cache: Cache,
    /// Password hashing needs 19 MiB each time: a burst of logins must not
    /// become a burst of memory.
    pub hashing: Semaphore,
    /// Same for decoding images, one at a time. The permit goes with the work, which
    /// does not stop when the client that asked for it leaves.
    pub imaging: Arc<Semaphore>,
    /// Guilds whose member list is about to be recomputed.
    pub stale_lists: parking_lot::Mutex<BTreeSet<Snowflake>>,
    pub voice: Voice,
}

impl App {
    pub fn open(config: Config, urls: Urls, worker: u8, voice: Voice) -> anyhow::Result<Self> {
        std::fs::create_dir_all(config.files())
            .with_context(|| format!("cannot create {}", config.files().display()))?;
        restrict(&config.data_dir)?;
        let db = Db::open(&config.database())?;
        let last = db.reader().value::<i64>(
            "SELECT max((SELECT coalesce(max(id), 0) FROM messages), (SELECT coalesce(max(id), 0) FROM channels),
                        (SELECT coalesce(max(id), 0) FROM users), (SELECT coalesce(max(id), 0) FROM sessions),
                        (SELECT coalesce(max(id), 0) FROM roles))",
            [],
        )?;
        Ok(Self {
            cache: Cache::open(config.cache())?,
            db,
            urls,
            hub: Hub::default(),
            ids: Ids::new(worker, Snowflake(last as u64)),
            limits: Limiter::default(),
            sent: Sent::default(),
            signer: Signer::default(),
            hashing: Semaphore::new(2),
            imaging: Arc::new(Semaphore::new(1)),
            stale_lists: Default::default(),
            voice,
            config,
        })
    }

    pub async fn read<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&Ctx) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let app = self.clone();
        tokio::task::spawn_blocking(move || {
            let conn = app.db.reader();
            // One snapshot for the whole request.
            let tx = conn.unchecked_transaction()?;
            f(&Ctx { app: &app, conn: &tx })
        })
        .await?
    }

    pub async fn write<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&mut Tx) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let app = self.clone();
        tokio::task::spawn_blocking(move || app.write_now(f)).await?
    }

    /// Runs `f` in a transaction, then publishes its events, in that order and
    /// before any other change can be made.
    pub fn write_now<T>(self: &Arc<Self>, f: impl FnOnce(&mut Tx) -> Result<T>) -> Result<T> {
        let mut conn = self.db.writer();
        let transaction = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut tx = Tx { ctx: Ctx { app: self, conn: &transaction }, effects: Effects::default() };
        let out = f(&mut tx)?;
        let effects = tx.effects;
        let mut reloaded = Vec::with_capacity(effects.guilds.len());
        for id in effects.guilds {
            reloaded.push((id, GuildState::load(&transaction, id)?.map(Arc::new)));
        }
        transaction.commit()?;

        let cx = Ctx { app: self, conn: &conn };
        let changed: Vec<_> = reloaded.iter().map(|(id, _)| *id).collect();
        for (id, state) in reloaded {
            for revealed in self.hub.replace_guild(id, state)? {
                voice::states::reveal(&cx, revealed.user, &revealed.hidden, false)?;
                let Some(guild) = self.hub.guild(id).filter(|_| !revealed.channels.is_empty()) else { continue };
                voice::states::reveal(&cx, revealed.user, &revealed.channels, true)?;
                let threads = cx.active_threads(&guild, revealed.user, Some(&revealed.channels))?;
                let members = Some(threads.iter().filter_map(|t| t.member.as_deref().cloned()).collect());
                let sync =
                    gateway::ThreadListSync { guild_id: id, channel_ids: Some(revealed.channels), threads, members };
                self.hub.publish(&Audience::user(revealed.user), &Packet::new("THREAD_LIST_SYNC", &sync)?);
            }
            self.refresh_lists(id);
        }
        for user in effects.friends {
            self.hub.set_friends(user, store::friends(&conn, user)?);
        }
        for (audience, packet) in effects.events {
            self.hub.publish(&audience, &packet);
        }
        // Whoever has to leave a call was first told why: a permission, a channel or a guild less.
        for id in changed {
            voice::states::review(&cx, id)?;
        }
        for change in effects.voices {
            voice::states::apply(&cx, change)?;
        }
        drop(conn);
        for file in effects.files {
            if let Err(e) = std::fs::remove_file(&file)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("cannot delete {}: {e}", file.display());
            }
        }
        Ok(out)
    }

    /// Where the content of an attachment lives. `blob` is always one of ours.
    pub fn blob_path(&self, blob: &str) -> PathBuf {
        self.config.files().join(blob.get(..2).unwrap_or("_")).join(blob)
    }
}

/// Only the owner may read what is in `dir`.
#[cfg(unix)]
pub fn restrict(dir: &std::path::Path) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .with_context(|| format!("cannot make {} private", dir.display()))
}
#[cfg(not(unix))]
pub fn restrict(_: &std::path::Path) -> anyhow::Result<()> {
    Ok(())
}

/// A database connection with what is needed to check permissions.
pub struct Ctx<'a> {
    pub app: &'a Arc<App>,
    conn: &'a Connection,
}

impl Deref for Ctx<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn
    }
}

/// A channel the user was found allowed to see.
pub struct Access {
    pub channel: Channel,
    /// In this channel. Sending is checked with `SEND_MESSAGES`, in threads too.
    pub perms: Permissions,
    /// Absent from a conversation.
    pub guild: Option<Arc<GuildState>>,
    /// The people of a conversation or of a private thread.
    pub people: Vec<Snowflake>,
}

const IN_CONVERSATIONS: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::SEND_MESSAGES)
    .union(Permissions::READ_MESSAGE_HISTORY)
    .union(Permissions::ATTACH_FILES)
    .union(Permissions::EMBED_LINKS)
    .union(Permissions::ADD_REACTIONS)
    .union(Permissions::USE_EXTERNAL_EMOJIS)
    .union(Permissions::USE_EXTERNAL_STICKERS)
    .union(Permissions::SEND_VOICE_MESSAGES)
    .union(Permissions::SEND_POLLS);

impl Access {
    pub fn can(&self, perms: Permissions) -> bool {
        self.perms.contains(perms)
    }

    pub fn require(&self, perms: Permissions) -> Result<()> {
        if self.can(perms) { Ok(()) } else { Err(Error::MISSING_PERMISSIONS) }
    }

    pub fn refuse_timed_out(&self, user: Snowflake) -> Result<()> {
        let timed_out = self.guild.as_ref().is_some_and(|g| g.is_timed_out(user));
        if timed_out { Err(Error::MISSING_PERMISSIONS) } else { Ok(()) }
    }

    pub fn audience(&self) -> Audience {
        match &self.guild {
            None => Audience::Users(self.people.clone()),
            Some(guild) => Audience::Channel {
                guild: guild.id,
                channel: self.anchor(),
                only: (self.channel.kind == ChannelKind::PrivateThread).then(|| self.people.clone()),
            },
        }
    }

    /// The channel whose overwrites apply.
    pub fn anchor(&self) -> Snowflake {
        self.channel.parent_id.filter(|_| self.channel.kind.is_thread()).unwrap_or(self.channel.id)
    }

    pub fn guild(&self) -> Result<&Arc<GuildState>> {
        self.guild.as_ref().ok_or(Error::CANNOT_RUN_ON_DM)
    }
}

impl Ctx<'_> {
    pub fn guild(&self, id: Snowflake) -> Result<Arc<GuildState>> {
        match self.app.hub.guild(id) {
            Some(g) => Ok(g),
            None => GuildState::load(self, id)?.map(Arc::new).ok_or(Error::UNKNOWN_GUILD),
        }
    }

    /// The guild, for one of its members. Others are told it does not exist.
    pub fn guild_of(&self, user: Snowflake, id: Snowflake) -> Result<Arc<GuildState>> {
        self.guild(id).and_then(|g| if g.members.contains_key(&user) { Ok(g) } else { Err(Error::UNKNOWN_GUILD) })
    }

    pub fn guild_with(&self, user: Snowflake, id: Snowflake, perms: Permissions) -> Result<Arc<GuildState>> {
        let guild = self.guild_of(user, id)?;
        if guild.permissions(user).contains(perms) { Ok(guild) } else { Err(Error::MISSING_PERMISSIONS) }
    }

    /// The channel, if the user may see it. A hidden channel is
    /// indistinguishable from one that does not exist.
    pub fn access(&self, user: Snowflake, id: Snowflake) -> Result<Access> {
        let channel = store::channel(self, id)?.ok_or(Error::UNKNOWN_CHANNEL)?;
        let Some(guild_id) = channel.guild_id else {
            let people = store::recipients(self, id)?;
            if !people.contains(&user) {
                return Err(Error::UNKNOWN_CHANNEL);
            }
            return Ok(Access { channel, perms: IN_CONVERSATIONS, guild: None, people });
        };
        let guild = self.guild(guild_id)?;
        let private = channel.kind == ChannelKind::PrivateThread;
        let people = if private { store::thread_members(self, id)? } else { Vec::new() };
        let mut access = Access { channel, perms: Permissions::empty(), guild: None, people };
        access.perms = guild.channel_permissions(user, access.anchor());
        let outsider = private && !access.people.contains(&user) && !access.can(Permissions::MANAGE_THREADS);
        if !access.can(Permissions::VIEW_CHANNEL) || outsider {
            return Err(Error::UNKNOWN_CHANNEL);
        }
        if access.channel.kind.is_thread() {
            let may_send = access.can(Permissions::SEND_MESSAGES_IN_THREADS);
            access.perms.set(Permissions::SEND_MESSAGES, may_send);
        }
        access.guild = Some(guild);
        Ok(access)
    }

    pub fn access_with(&self, user: Snowflake, id: Snowflake, perms: Permissions) -> Result<Access> {
        let access = self.access(user, id)?;
        access.require(perms)?;
        Ok(access)
    }

    /// In a conversation of two, refuses what would still reach the other once either
    /// blocked the other.
    pub fn refuse_blocked(&self, user: Snowflake, access: &Access) -> Result<()> {
        let other = access.people.iter().find(|u| **u != user).filter(|_| access.channel.kind == ChannelKind::Dm);
        match other {
            Some(other) if store::blocked(self, user, *other)? => Err(Error::CANNOT_MESSAGE_USER),
            _ => Ok(()),
        }
    }

    /// In a conversation of two, refuses what nobody would receive.
    pub fn refuse_deleted(&self, user: Snowflake, access: &Access) -> Result<()> {
        let other = access.people.iter().find(|u| **u != user).filter(|_| access.channel.kind == ChannelKind::Dm);
        match other {
            Some(other) if store::is_deleted(self, *other)? => Err(Error::CANNOT_MESSAGE_USER),
            _ => Ok(()),
        }
    }

    /// Whether `viewer` has a reason to know about `user`: themself, a friend,
    /// someone who asked to be, a shared guild or conversation. Having asked
    /// them is no reason.
    pub fn knows(&self, viewer: Snowflake, user: Snowflake) -> Result<bool> {
        Ok(viewer == user
            || store::relationship(self, viewer, user)?.is_some_and(|r| r.kind != RelationshipKind::Outgoing)
            || store::share_a_guild(self, viewer, user)?
            || self.exists(
                "SELECT 1 FROM recipients a JOIN recipients b USING (channel_id) WHERE a.user_id = ? AND b.user_id = ?",
                [viewer.db(), user.db()],
            )?)
    }

    /// Threads in progress that `user` may see, under `parents` or anywhere.
    pub fn active_threads(
        &self,
        guild: &GuildState,
        user: Snowflake,
        parents: Option<&[Snowflake]>,
    ) -> anyhow::Result<Vec<Channel>> {
        let mut threads = store::channels(
            self,
            "c.guild_id = ?1 AND c.kind IN (10, 11, 12) AND c.archived = 0 AND (c.kind <> 12 OR EXISTS
                (SELECT 1 FROM thread_members WHERE channel_id = c.id AND user_id = ?2))
             ORDER BY coalesce(c.last_message_id, c.id) DESC LIMIT 1000",
            [guild.id.db(), user.db()],
        )?;
        let sql = "SELECT t.channel_id, t.joined_at FROM thread_members t JOIN channels c ON c.id = t.channel_id
                   WHERE t.user_id = ? AND c.guild_id = ?";
        let joined: HashMap<Snowflake, Option<String>> =
            self.all(sql, [user.db(), guild.id.db()], |r| Ok((r.id(0)?, r.date(1)?)))?.into_iter().collect();
        for thread in &mut threads {
            thread.member = joined.get(&thread.id).map(|since| {
                Box::new(ThreadMember {
                    id: Some(thread.id),
                    user_id: Some(user),
                    join_timestamp: since.clone(),
                    ..Default::default()
                })
            });
        }
        threads.retain(|t| {
            let parent = t.parent_id.unwrap_or_default();
            t.thread_metadata.as_ref().is_some_and(|m| !m.archived)
                && parents.is_none_or(|p| p.contains(&parent))
                && guild.channel_permissions(user, parent).contains(Permissions::VIEW_CHANNEL)
        });
        Ok(threads)
    }
}

#[derive(Default)]
struct Effects {
    guilds: BTreeSet<Snowflake>,
    friends: BTreeSet<Snowflake>,
    events: Vec<(Audience, Arc<Packet>)>,
    files: Vec<PathBuf>,
    voices: Vec<voice::states::Change>,
}

/// A write in progress. Its effects only happen if it succeeds.
pub struct Tx<'a> {
    ctx: Ctx<'a>,
    effects: Effects,
}

impl<'a> Deref for Tx<'a> {
    type Target = Ctx<'a>;
    fn deref(&self) -> &Ctx<'a> {
        &self.ctx
    }
}

impl Tx<'_> {
    pub fn emit(&mut self, audience: Audience, name: &'static str, data: &impl Serialize) -> Result<()> {
        self.effects.events.push((audience, Packet::new(name, data)?));
        Ok(())
    }

    /// Something that decides permissions changed: reload the guild. Channels
    /// that appear or vanish for someone are announced to them on their own.
    pub fn touch(&mut self, guild: Snowflake) {
        self.effects.guilds.insert(guild);
    }

    pub fn voice(&mut self, change: voice::states::Change) {
        self.effects.voices.push(change);
    }

    pub fn touch_friends(&mut self, user: Snowflake) {
        self.effects.friends.insert(user);
    }

    /// Deletes stored files once the change is made.
    pub fn delete_blobs(&mut self, blobs: Vec<String>) {
        for blob in blobs {
            let path = self.app.blob_path(&blob);
            self.app.cache.forget(&blob);
            self.effects.files.push(path);
        }
    }
}
