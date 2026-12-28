//! Threads and forum posts.

use super::{In, P, Q, messages, name, query_pairs};
use crate::{
    app::{Access, App, Ctx, Tx},
    auth::Login,
    error::{Error, Result},
    id::{iso, now_ms, parse_iso},
    limit,
    messages::Draft,
    store::{self, RowExt, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::{RawQuery, State},
    http::StatusCode,
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::*;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/channels/{id}/threads", post(create))
        .route("/channels/{id}/messages/{message}/threads", post(create_from_message))
        .route("/channels/{id}/threads/archived/public", get(archived_public))
        .route("/channels/{id}/threads/archived/private", get(archived_private))
        .route("/channels/{id}/users/@me/threads/archived/private", get(archived_joined))
        .route("/channels/{id}/threads/search", get(browse))
        .route("/channels/{id}/post-data", post(first_messages))
        .route("/channels/{id}/thread-members", get(members))
        .route("/channels/{id}/thread-members/@me", put(join).delete(leave))
        .route("/channels/{id}/thread-members/{user}", put(add).delete(remove))
        .route("/guilds/{id}/threads/active", get(active))
}

/// Minutes of silence before a thread is archived.
pub fn archive_after(minutes: u32) -> Result<u32> {
    if [60, 1440, 4320, 10_080].contains(&minutes) {
        return Ok(minutes);
    }
    Err(Error::field("auto_archive_duration", "BASE_TYPE_CHOICES", "Must be one of 60, 1440, 4320 or 10080."))
}

/// Tags of the forum that this thread may bear.
pub fn checked_tags(thread: &Access, tags: &[Snowflake]) -> Result<String> {
    let forum = thread.guild()?.channels.get(&thread.anchor()).ok_or(Error::UNKNOWN_CHANNEL)?;
    let manages = thread.can(Permissions::MANAGE_THREADS);
    let usable = |t| forum.available_tags.iter().any(|a| a.id == t && (manages || !a.moderated));
    if tags.len() > 5 || !tags.iter().all(|t| usable(*t) || thread.channel.applied_tags.contains(t)) {
        return Err(Error::field("applied_tags", "INVALID_TAG", "Unknown tag, or more than 5."));
    }
    Ok(serde_json::to_string(tags)?)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct NewThread {
    name: String,
    auto_archive_duration: Option<u32>,
    #[serde(rename = "type")]
    kind: Option<ChannelKind>,
    applied_tags: Option<Vec<Snowflake>>,
    /// First message of a forum post.
    message: Option<messages::NewMessage>,
}

/// Creates the thread and its first member; returns it as `me` sees it.
fn insert(
    tx: &mut Tx,
    me: Snowflake,
    parent: &Access,
    id: Snowflake,
    kind: ChannelKind,
    new: &NewThread,
) -> Result<Access> {
    tx.check_verified(me, parent)?;
    let guild = parent.guild()?.id;
    let title = name("name", &new.name, 100)?;
    let usual = parent.channel.default_auto_archive_duration.unwrap_or(store::DEFAULT_ARCHIVE_MINUTES);
    let after = archive_after(new.auto_archive_duration.unwrap_or(usual))?;
    let slowmode = parent.channel.default_thread_rate_limit_per_user;
    tx.run(
        "INSERT INTO channels (id, guild_id, kind, name, parent_id, owner_id, archive_after, archive_changed, slowmode)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (id.db(), guild.db(), kind.code(), title, parent.channel.id.db(), me.db(), after, now_ms().db(), slowmode),
    )?;
    tx.join_thread(id, me)?;
    let access = tx.access(me, id)?;
    if let Some(tags) = new.applied_tags.as_deref().filter(|t| !t.is_empty()) {
        let tags = checked_tags(&access, tags)?;
        tx.run("UPDATE channels SET applied_tags = ? WHERE id = ?", (tags, id.db()))?;
    }
    tx.access(me, id)
}

fn announce(tx: &mut Tx, thread: &Access) -> Result<Channel> {
    let channel = store::channel(tx, thread.channel.id)?.ok_or(Error::UNKNOWN_CHANNEL)?;
    let mut event = serde_json::to_value(&channel)?;
    event["newly_created"] = json!(true);
    tx.emit(thread.audience(), "THREAD_CREATE", &event)?;
    Ok(channel)
}

async fn create(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(mut new): In<NewThread>,
) -> Result<(StatusCode, Json<Value>)> {
    app.limits.check(limit::MESSAGE, (me.user, id))?;
    app.write(move |tx| {
        let parent = tx.access(me.user, id)?;
        let thread_id = tx.app.ids.next();
        if parent.channel.kind.is_forum() {
            parent.require(Permissions::SEND_MESSAGES)?;
            let message = new.message.take().ok_or(Error::EMPTY_MESSAGE)?;
            tx.check_slowmode(me.user, &parent)?;
            let untagged = new.applied_tags.as_ref().is_none_or(Vec::is_empty);
            if untagged && parent.channel.flags.contains(ChannelFlags::REQUIRE_TAG) {
                return Err(Error::field("applied_tags", "TAG_REQUIRED", "A post here needs a tag."));
            }
            let mut thread = insert(tx, me.user, &parent, thread_id, ChannelKind::PublicThread, &new)?;
            // Opening a post is a right of its own, distinct from answering in it.
            thread.perms.insert(Permissions::SEND_MESSAGES);
            let channel = announce(tx, &thread)?;
            let message = messages::send(tx, me.user, &thread, message.into_first_draft(thread_id)?)?;
            let mut reply = serde_json::to_value(channel)?;
            reply["message"] = serde_json::to_value(message)?;
            return Ok((StatusCode::CREATED, Json(reply)));
        }
        let kind = new.kind.unwrap_or(ChannelKind::PrivateThread);
        parent.require(match kind {
            ChannelKind::PublicThread => Permissions::CREATE_PUBLIC_THREADS,
            ChannelKind::PrivateThread => Permissions::CREATE_PRIVATE_THREADS,
            _ => return Err(Error::field("type", "BASE_TYPE_CHOICES", "Must be 11 or 12.")),
        })?;
        require_threadable(&parent)?;
        let thread = insert(tx, me.user, &parent, thread_id, kind, &new)?;
        let channel = announce(tx, &thread)?;
        if kind == ChannelKind::PublicThread && parent.can(Permissions::SEND_MESSAGES) {
            let reference = MessageReference { channel_id: Some(thread_id), ..Default::default() };
            let content = new.name.clone();
            let draft =
                Draft { kind: MessageKind::ThreadCreated, content, reference: Some(reference), ..Default::default() };
            tx.post(me.user, &parent, draft)?;
        }
        Ok((StatusCode::CREATED, Json(serde_json::to_value(channel)?)))
    })
    .await
}

fn require_threadable(parent: &Access) -> Result<()> {
    if matches!(parent.channel.kind, ChannelKind::Text | ChannelKind::Announcement) {
        Ok(())
    } else {
        Err(Error::NOT_A_TEXT_CHANNEL)
    }
}

/// Such a thread shares the identifier of the message it starts from.
async fn create_from_message(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message)): P<(Snowflake, Snowflake)>,
    In(new): In<NewThread>,
) -> Result<(StatusCode, Json<Channel>)> {
    app.limits.check(limit::MESSAGE, (me.user, id))?;
    app.write(move |tx| {
        let needed = Permissions::CREATE_PUBLIC_THREADS | Permissions::READ_MESSAGE_HISTORY;
        let parent = tx.access_with(me.user, id, needed)?;
        require_threadable(&parent)?;
        tx.message(me.user, id, message)?;
        if tx.exists("SELECT 1 FROM channels WHERE id = ?", [message.db()])? {
            return Err(Error::THREAD_EXISTS);
        }
        let thread = insert(tx, me.user, &parent, message, ChannelKind::PublicThread, &new)?;
        tx.run("UPDATE messages SET flags = flags | 32 WHERE id = ?", [message.db()])?;
        let reference = MessageReference { message_id: Some(message), channel_id: Some(id), ..Default::default() };
        announce(tx, &thread)?;
        let draft = Draft { kind: MessageKind::ThreadStarterMessage, reference: Some(reference), ..Default::default() };
        tx.post(me.user, &thread, draft)?;
        tx.updated(me.user, &parent, message)?;
        Ok((StatusCode::CREATED, Json(store::channel(tx, message)?.ok_or(Error::UNKNOWN_CHANNEL)?)))
    })
    .await
}

// ---- Finding threads ------------------------------------------------------

async fn active(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Value>> {
    app.read(move |cx| {
        let guild = cx.guild_of(me.user, id)?;
        let threads = cx.active_threads(&guild, me.user, None)?;
        let members = memberships(cx, me.user, &threads)?;
        Ok(Json(json!({"threads": threads, "members": members})))
    })
    .await
}

fn memberships(cx: &Ctx, me: Snowflake, threads: &[Channel]) -> Result<Vec<Value>> {
    let sql = "SELECT joined_at FROM thread_members WHERE channel_id = ? AND user_id = ?";
    let mut out = Vec::new();
    for thread in threads {
        if let Some(joined) = cx.one(sql, [thread.id.db(), me.db()], |r| r.date(0))? {
            out.push(json!({"id": thread.id, "user_id": me, "join_timestamp": joined, "flags": 0}));
        }
    }
    Ok(out)
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Archived {
    before: Option<String>,
    limit: Option<u32>,
}

async fn archived_public(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    Q(page): Q<Archived>,
) -> Result<Json<Value>> {
    archived(app, me, id, page, "c.kind IN (10, 11) AND ?1 = ?1", Permissions::empty()).await
}

async fn archived_private(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    Q(page): Q<Archived>,
) -> Result<Json<Value>> {
    archived(app, me, id, page, "c.kind = 12 AND ?1 = ?1", Permissions::MANAGE_THREADS).await
}

async fn archived_joined(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    Q(page): Q<Archived>,
) -> Result<Json<Value>> {
    let joined = "c.kind = 12 AND EXISTS (SELECT 1 FROM thread_members WHERE channel_id = c.id AND user_id = ?1)";
    archived(app, me, id, page, joined, Permissions::empty()).await
}

/// `filter` receives the user as `?1`.
async fn archived(
    app: Arc<App>,
    me: Login,
    id: Snowflake,
    page: Archived,
    filter: &'static str,
    needed: Permissions,
) -> Result<Json<Value>> {
    app.read(move |cx| {
        cx.access_with(me.user, id, Permissions::READ_MESSAGE_HISTORY | needed)?;
        let limit = page.limit.unwrap_or(50).clamp(1, 100) as usize;
        // A date, or the identifier of the last thread of the previous page.
        let last = page.before.as_deref().and_then(|b| b.parse::<Snowflake>().ok());
        let before = page.before.as_deref().and_then(parse_iso).map(iso);
        let filter =
            format!("{filter} AND c.parent_id = ?2 ORDER BY coalesce(c.last_message_id, c.id) DESC LIMIT 2000");
        let stamp = |t: &Channel| t.thread_metadata.as_ref().and_then(|m| m.archive_timestamp.clone());
        let mut threads = store::channels(cx, &filter, [me.user.db(), id.db()])?;
        threads.retain(|t| {
            t.thread_metadata.as_ref().is_some_and(|m| m.archived)
                && before.as_ref().is_none_or(|b| stamp(t) < Some(b.clone()))
        });
        threads.sort_by_cached_key(|t| std::cmp::Reverse(stamp(t)));
        if let Some(i) = last.and_then(|last| threads.iter().position(|t| t.id == last)) {
            threads.drain(..=i);
        }
        let more = threads.len() > limit;
        threads.truncate(limit);
        let members = memberships(cx, me.user, &threads)?;
        Ok(Json(json!({"threads": threads, "members": members, "has_more": more})))
    })
    .await
}

/// Tags are repeated keys.
#[derive(Default)]
struct Browse {
    archived: Option<bool>,
    by_creation: bool,
    oldest_first: bool,
    limit: Option<usize>,
    offset: usize,
    tags: Vec<Snowflake>,
    all_tags: bool,
    name: Option<String>,
}

impl Browse {
    fn parse(raw: Option<String>) -> Self {
        let mut q = Self::default();
        for (key, value) in query_pairs(&raw.unwrap_or_default()) {
            match key.as_str() {
                "archived" => q.archived = value.parse().ok(),
                "sort_by" => q.by_creation = value == "creation_time",
                "sort_order" => q.oldest_first = value == "asc",
                "limit" => q.limit = value.parse().ok(),
                "offset" => q.offset = value.parse().unwrap_or(0),
                "tag" => q.tags.extend(value.split(',').filter_map(|t| t.parse::<Snowflake>().ok())),
                "tag_setting" => q.all_tags = value == "match_all",
                "name" => q.name = Some(value.to_lowercase()),
                _ => {}
            }
        }
        q
    }

    fn matches(&self, t: &Channel) -> bool {
        let archived = t.thread_metadata.as_ref().is_some_and(|m| m.archived);
        let bears = |tag| t.applied_tags.contains(tag);
        let tagged = if self.all_tags { self.tags.iter().all(bears) } else { self.tags.iter().any(bears) };
        self.archived.is_none_or(|a| a == archived)
            && (self.tags.is_empty() || tagged)
            && self.name.as_ref().is_none_or(|w| t.name.as_ref().is_some_and(|n| n.to_lowercase().contains(w)))
    }
}

/// The public threads of a channel or forum, page by page. Posts of a forum
/// come with their first message.
async fn browse(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Value>> {
    app.limits.check(limit::EXPENSIVE, me.user)?;
    app.read(move |cx| {
        cx.access_with(me.user, id, Permissions::READ_MESSAGE_HISTORY)?;
        let q = Browse::parse(raw);
        let order = if q.by_creation { "c.id" } else { "coalesce(c.last_message_id, c.id)" };
        let direction = if q.oldest_first { "ASC" } else { "DESC" };
        let filter = format!("c.parent_id = ? AND c.kind IN (10, 11) ORDER BY {order} {direction} LIMIT 5000");
        let mut threads = store::channels(cx, &filter, [id.db()])?;
        threads.retain(|t| q.matches(t));
        let total = threads.len();
        let page: Vec<_> = threads.into_iter().skip(q.offset).take(q.limit.unwrap_or(25).clamp(1, 25)).collect();
        let mut first = Vec::new();
        for thread in &page {
            first.extend(cx.messages(me.user, "m.id = ?1 AND m.channel_id = ?1", [thread.id.db()])?);
        }
        let members = memberships(cx, me.user, &page)?;
        let more = q.offset + page.len() < total;
        Ok(Json(json!({
            "threads": page, "members": members, "first_messages": first, "has_more": more, "total_results": total,
        })))
    })
    .await
}

#[derive(Deserialize)]
struct FirstMessages {
    thread_ids: Vec<Snowflake>,
}

async fn first_messages(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(r): In<FirstMessages>,
) -> Result<Json<Value>> {
    app.read(move |cx| {
        cx.access_with(me.user, id, Permissions::READ_MESSAGE_HISTORY)?;
        let mut threads = serde_json::Map::new();
        for thread in r.thread_ids.iter().take(25) {
            let filter = "m.id = ?1 AND m.channel_id = ?1 AND EXISTS
                          (SELECT 1 FROM channels WHERE id = ?1 AND parent_id = ?2 AND kind <> 12)";
            let first = cx.messages(me.user, filter, [thread.db(), id.db()])?.pop();
            let owner = match &first {
                Some(m) => store::member(cx, cx.access(me.user, id)?.guild()?.id, m.author.id)?,
                None => None,
            };
            threads.insert(thread.to_string(), json!({"first_message": first, "owner": owner}));
        }
        Ok(Json(json!({"threads": threads})))
    })
    .await
}

// ---- Members --------------------------------------------------------------

async fn members(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<Value>>> {
    app.read(move |cx| {
        thread(cx, me.user, id)?;
        let sql = "SELECT user_id, joined_at FROM thread_members WHERE channel_id = ? LIMIT 1000";
        let entry =
            |r: &rusqlite::Row| Ok(json!({"id": id, "user_id": r.id(0)?, "join_timestamp": r.date(1)?, "flags": 0}));
        Ok(Json(cx.all(sql, [id.db()], entry)?))
    })
    .await
}

fn thread(cx: &Ctx, me: Snowflake, id: Snowflake) -> Result<Access> {
    let access = cx.access(me, id)?;
    if access.channel.kind.is_thread() { Ok(access) } else { Err(Error::UNKNOWN_CHANNEL) }
}

async fn join(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<StatusCode> {
    let user = me.user;
    set_member(app, me, id, user, true).await
}

async fn leave(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<StatusCode> {
    let user = me.user;
    set_member(app, me, id, user, false).await
}

async fn add(State(app): State<Arc<App>>, me: Login, P((id, user)): P<(Snowflake, Snowflake)>) -> Result<StatusCode> {
    set_member(app, me, id, user, true).await
}

async fn remove(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, user)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    set_member(app, me, id, user, false).await
}

async fn set_member(app: Arc<App>, me: Login, id: Snowflake, user: Snowflake, present: bool) -> Result<StatusCode> {
    app.write(move |tx| {
        let mut access = thread(tx, me.user, id)?;
        let meta = access.channel.thread_metadata.clone().unwrap_or_default();
        if meta.archived {
            return Err(Error::THREAD_ARCHIVED);
        }
        if user != me.user {
            // Inviting takes the right to talk; removing, that to moderate.
            let owner = access.channel.owner_id == Some(me.user) && access.channel.kind == ChannelKind::PrivateThread;
            if present {
                access.require(Permissions::SEND_MESSAGES)?;
            } else if !owner {
                access.require(Permissions::MANAGE_THREADS)?;
            }
            let guild = access.guild()?;
            if present && !guild.channel_permissions(user, access.anchor()).contains(Permissions::VIEW_CHANNEL) {
                return Err(Error::UNKNOWN_MEMBER);
            }
        }
        let changed = if present {
            tx.join_thread(id, user)?
        } else {
            tx.run("DELETE FROM thread_members WHERE channel_id = ? AND user_id = ?", [id.db(), user.db()])? > 0
        };
        if !changed {
            return Ok(StatusCode::NO_CONTENT);
        }
        if !present {
            tx.run("DELETE FROM read_states WHERE channel_id = ? AND user_id = ?", [id.db(), user.db()])?;
        }
        let channel = store::channel(tx, id)?.ok_or(Error::UNKNOWN_CHANNEL)?;
        if present {
            access.people.push(user);
            if channel.kind == ChannelKind::PrivateThread {
                tx.emit(crate::hub::Audience::user(user), "THREAD_CREATE", &channel)?;
            }
        }
        let (added, removed): (&[_], &[_]) = if present { (&[user], &[]) } else { (&[], &[user]) };
        tx.thread_members_changed(&access, added, removed)?;
        if !present && channel.kind == ChannelKind::PrivateThread {
            let gone =
                json!({"id": id, "guild_id": channel.guild_id, "parent_id": channel.parent_id, "type": channel.kind});
            tx.emit(crate::hub::Audience::user(user), "THREAD_DELETE", &gone)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}
