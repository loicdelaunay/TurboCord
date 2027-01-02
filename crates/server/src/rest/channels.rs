//! Channels of a guild; also closing conversations, and editing any of them.

use super::{In, MAX_PICTURE_BODY, P, audit, name, text};
use crate::{
    app::{Access, App, Tx},
    auth::Login,
    error::{Error, Result},
    gateway::session::Packet,
    guild::GuildState,
    hub::Audience,
    id::now_ms,
    limit,
    messages::Draft,
    store::{self, Sql, ToDb},
    voice::states::{BITRATES, MAX_USER_LIMIT},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use turbocord_model::{audit as action, double_option, *};

const MAX_CHANNELS: usize = 500;
const MAX_SLOWMODE: u32 = 21_600;
const MAX_TAGS: usize = 20;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/guilds/{id}/channels", get(list).post(create).patch(reorder))
        .route("/channels/{id}", get(read).patch(edit).delete(delete).layer(DefaultBodyLimit::max(MAX_PICTURE_BODY)))
        .route("/channels/{id}/permissions/{target}", put(set_overwrite).delete(delete_overwrite))
        .route("/channels/{id}/typing", post(typing))
}

async fn list(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<Channel>>> {
    app.read(move |cx| {
        let guild = cx.guild_of(me.user, id)?;
        let mut channels = store::guild_channels(cx, id)?;
        channels.retain(|c| guild.can_see(me.user, c.id));
        cx.app.hub.write_statuses(&mut channels);
        Ok(Json(channels))
    })
    .await
}

async fn read(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Channel>> {
    app.read(move |cx| {
        let access = cx.access(me.user, id)?;
        if access.guild.is_some() { Ok(Json(access.channel)) } else { cx.conversation(id, me.user).map(Json) }
    })
    .await
}

/// What a channel can be created or edited with. Not every kind uses it all.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Fields {
    name: Option<String>,
    #[serde(rename = "type")]
    kind: Option<ChannelKind>,
    #[serde(deserialize_with = "double_option")]
    topic: Option<Option<String>>,
    #[serde(deserialize_with = "double_option")]
    parent_id: Option<Option<Snowflake>>,
    position: Option<i32>,
    nsfw: Option<bool>,
    rate_limit_per_user: Option<u32>,
    permission_overwrites: Option<Vec<Overwrite>>,
    available_tags: Option<Vec<ForumTag>>,
    /// For the threads to come.
    #[serde(deserialize_with = "double_option")]
    default_auto_archive_duration: Option<Option<u32>>,
    default_thread_rate_limit_per_user: Option<u32>,
    #[serde(deserialize_with = "double_option")]
    default_sort_order: Option<Option<u8>>,
    default_forum_layout: Option<u8>,
    #[serde(deserialize_with = "double_option")]
    default_reaction_emoji: Option<Option<DefaultReaction>>,
    flags: Option<ChannelFlags>,
    // Voice channels
    bitrate: Option<u32>,
    user_limit: Option<u32>,
    // Threads
    applied_tags: Option<Vec<Snowflake>>,
    archived: Option<bool>,
    locked: Option<bool>,
    auto_archive_duration: Option<u32>,
    // Group conversations
    #[serde(deserialize_with = "double_option")]
    icon: Option<Option<String>>,
    owner: Option<Snowflake>,
}

/// Checks that `me` holds every permission touched by `overwrite`.
fn check_overwrite(guild: &GuildState, held: Permissions, old: Option<&Overwrite>, new: &Overwrite) -> Result<()> {
    let known = match new.kind {
        OverwriteKind::Role => guild.roles.iter().any(|r| r.id == new.id),
        // What was denied to someone who left stays: it can be saved and copied.
        OverwriteKind::Member => {
            guild.members.contains_key(&new.id)
                || guild
                    .channels
                    .values()
                    .any(|c| c.permission_overwrites.iter().any(|o| (o.id, o.kind) == (new.id, new.kind)))
        }
        OverwriteKind::Unknown(_) => false,
    };
    if !known {
        return Err(Error::UNKNOWN_OVERWRITE);
    }
    let (allow, deny) = old.map_or_else(Default::default, |o| (o.allow, o.deny));
    if held.contains((allow ^ new.allow) | (deny ^ new.deny)) { Ok(()) } else { Err(Error::MISSING_PERMISSIONS) }
}

fn write_overwrite(tx: &Tx, channel: Snowflake, o: &Overwrite) -> Result<()> {
    tx.run(
        "INSERT INTO overwrites (channel_id, target_id, kind, allow, deny) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT DO UPDATE SET kind = excluded.kind, allow = excluded.allow, deny = excluded.deny",
        (channel.db(), o.id.db(), o.kind.code(), (o.allow - o.deny).db(), o.deny.db()),
    )?;
    Ok(())
}

fn tag_list(tx: &Tx, tags: Vec<ForumTag>) -> Result<String> {
    if tags.len() > MAX_TAGS {
        let message = format!("Must be {MAX_TAGS} or fewer in length.");
        return Err(Error::field("available_tags", "BASE_TYPE_MAX_LENGTH", message));
    }
    let mut out = Vec::with_capacity(tags.len());
    for tag in tags {
        if tag.emoji_name.as_ref().is_some_and(|n| n.len() > 64) {
            return Err(Error::field("available_tags", "INVALID_EMOJI", "Must be an emoji."));
        }
        // New tags come without an identifier, or with 0.
        let id = if tag.id == Snowflake::default() { tx.app.ids.next() } else { tag.id };
        out.push(ForumTag { id, name: name("available_tags", &tag.name, 50)?, ..tag });
    }
    Ok(serde_json::to_string(&out)?)
}

/// Writes the fields common to the channels of a guild.
fn apply(tx: &Tx, guild: &GuildState, id: Snowflake, kind: ChannelKind, f: Fields) -> Result<()> {
    let row = id.db();
    if let Some(v) = f.name {
        // As on Discord, only categories, voice channels and threads may have spaces.
        let v = name("name", &v, 100)?;
        let v = if matches!(kind, ChannelKind::Category | ChannelKind::Voice) {
            v
        } else {
            v.to_lowercase().replace(char::is_whitespace, "-")
        };
        tx.run("UPDATE channels SET name = ? WHERE id = ?", (v, row))?;
    }
    if let Some(v) = f.topic {
        tx.run("UPDATE channels SET topic = ? WHERE id = ?", (text("topic", v, 1024)?, row))?;
    }
    if let Some(v) = f.parent_id {
        let category = |c: Snowflake| guild.channels.get(&c).is_some_and(|c| c.kind == ChannelKind::Category);
        if v.is_some_and(|c| !category(c)) || (v.is_some() && kind == ChannelKind::Category) {
            return Err(Error::field("parent_id", "CHANNEL_PARENT_INVALID", "Not a category."));
        }
        tx.run("UPDATE channels SET parent_id = ? WHERE id = ?", (v.map(ToDb::db), row))?;
    }
    if let Some(v) = f.position {
        tx.run("UPDATE channels SET position = ? WHERE id = ?", (v.clamp(0, 10_000), row))?;
    }
    if let Some(v) = f.nsfw {
        tx.run("UPDATE channels SET nsfw = ? WHERE id = ?", (v, row))?;
    }
    if let Some(v) = f.rate_limit_per_user {
        tx.run("UPDATE channels SET slowmode = ? WHERE id = ?", (v.min(MAX_SLOWMODE), row))?;
    }
    if let Some(v) = f.available_tags.filter(|_| kind.is_forum()) {
        tx.run("UPDATE channels SET available_tags = ? WHERE id = ?", (tag_list(tx, v)?, row))?;
    }
    if let Some(v) = f.default_auto_archive_duration {
        let v = v.map(super::threads::archive_after).transpose()?;
        tx.run("UPDATE channels SET thread_archive_after = ? WHERE id = ?", (v, row))?;
    }
    if let Some(v) = f.default_thread_rate_limit_per_user {
        tx.run("UPDATE channels SET thread_slowmode = ? WHERE id = ?", (v.min(MAX_SLOWMODE), row))?;
    }
    if let Some(v) = f.bitrate.filter(|_| kind.is_voice()) {
        if !BITRATES.contains(&v) {
            let message = format!("Must be between {} and {}.", BITRATES.start(), BITRATES.end());
            return Err(Error::field("bitrate", "NUMBER_TYPE_BOUNDS", message));
        }
        tx.run("UPDATE channels SET bitrate = ? WHERE id = ?", (v, row))?;
    }
    if let Some(v) = f.user_limit.filter(|_| kind.is_voice()) {
        tx.run("UPDATE channels SET user_limit = ? WHERE id = ?", (v.min(MAX_USER_LIMIT), row))?;
    }
    if kind.is_forum() {
        apply_forum(tx, row, f.default_sort_order, f.default_forum_layout, f.default_reaction_emoji, f.flags)?;
    }
    Ok(())
}

fn apply_forum(
    tx: &Tx,
    row: i64,
    order: Option<Option<u8>>,
    layout: Option<u8>,
    reaction: Option<Option<DefaultReaction>>,
    flags: Option<ChannelFlags>,
) -> Result<()> {
    if let Some(v) = order {
        tx.run("UPDATE channels SET sort_order = ? WHERE id = ?", (v.map(|v| v.min(1)), row))?;
    }
    if let Some(v) = layout {
        tx.run("UPDATE channels SET layout = ? WHERE id = ?", (v.min(2), row))?;
    }
    if let Some(v) = reaction {
        let known = v.filter(|r| r.emoji_id.is_some() || r.emoji_name.is_some());
        if known.as_ref().and_then(|r| r.emoji_name.as_ref()).is_some_and(|n| n.len() > 64) {
            return Err(Error::field("default_reaction_emoji", "INVALID_EMOJI", "Must be an emoji."));
        }
        let known = known.map(|r| serde_json::to_string(&r)).transpose()?;
        tx.run("UPDATE channels SET default_reaction = ? WHERE id = ?", (known, row))?;
    }
    if let Some(v) = flags {
        let v = v & (ChannelFlags::REQUIRE_TAG | ChannelFlags::HIDE_MEDIA_DOWNLOAD_OPTIONS);
        tx.run("UPDATE channels SET flags = ? WHERE id = ?", (v.bits().db(), row))?;
    }
    Ok(())
}

async fn create(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(mut f): In<Fields>,
) -> Result<(StatusCode, Json<Channel>)> {
    let kind = f.kind.unwrap_or_default();
    let offered = match kind {
        ChannelKind::Text
        | ChannelKind::Category
        | ChannelKind::Announcement
        | ChannelKind::Forum
        | ChannelKind::Media => true,
        // Without voice it would stay silent: better not to offer it.
        ChannelKind::Voice => app.voice.is_on(),
        _ => false,
    };
    if !offered {
        return Err(Error::field(
            "type",
            "CHANNEL_TYPE_UNSUPPORTED",
            "This server does not have this kind of channel.",
        ));
    }
    app.write(move |tx| {
        let guild = tx.guild_with(me.user, id, Permissions::MANAGE_CHANNELS)?;
        if guild.channels.len() >= MAX_CHANNELS {
            return Err(Error::TOO_MANY_CHANNELS);
        }
        let channel = tx.app.ids.next();
        tx.run(
            "INSERT INTO channels (id, guild_id, kind, name, position) VALUES (?1, ?2, ?3, '',
                (SELECT coalesce(max(position) + 1, 0) FROM channels WHERE guild_id = ?2))",
            (channel.db(), id.db(), kind.code()),
        )?;
        f.name = Some(f.name.unwrap_or_default());
        // Unless told otherwise, a channel is as private as its category.
        let parent = f.parent_id.flatten().and_then(|p| guild.channels.get(&p));
        let inherited = f.permission_overwrites.is_none();
        let overwrites = f
            .permission_overwrites
            .take()
            .or_else(|| parent.map(|p| p.permission_overwrites.clone()))
            .unwrap_or_default();
        apply(tx, &guild, channel, kind, f)?;
        for o in &overwrites {
            if !inherited {
                check_overwrite(&guild, guild.permissions(me.user), None, o)?;
            }
            write_overwrite(tx, channel, o)?;
        }
        tx.touch(id);
        let created = store::channel(tx, channel)?.ok_or(Error::UNKNOWN_CHANNEL)?;
        tx.audit_change(&me, id, (action::CHANNEL_CREATE, audit::CHANNEL), channel, None, Some(&created))?;
        Ok((StatusCode::CREATED, Json(created)))
    })
    .await
}

fn channel_changed(tx: &mut Tx, guild: Snowflake, id: Snowflake) -> Result<Channel> {
    tx.touch(guild);
    let channel = store::channel(tx, id)?.ok_or(Error::UNKNOWN_CHANNEL)?;
    tx.emit(Audience::Channel { guild, channel: id, only: None }, "CHANNEL_UPDATE", &channel)?;
    Ok(channel)
}

#[derive(Deserialize)]
struct Position {
    id: Snowflake,
    position: Option<i32>,
    #[serde(default, deserialize_with = "double_option")]
    parent_id: Option<Option<Snowflake>>,
    /// Take the overwrites of the new category.
    #[serde(default)]
    lock_permissions: Option<bool>,
}

async fn reorder(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(positions): In<Vec<Position>>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let guild = tx.guild_with(me.user, id, Permissions::MANAGE_CHANNELS)?;
        for p in positions {
            let channel = guild.channels.get(&p.id).ok_or(Error::UNKNOWN_CHANNEL)?;
            if !guild.can_see(me.user, p.id) {
                return Err(Error::UNKNOWN_CHANNEL);
            }
            let parent = p.parent_id;
            apply(
                tx,
                &guild,
                p.id,
                channel.kind,
                Fields { position: p.position, parent_id: parent, ..Default::default() },
            )?;
            if p.lock_permissions == Some(true)
                && let Some(category) = parent.flatten().and_then(|c| guild.channels.get(&c))
            {
                let access = tx.access(me.user, p.id)?;
                replace_overwrites(tx, &access, &category.permission_overwrites)?;
            }
            let new = channel_changed(tx, id, p.id)?;
            tx.audit_change(&me, id, (action::CHANNEL_UPDATE, audit::CHANNEL), p.id, Some(channel), Some(&new))?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn edit(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(mut f): In<Fields>,
) -> Result<Json<Channel>> {
    let icon = app.read_picture_change("icon", f.icon.take()).await?;
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        match access.channel.kind {
            ChannelKind::Dm => return Err(Error::CANNOT_RUN_ON_DM),
            ChannelKind::GroupDm => {
                if let Some(picture) = &icon {
                    tx.set_picture("channels", "icon", id, picture.as_ref())?;
                }
                return edit_group(tx, me.user, &access, f).map(Json);
            }
            kind if kind.is_thread() => {
                let new = edit_thread(tx, me.user, &access, f)?;
                let kind = (action::THREAD_UPDATE, audit::THREAD);
                tx.audit_change(&me, access.guild()?.id, kind, id, Some(&access.channel), Some(&new))?;
                return Ok(Json(new));
            }
            _ => {}
        }
        access.require(Permissions::MANAGE_CHANNELS)?;
        let guild = access.guild()?;
        if let Some(overwrites) = f.permission_overwrites.take() {
            replace_overwrites(tx, &access, &overwrites)?;
        }
        apply(tx, guild, id, access.channel.kind, f)?;
        let new = channel_changed(tx, guild.id, id)?;
        let kind = (action::CHANNEL_UPDATE, audit::CHANNEL);
        tx.audit_change(&me, guild.id, kind, id, Some(&access.channel), Some(&new))?;
        Ok(Json(new))
    })
    .await
}

fn replace_overwrites(tx: &Tx, access: &Access, new: &[Overwrite]) -> Result<()> {
    access.require(Permissions::MANAGE_ROLES)?;
    let (guild, id) = (access.guild()?, access.channel.id);
    let old = &access.channel.permission_overwrites;
    for o in new {
        check_overwrite(guild, access.perms, old.iter().find(|p| p.id == o.id), o)?;
    }
    let gone = old.iter().filter(|p| !new.iter().any(|o| o.id == p.id));
    if gone.clone().any(|p| !access.perms.contains(p.allow | p.deny)) {
        return Err(Error::MISSING_PERMISSIONS);
    }
    tx.run("DELETE FROM overwrites WHERE channel_id = ?", [id.db()])?;
    new.iter().try_for_each(|o| write_overwrite(tx, id, o))
}

fn edit_group(tx: &mut Tx, me: Snowflake, access: &Access, f: Fields) -> Result<Channel> {
    let id = access.channel.id;
    if let Some(new) = f.name {
        let new = text("name", Some(new), 100)?;
        if new != access.channel.name {
            // It says so in a message, which counts as any other.
            tx.app.limits.check(limit::MESSAGE, (me, id))?;
            tx.run("UPDATE channels SET name = ? WHERE id = ?", (&new, id.db()))?;
            let content = new.unwrap_or_default();
            tx.post(me, access, Draft { kind: MessageKind::ChannelNameChange, content, ..Default::default() })?;
        }
    }
    if let Some(owner) = f.owner {
        if access.channel.owner_id != Some(me) {
            return Err(Error::MISSING_PERMISSIONS);
        }
        if !access.people.contains(&owner) {
            return Err(Error::UNKNOWN_USER);
        }
        tx.run("UPDATE channels SET owner_id = ? WHERE id = ?", [owner.db(), id.db()])?;
    }
    for user in &access.people {
        let channel = tx.conversation(id, *user)?;
        tx.emit(Audience::user(*user), "CHANNEL_UPDATE", &channel)?;
    }
    tx.conversation(id, me)
}

fn edit_thread(tx: &mut Tx, me: Snowflake, access: &Access, f: Fields) -> Result<Channel> {
    let id = access.channel.id;
    let manages = access.can(Permissions::MANAGE_THREADS);
    let meta = access.channel.thread_metadata.clone().unwrap_or_default();
    // Its name is a way to say something; the rest is not, even where nobody may answer.
    let may_edit = f.name.is_none() || access.can(Permissions::SEND_MESSAGES);
    let own = access.channel.owner_id == Some(me) && !meta.locked && may_edit && access.refuse_timed_out(me).is_ok();
    // Anyone who can write in an unlocked thread may bring it back.
    let only_reopens = f.archived == Some(false)
        && f.name.is_none()
        && f.locked.is_none()
        && f.auto_archive_duration.is_none()
        && f.rate_limit_per_user.is_none()
        && f.applied_tags.is_none();
    let reopens = only_reopens && !meta.locked && access.can(Permissions::SEND_MESSAGES);
    if !(manages || own || reopens) || (f.locked.is_some() || f.rate_limit_per_user.is_some()) && !manages {
        return Err(Error::MISSING_PERMISSIONS);
    }
    if let Some(v) = f.name {
        tx.run("UPDATE channels SET name = ? WHERE id = ?", (name("name", &v, 100)?, id.db()))?;
    }
    if let Some(v) = f.archived {
        let sql = "UPDATE channels SET archived = ?, archive_changed = ? WHERE id = ?";
        tx.run(sql, (v, now_ms().db(), id.db()))?;
    }
    if let Some(v) = f.locked {
        tx.run("UPDATE channels SET locked = ? WHERE id = ?", (v, id.db()))?;
    }
    if let Some(v) = f.auto_archive_duration {
        tx.run("UPDATE channels SET archive_after = ? WHERE id = ?", (super::threads::archive_after(v)?, id.db()))?;
    }
    if let Some(v) = f.rate_limit_per_user {
        tx.run("UPDATE channels SET slowmode = ? WHERE id = ?", (v.min(MAX_SLOWMODE), id.db()))?;
    }
    if let Some(v) = f.applied_tags {
        let tags = super::threads::checked_tags(access, &v)?;
        tx.run("UPDATE channels SET applied_tags = ? WHERE id = ?", (tags, id.db()))?;
    }
    let thread = store::channel(tx, id)?.ok_or(Error::UNKNOWN_CHANNEL)?;
    tx.emit(access.audience(), "THREAD_UPDATE", &thread)?;
    Ok(thread)
}

/// Deletes a channel or a thread; closes a direct conversation; leaves a group.
async fn delete(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Channel>> {
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        let Some(guild) = &access.guild else { return super::dms::close(tx, me.user, &access).map(Json) };
        let thread = access.channel.kind.is_thread();
        access.require(if thread { Permissions::MANAGE_THREADS } else { Permissions::MANAGE_CHANNELS })?;
        // Channels of a deleted category stay; threads go with their channel.
        if access.channel.kind == ChannelKind::Category {
            for child in guild.channels.values().filter(|c| c.parent_id == Some(id)) {
                tx.run("UPDATE channels SET parent_id = NULL WHERE id = ?", [child.id.db()])?;
                channel_changed(tx, guild.id, child.id)?;
            }
        }
        let kind =
            if thread { (action::THREAD_DELETE, audit::THREAD) } else { (action::CHANNEL_DELETE, audit::CHANNEL) };
        tx.audit_change(&me, guild.id, kind, id, Some(&access.channel), None)?;
        let blobs = tx.blobs("m.channel_id IN (SELECT id FROM channels WHERE id = ?1 OR parent_id = ?1)", [id.db()])?;
        tx.run("DELETE FROM images WHERE owner_id IN (SELECT id FROM webhooks WHERE channel_id = ?)", [id.db()])?;
        tx.run("DELETE FROM channels WHERE id = ?", [id.db()])?;
        tx.release(blobs)?;
        if thread {
            tx.run("UPDATE messages SET flags = flags & ~32 WHERE id = ?", [id.db()])?;
            tx.emit(access.audience(), "THREAD_DELETE", &access.channel)?;
        } else {
            for column in ["system_channel_id", "rules_channel_id"] {
                tx.run(&format!("UPDATE guilds SET {column} = NULL WHERE {column} = ?"), [id.db()])?;
            }
            tx.touch(guild.id);
        }
        Ok(Json(access.channel))
    })
    .await
}

#[derive(Deserialize)]
struct NewOverwrite {
    #[serde(rename = "type", default)]
    kind: OverwriteKind,
    #[serde(default)]
    allow: Permissions,
    #[serde(default)]
    deny: Permissions,
}

fn audit_overwrite(
    tx: &mut Tx,
    me: &Login,
    access: &Access,
    old: Option<&Overwrite>,
    new: Option<&Overwrite>,
) -> Result<()> {
    let Some(overwrite) = new.or(old) else { return Ok(()) };
    let guild = access.guild()?;
    let action = match (old, new) {
        (None, _) => action::OVERWRITE_CREATE,
        (_, Some(_)) => action::OVERWRITE_UPDATE,
        (_, None) => action::OVERWRITE_DELETE,
    };
    let read = |o: Option<&Overwrite>| o.map(serde_json::to_value).transpose();
    let changes = audit::changes(read(old)?, read(new)?, audit::OVERWRITE);
    let role = guild.roles.iter().find(|r| r.id == overwrite.id).map(|r| &r.name);
    let options = json!({"id": overwrite.id, "type": overwrite.kind.code().to_string(), "role_name": role});
    tx.audit(me, guild.id, action, access.channel.id, changes, options)
}

async fn set_overwrite(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, target)): P<(Snowflake, Snowflake)>,
    In(new): In<NewOverwrite>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let access = tx.access_with(me.user, id, Permissions::MANAGE_ROLES)?;
        let guild = access.guild()?;
        if access.channel.kind.is_thread() {
            return Err(Error::UNKNOWN_CHANNEL);
        }
        let new = Overwrite { id: target, kind: new.kind, allow: new.allow, deny: new.deny };
        let old = access.channel.permission_overwrites.iter().find(|o| o.id == target);
        check_overwrite(guild, access.perms, old, &new)?;
        write_overwrite(tx, id, &new)?;
        channel_changed(tx, guild.id, id)?;
        audit_overwrite(tx, &me, &access, old, Some(&new))?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn delete_overwrite(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, target)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let access = tx.access_with(me.user, id, Permissions::MANAGE_ROLES)?;
        let guild = access.guild()?;
        let old = access.channel.permission_overwrites.iter().find(|o| o.id == target);
        let old = old.ok_or(Error::UNKNOWN_OVERWRITE)?;
        access.require(old.allow | old.deny)?;
        tx.run("DELETE FROM overwrites WHERE channel_id = ? AND target_id = ?", [id.db(), target.db()])?;
        channel_changed(tx, guild.id, id)?;
        audit_overwrite(tx, &me, &access, Some(old), None)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

async fn typing(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<StatusCode> {
    app.limits.check(limit::TYPING, (me.user, id))?;
    app.read(move |cx| {
        let access = cx.access_with(me.user, id, Permissions::SEND_MESSAGES)?;
        cx.refuse_blocked(me.user, &access)?;
        let guild_id = access.channel.guild_id;
        let member = guild_id.map(|g| store::member(cx, g, me.user)).transpose()?.flatten();
        let event =
            gateway::TypingStart { channel_id: id, guild_id, user_id: me.user, timestamp: now_ms() / 1000, member };
        cx.app.hub.publish(&access.audience(), &Packet::new("TYPING_START", &event)?);
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}
