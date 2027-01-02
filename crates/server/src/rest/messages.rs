//! Messages, the files sent with them, and what was read.

use super::{In, P, Q, read_json, voice_messages};
use crate::{
    app::{Access, App, Ctx, Tx},
    auth::Login,
    error::{Error, Result},
    hub::Audience,
    id::now_ms,
    limit,
    media::{self, Upload},
    messages::{AllowedMentions, Draft, NewAttachment, NewPoll},
    store::{self, Sql, ToDb},
};
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{DefaultBodyLimit, FromRequest, Multipart, Request, State, multipart::MultipartError},
    http::{StatusCode, header::CONTENT_TYPE},
    routing::{delete, get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::*;

const MAX_FILES: usize = 10;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/channels/{id}/messages", get(list).post(create).layer(DefaultBodyLimit::disable()))
        .route("/channels/{id}/messages/bulk-delete", post(delete_bulk))
        .route("/channels/{id}/messages/{message}", get(read).patch(edit).delete(delete_one))
        .route("/channels/{id}/messages/{message}/ack", post(ack))
        .route("/read-states/ack-bulk", post(ack_bulk))
        .route("/users/@me/mentions", get(mentions))
        .route("/channels/{id}/attachments", post(reserve))
        .route("/attachments/{upload}", delete(cancel_upload))
        .route("/attachments/refresh-urls", post(refresh_urls))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Window {
    before: Option<Snowflake>,
    after: Option<Snowflake>,
    around: Option<Snowflake>,
    limit: Option<u32>,
}

/// Newest first, whatever the window.
async fn list(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    Q(w): Q<Window>,
) -> Result<Json<Vec<Message>>> {
    app.read(move |cx| {
        let access = cx.access(me.user, id)?;
        if !access.can(Permissions::READ_MESSAGE_HISTORY) {
            return Ok(Json(Vec::new()));
        }
        let limit = w.limit.unwrap_or(50).clamp(1, 100);
        let older = |than: i64, limit: u32| {
            cx.messages(me.user, "m.channel_id = ? AND m.id < ? ORDER BY m.id DESC LIMIT ?", (id.db(), than, limit))
        };
        let newer = |than: i64, limit: u32| -> anyhow::Result<Vec<Message>> {
            let filter = "m.channel_id = ? AND m.id > ? ORDER BY m.id LIMIT ?";
            let mut messages = cx.messages(me.user, filter, (id.db(), than, limit))?;
            messages.reverse();
            Ok(messages)
        };
        Ok(Json(match w {
            Window { around: Some(id), .. } => {
                let mut messages = newer(id.db() - 1, limit / 2 + 1)?;
                messages.extend(older(id.db(), limit / 2)?);
                messages
            }
            Window { after: Some(id), .. } => newer(id.db(), limit)?,
            Window { before: Some(id), .. } => older(id.db(), limit)?,
            _ => older(i64::MAX, limit)?,
        }))
    })
    .await
}

async fn read(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message)): P<(Snowflake, Snowflake)>,
) -> Result<Json<Message>> {
    app.read(move |cx| {
        cx.access_with(me.user, id, Permissions::READ_MESSAGE_HISTORY)?;
        cx.message(me.user, id, message).map(Json)
    })
    .await
}

// ---- Sending --------------------------------------------------------------

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct NewMessage {
    content: Option<String>,
    nonce: Option<Value>,
    /// The same nonce again means the same message, not another one.
    enforce_nonce: Option<bool>,
    flags: Option<u64>,
    message_reference: Option<MessageReference>,
    allowed_mentions: Option<AllowedMentions>,
    attachments: Option<Vec<NewAttachment>>,
    poll: Option<NewPoll>,
    sticker_ids: Option<Vec<Snowflake>>,
    /// For webhooks only, as is the next one.
    pub username: Option<String>,
    pub embeds: Option<Vec<Embed>>,
}

impl NewMessage {
    /// The first message of a forum post shares the identifier of its thread.
    pub fn into_first_draft(self, thread: Snowflake) -> Result<Draft> {
        let alone = Self { message_reference: None, ..self };
        Ok(Draft { id: Some(thread), ..alone.into_draft()? })
    }

    pub fn into_draft(self) -> Result<Draft> {
        let settable =
            MessageFlags::SUPPRESS_EMBEDS | MessageFlags::SUPPRESS_NOTIFICATIONS | MessageFlags::IS_VOICE_MESSAGE;
        let nonce = match self.nonce {
            Some(Value::String(s)) if s.len() <= 25 => Some(s),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        };
        let kind = match &self.message_reference {
            None => MessageKind::Default,
            Some(MessageReference { kind: 0, message_id: Some(_), .. }) => MessageKind::Reply,
            Some(MessageReference { kind: 1, message_id: Some(_), channel_id: Some(_), .. }) => MessageKind::Default,
            Some(_) => return Err(Error::field("message_reference", "MESSAGE_REFERENCE_INVALID", "Not a message.")),
        };
        let mut draft = Draft {
            kind,
            content: self.content.unwrap_or_default(),
            nonce,
            flags: MessageFlags::from_bits_retain(self.flags.unwrap_or(0)) & settable,
            reference: self.message_reference,
            allowed_mentions: self.allowed_mentions,
            attachments: self.attachments.unwrap_or_default(),
            poll: self.poll,
            stickers: self.sticker_ids.unwrap_or_default(),
            ..Default::default()
        };
        voice_messages::check(&mut draft)?;
        Ok(draft)
    }
}

/// Checks that `me` may post this here, and posts it.
pub fn send(tx: &mut Tx, me: Snowflake, access: &Access, draft: Draft) -> Result<Message> {
    if !access.channel.kind.has_messages() {
        return Err(Error::NOT_A_TEXT_CHANNEL);
    }
    access.require(Permissions::SEND_MESSAGES)?;
    if !draft.attachments.is_empty() {
        access.require(Permissions::ATTACH_FILES)?;
    }
    if draft.flags.contains(MessageFlags::IS_VOICE_MESSAGE) && !access.can(Permissions::SEND_VOICE_MESSAGES) {
        return Err(Error::NO_VOICE_MESSAGES);
    }
    if draft.poll.is_some() {
        access.require(Permissions::SEND_POLLS)?;
    }
    if draft.kind == MessageKind::Reply {
        access.require(Permissions::READ_MESSAGE_HISTORY)?;
    }
    if access.channel.thread_metadata.as_ref().is_some_and(|m| m.locked) && !access.can(Permissions::MANAGE_THREADS) {
        return Err(Error::THREAD_LOCKED);
    }
    tx.refuse_blocked(me, access)?;
    tx.refuse_deleted(me, access)?;
    tx.check_verified(me, access)?;
    tx.check_slowmode(me, access)?;
    tx.post(me, access, draft)
}

async fn create(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    request: Request,
) -> Result<Json<Message>> {
    app.limits.check(limit::MESSAGE, (me.user, id))?;
    let form = is_form(&request);
    if form {
        app.read(move |cx| cx.access_with(me.user, id, Permissions::ATTACH_FILES).map(|_| ())).await?;
    }
    let new = read_message(&app, me.user, request).await?;
    // Those of a form are known to nobody else, and sent again with the message.
    let files = new.attachments.iter().flatten().filter(|_| form).filter_map(|a| a.uploaded_filename.clone());
    let files: Vec<_> = files.collect();
    let sent = app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        let once = new.enforce_nonce == Some(true);
        let draft = new.into_draft()?;
        let Some(nonce) = draft.nonce.clone().filter(|_| once) else {
            return send(tx, me.user, &access, draft).map(Json);
        };
        if let Some(sent) = tx.app.sent.find(me.user, id, &nonce)
            && let Ok(message) = tx.message(me.user, id, sent)
        {
            // Its files came again too, under other names.
            for blob in draft.attachments.into_iter().filter_map(|a| a.uploaded_filename) {
                forget_upload(tx, me.user, blob)?;
            }
            return Ok(Json(Message { nonce: Some(nonce), ..message }));
        }
        let message = send(tx, me.user, &access, draft)?;
        tx.app.sent.remember(me.user, id, nonce, message.id);
        Ok(Json(message))
    });
    let sent = sent.await;
    if sent.is_err() && !files.is_empty() {
        app.write(move |tx| files.into_iter().try_for_each(|blob| forget_upload(tx, me.user, blob).map(|_| ())))
            .await?;
    }
    sent
}

fn is_form(request: &Request) -> bool {
    let kind = request.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok());
    kind.is_some_and(|t| t.starts_with("multipart/form-data"))
}

/// A message as JSON, or as a form with its files. These are stored first, as
/// if `uploader` had sent them separately.
pub async fn read_message(app: &Arc<App>, uploader: Snowflake, request: Request) -> Result<NewMessage> {
    if !is_form(&request) {
        return read_json(&super::in_time(to_bytes(request.into_body(), super::MAX_BODY)).await?);
    }
    let invalid = |_: MultipartError| Error::INVALID_FORM;
    let mut form = Multipart::from_request(request, &()).await.map_err(|_| Error::INVALID_FORM)?;
    let mut message = NewMessage::default();
    let mut files: Vec<String> = Vec::new();
    while let Some(mut field) = form.next_field().await.map_err(invalid)? {
        let name = field.name().unwrap_or_default().to_owned();
        let Some(filename) = field.file_name().map(str::to_owned) else {
            // Small by nature, unlike files: never buffer more.
            let mut value = Vec::new();
            while let Some(chunk) = field.chunk().await.map_err(invalid)? {
                if value.len() + chunk.len() > super::MAX_BODY {
                    return Err(Error::TOO_LARGE);
                }
                value.extend_from_slice(&chunk);
            }
            match name.as_str() {
                "payload_json" => message = read_json(&value)?,
                "content" => message.content = Some(String::from_utf8_lossy(&value).into_owned()),
                _ => {}
            }
            continue;
        };
        if files.len() == MAX_FILES {
            return Err(Error::TOO_LARGE);
        }
        // The size is unknown until the end: book the maximum meanwhile.
        let max = app.config.limits.file_mb << 20;
        let upload = Upload { filename, size: max };
        let blobs = app.write(move |tx| media::reserve(tx, uploader, &[upload])).await?;
        for blob in blobs {
            media::receive(app, &blob, max, &mut field).await?;
            files.push(blob);
        }
    }
    if files.is_empty() {
        return Ok(message);
    }
    // `attachments` describes `files[n]` by position in the list, or is absent.
    let described = message.attachments.take().unwrap_or_default();
    message.attachments = Some(
        files
            .into_iter()
            .enumerate()
            .map(|(i, blob)| NewAttachment {
                uploaded_filename: Some(blob),
                ..described.get(i).cloned().unwrap_or_default()
            })
            .collect(),
    );
    Ok(message)
}

// ---- Editing and deleting -------------------------------------------------

#[derive(Default, Deserialize)]
#[serde(default)]
struct EditMessage {
    content: Option<String>,
    flags: Option<u64>,
    allowed_mentions: Option<AllowedMentions>,
    /// Those to keep.
    attachments: Option<Vec<KeptAttachment>>,
}

#[derive(Deserialize)]
struct KeptAttachment {
    id: Snowflake,
}

async fn edit(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message)): P<(Snowflake, Snowflake)>,
    In(e): In<EditMessage>,
) -> Result<Json<Message>> {
    app.limits.check(limit::MESSAGE, (me.user, id))?;
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        let old = tx.message(me.user, id, message)?;
        let own = old.author.id == me.user;
        if !own && (e.content.is_some() || e.attachments.is_some() || !access.can(Permissions::MANAGE_MESSAGES)) {
            return Err(Error::CANNOT_EDIT_OTHERS);
        }
        if e.content.is_some() {
            access.require(Permissions::SEND_MESSAGES)?;
            tx.refuse_blocked(me.user, &access)?;
        }
        if !matches!(old.kind, MessageKind::Default | MessageKind::Reply) || !old.message_snapshots.is_empty() {
            return Err(Error::SYSTEM_MESSAGE);
        }
        if old.flags.contains(MessageFlags::IS_VOICE_MESSAGE) && (e.content.is_some() || e.attachments.is_some()) {
            return Err(Error::VOICE_MESSAGE_EDITED);
        }
        if let Some(flags) = e.flags {
            let suppressed = flags & MessageFlags::SUPPRESS_EMBEDS.bits();
            tx.run("UPDATE messages SET flags = (flags & ~4) | ? WHERE id = ?", [suppressed.db(), message.db()])?;
        }
        let mut left = old.attachments.len();
        if let Some(kept) = e.attachments {
            for a in old.attachments.iter().filter(|a| !kept.iter().any(|k| k.id == a.id)) {
                let sql = "DELETE FROM attachments WHERE id = ? RETURNING blob";
                let blobs = tx.all(sql, [a.id.db()], |r| r.get(0))?;
                tx.release(blobs)?;
                left -= 1;
            }
        }
        let content = e.content.as_deref().unwrap_or(&old.content);
        if content.trim().is_empty() && left == 0 && old.poll.is_none() && old.sticker_items.is_empty() {
            return Err(Error::EMPTY_MESSAGE);
        }
        if content != old.content {
            tx.edit_content(&access, message, content, e.allowed_mentions.as_ref())?;
        }
        tx.updated(me.user, &access, message).map(Json)
    })
    .await
}

async fn delete_one(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        let old = tx.message(me.user, id, message)?;
        if old.author.id != me.user {
            access.require(Permissions::MANAGE_MESSAGES)?;
        }
        remove(tx, id, &[message])?;
        let guild_id = access.channel.guild_id;
        let event = gateway::MessageDelete { id: message, channel_id: id, guild_id };
        tx.emit(access.audience(), "MESSAGE_DELETE", &event)?;
        if let Some(guild) = guild_id.filter(|_| old.author.id != me.user) {
            let options = json!({"channel_id": id, "count": "1"});
            tx.audit(&me, guild, audit::MESSAGE_DELETE, old.author.id, Vec::new(), options)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

fn remove(tx: &mut Tx, channel: Snowflake, messages: &[Snowflake]) -> Result<Vec<Snowflake>> {
    let mut removed = Vec::new();
    for id in messages {
        let of_channel = [id.db(), channel.db()];
        let blobs = tx.blobs("m.id = ? AND m.channel_id = ?", of_channel)?;
        if tx.run("DELETE FROM messages WHERE id = ? AND channel_id = ?", of_channel)? > 0 {
            removed.push(*id);
            tx.release(blobs)?;
        }
    }
    let sql = "UPDATE channels SET message_count = max(message_count - ?, 0) WHERE id = ?";
    tx.run(sql, (removed.len() as i64, channel.db()))?;
    Ok(removed)
}

/// Deletes messages of one guild channel or thread and announces it once.
/// Returns how many there were.
pub fn delete_many(tx: &mut Tx, channel_id: Snowflake, messages: &[Snowflake]) -> Result<usize> {
    let ids = remove(tx, channel_id, messages)?;
    let count = ids.len();
    let Some(channel) = store::channel(tx, channel_id)? else { return Ok(count) };
    let Some(guild_id) = channel.guild_id else { return Ok(count) };
    let only =
        (channel.kind == ChannelKind::PrivateThread).then(|| store::thread_members(tx, channel_id)).transpose()?;
    let anchor = channel.parent_id.filter(|_| channel.kind.is_thread()).unwrap_or(channel_id);
    let event = gateway::MessageDeleteBulk { ids, channel_id, guild_id: Some(guild_id) };
    tx.emit(Audience::Channel { guild: guild_id, channel: anchor, only }, "MESSAGE_DELETE_BULK", &event)?;
    Ok(count)
}

#[derive(Deserialize)]
struct DeleteBulk {
    messages: Vec<Snowflake>,
}

async fn delete_bulk(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(d): In<DeleteBulk>,
) -> Result<StatusCode> {
    if d.messages.len() > 100 {
        return Err(Error::field("messages", "BASE_TYPE_MAX_LENGTH", "Must be 100 or fewer in length."));
    }
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        let guild = access.guild()?.id;
        access.require(Permissions::MANAGE_MESSAGES)?;
        let count = delete_many(tx, id, &d.messages)?;
        if count > 0 {
            let options = json!({"count": count.to_string()});
            tx.audit(&me, guild, audit::MESSAGE_BULK_DELETE, id, Vec::new(), options)?;
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

// ---- Read states ----------------------------------------------------------

#[derive(Default, Deserialize)]
#[serde(default)]
struct Ack {
    /// The user marked the message as unread on purpose.
    manual: Option<bool>,
    mention_count: Option<u32>,
}

fn mark_read(tx: &mut Tx, user: Snowflake, channel_id: Snowflake, message_id: Snowflake, ack: &Ack) -> Result<()> {
    let manual = ack.manual == Some(true);
    let mentions = if manual { ack.mention_count.unwrap_or(0) } else { 0 };
    // Two devices may answer in any order: only a deliberate action goes back.
    let changed = tx.run(
        "INSERT INTO read_states (user_id, channel_id, last_message_id, mention_count) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO UPDATE SET last_message_id = excluded.last_message_id, mention_count = excluded.mention_count
         WHERE ?5 OR excluded.last_message_id >= last_message_id",
        (user.db(), channel_id.db(), message_id.db(), mentions, manual),
    )?;
    if changed == 0 {
        return Ok(());
    }
    let event = gateway::MessageAck { channel_id, message_id, mention_count: Some(mentions), manual };
    tx.emit(Audience::user(user), "MESSAGE_ACK", &event)
}

async fn ack(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, message)): P<(Snowflake, Snowflake)>,
    In(ack): In<Ack>,
) -> Result<Json<Value>> {
    app.write(move |tx| {
        tx.access(me.user, id)?;
        mark_read(tx, me.user, id, message, &ack)?;
        Ok(Json(json!({"token": null})))
    })
    .await
}

#[derive(Deserialize)]
struct AckBulk {
    read_states: Vec<AckEntry>,
}

#[derive(Deserialize)]
struct AckEntry {
    channel_id: Snowflake,
    message_id: Snowflake,
}

async fn ack_bulk(State(app): State<Arc<App>>, me: Login, In(bulk): In<AckBulk>) -> Result<StatusCode> {
    app.write(move |tx| {
        for entry in bulk.read_states.iter().take(1000) {
            // A channel that vanished in the meantime must not fail the others.
            match tx.access(me.user, entry.channel_id) {
                Ok(_) => mark_read(tx, me.user, entry.channel_id, entry.message_id, &Ack::default())?,
                Err(Error::Known(..)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct MentionsPage {
    before: Option<Snowflake>,
    limit: Option<u32>,
}

/// Recent messages naming the user, in channels they can still see.
async fn mentions(State(app): State<Arc<App>>, me: Login, Q(page): Q<MentionsPage>) -> Result<Json<Vec<Message>>> {
    app.limits.check(limit::SEARCH, me.user)?;
    app.read(move |cx| {
        let limit = page.limit.unwrap_or(25).clamp(1, 100) as usize;
        let (user, before) = (me.user.db(), page.before.map_or(i64::MAX, ToDb::db));
        let recent = cx.messages(
            me.user,
            "m.id < ?2 AND m.id > ?3 AND (m.author_id <> ?1 OR m.webhook_id IS NOT NULL) AND m.mentions IS NOT NULL
             AND EXISTS (SELECT 1 FROM json_each(m.mentions) WHERE value = CAST(?1 AS TEXT))
             ORDER BY m.id DESC LIMIT 200",
            [user, before, Snowflake::from_timestamp_ms(now_ms() - 14 * 86_400_000).db()],
        )?;
        let mut visible = Vec::new();
        for message in recent {
            if visible.len() < limit && can_read(cx, me.user, message.channel_id)? {
                visible.push(message);
            }
        }
        Ok(Json(visible))
    })
    .await
}

pub fn can_read(cx: &Ctx, user: Snowflake, channel: Snowflake) -> Result<bool> {
    match cx.access(user, channel) {
        Ok(access) => Ok(access.can(Permissions::READ_MESSAGE_HISTORY)),
        Err(Error::Known(..)) => Ok(false),
        Err(e) => Err(e),
    }
}

// ---- Files ----------------------------------------------------------------

#[derive(Deserialize)]
struct Reserve {
    files: Vec<AnnouncedFile>,
}

#[derive(Deserialize)]
struct AnnouncedFile {
    #[serde(default)]
    id: Value,
    filename: String,
    file_size: u64,
}

async fn reserve(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(r): In<Reserve>,
) -> Result<Json<Value>> {
    app.limits.check(limit::UPLOAD, me.user)?;
    if r.files.is_empty() || r.files.len() > MAX_FILES {
        return Err(Error::field("files", "BASE_TYPE_BAD_LENGTH", "Must be between 1 and 10 in length."));
    }
    app.write(move |tx| {
        tx.access_with(me.user, id, Permissions::ATTACH_FILES)?;
        let (ids, files): (Vec<_>, Vec<_>) =
            r.files.into_iter().map(|f| (f.id, Upload { filename: f.filename, size: f.file_size })).unzip();
        let blobs = media::reserve(tx, me.user, &files)?;
        let url = &tx.app.urls.http;
        let slots: Vec<_> = ids
            .into_iter()
            .zip(blobs)
            .map(|(id, blob)| json!({"id": id, "upload_url": format!("{url}/uploads/{blob}"), "upload_filename": blob}))
            .collect();
        Ok(Json(json!({"attachments": slots})))
    })
    .await
}

async fn cancel_upload(State(app): State<Arc<App>>, me: Login, P(blob): P<String>) -> Result<StatusCode> {
    app.write(move |tx| match forget_upload(tx, me.user, blob)? {
        true => Ok(StatusCode::NO_CONTENT),
        false => Err(Error::UNKNOWN_UPLOAD),
    })
    .await
}

/// Deletes a file that waits for its message. Returns false if there is none.
fn forget_upload(tx: &mut Tx, user: Snowflake, blob: String) -> Result<bool> {
    let found = tx.run("DELETE FROM uploads WHERE blob = ? AND user_id = ?", (&blob, user.db()))? > 0;
    if found {
        tx.delete_blobs(vec![blob]);
    }
    Ok(found)
}

#[derive(Deserialize)]
struct RefreshUrls {
    attachment_urls: Vec<String>,
}

/// Links do not expire here.
async fn refresh_urls(_: Login, In(r): In<RefreshUrls>) -> Json<Value> {
    let urls: Vec<_> = r.attachment_urls.iter().map(|u| json!({"original": u, "refreshed": u})).collect();
    Json(json!({"refreshed_urls": urls}))
}
