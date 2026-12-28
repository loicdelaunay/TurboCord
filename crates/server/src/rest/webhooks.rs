//! Webhooks: an address that lets a program write in a channel.

use super::{In, MAX_PICTURE_BODY, P, Q, audit, messages, name, text};
use crate::{
    app::{Access, App, Ctx, Tx},
    auth::Login,
    error::{Error, Result},
    hub::Audience,
    id::{hex, random},
    limit,
    store::{self, RowExt, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::{audit as action, double_option, *};

const MAX_PER_CHANNEL: u32 = 15;
const MAX_EMBEDS: usize = 10;
const MAX_EMBED_TEXT: usize = 6000;

pub fn router() -> Router<Arc<App>> {
    let pictures = DefaultBodyLimit::max(MAX_PICTURE_BODY);
    Router::new()
        .route("/channels/{id}/webhooks", get(of_channel).post(create).layer(pictures))
        .route("/guilds/{id}/webhooks", get(of_guild))
        .route("/webhooks/{id}", get(read).patch(edit).delete(delete).layer(pictures))
        // Knowing the token is enough for these.
        .route(
            "/webhooks/{id}/{token}",
            get(read_with_token).delete(delete_with_token).post(execute).layer(DefaultBodyLimit::disable()),
        )
}

pub struct Stored {
    pub id: Snowflake,
    pub guild: Snowflake,
    pub channel: Snowflake,
    creator: Snowflake,
    name: String,
    avatar: Option<String>,
    token: String,
}

fn select(cx: &Ctx, filter: &str, id: Snowflake) -> Result<Vec<Stored>> {
    let sql = format!(
        "SELECT id, guild_id, channel_id, user_id, name, avatar, token FROM webhooks WHERE {filter} = ? ORDER BY id"
    );
    Ok(cx.all(&sql, [id.db()], |r| {
        Ok(Stored {
            id: r.id(0)?,
            guild: r.id(1)?,
            channel: r.id(2)?,
            creator: r.id(3)?,
            name: r.get(4)?,
            avatar: r.get(5)?,
            token: r.get(6)?,
        })
    })?)
}

pub fn find(cx: &Ctx, id: Snowflake) -> Result<Option<Stored>> {
    Ok(select(cx, "id", id)?.pop())
}

impl Stored {
    /// Without what allows to use it.
    pub fn public(&self) -> Webhook {
        Webhook {
            id: self.id,
            kind: 1,
            channel_id: Some(self.channel),
            guild_id: Some(self.guild),
            name: Some(self.name.clone()),
            avatar: self.avatar.clone(),
            ..Default::default()
        }
    }

    fn full(&self, cx: &Ctx) -> Result<Value> {
        let mut hook = self.public();
        hook.user = store::user(cx, self.creator)?;
        hook.url = Some(format!("{}/api/webhooks/{}/{}", cx.app.urls.http, self.id, self.token));
        let mut value = serde_json::to_value(hook)?;
        value["token"] = json!(self.token);
        value["application_id"] = Value::Null;
        Ok(value)
    }
}

/// One that `me` manages. Hidden channels keep theirs secret.
fn managed(cx: &Ctx, me: &Login, id: Snowflake) -> Result<Stored> {
    let hook = find(cx, id)?.ok_or(Error::UNKNOWN_WEBHOOK)?;
    match cx.access_with(me.user, hook.channel, Permissions::MANAGE_WEBHOOKS) {
        Ok(_) => Ok(hook),
        Err(Error::Known(404, ..)) => Err(Error::UNKNOWN_WEBHOOK),
        Err(e) => Err(e),
    }
}

fn changed(tx: &mut Tx, guild_id: Snowflake, channel_id: Snowflake) -> Result<()> {
    let perms = Permissions::MANAGE_WEBHOOKS;
    let managers = Audience::Holders { guild: guild_id, channel: Some(channel_id), perms };
    tx.emit(managers, "WEBHOOKS_UPDATE", &gateway::WebhooksUpdate { guild_id, channel_id })
}

async fn of_channel(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<Value>>> {
    app.read(move |cx| {
        cx.access_with(me.user, id, Permissions::MANAGE_WEBHOOKS)?;
        select(cx, "channel_id", id)?.iter().map(|h| h.full(cx)).collect::<Result<_>>().map(Json)
    })
    .await
}

async fn of_guild(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<Value>>> {
    app.read(move |cx| {
        let guild = cx.guild_with(me.user, id, Permissions::MANAGE_WEBHOOKS)?;
        let shown = |h: &&Stored| guild.channel_permissions(me.user, h.channel).contains(Permissions::MANAGE_WEBHOOKS);
        select(cx, "guild_id", id)?.iter().filter(shown).map(|h| h.full(cx)).collect::<Result<_>>().map(Json)
    })
    .await
}

#[derive(Deserialize)]
struct NewWebhook {
    name: String,
    #[serde(default)]
    avatar: Option<String>,
}

/// A webhook belongs to a channel that has messages, or posts.
fn require_writable(access: &Access) -> Result<()> {
    let kind = access.channel.kind;
    if !kind.is_thread() && (kind.has_messages() || kind.is_forum()) { Ok(()) } else { Err(Error::NOT_A_TEXT_CHANNEL) }
}

async fn create(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(new): In<NewWebhook>,
) -> Result<Json<Value>> {
    let user = me.user;
    app.read(move |cx| cx.access_with(user, id, Permissions::MANAGE_WEBHOOKS).map(drop)).await?;
    let name = name("name", &new.name, 80)?;
    let avatar = app.read_picture_change("avatar", Some(new.avatar)).await?.flatten();
    app.write(move |tx| {
        let access = tx.access_with(me.user, id, Permissions::MANAGE_WEBHOOKS)?;
        let guild = access.guild()?.id;
        require_writable(&access)?;
        if tx.value::<u32>("SELECT count(*) FROM webhooks WHERE channel_id = ?", [id.db()])? >= MAX_PER_CHANNEL {
            return Err(Error::TOO_MANY_WEBHOOKS);
        }
        let hook = tx.app.ids.next();
        tx.run(
            "INSERT INTO webhooks (id, guild_id, channel_id, user_id, name, token) VALUES (?, ?, ?, ?, ?, ?)",
            (hook.db(), guild.db(), id.db(), me.user.db(), name, hex(&random::<32>())),
        )?;
        if avatar.is_some() {
            tx.set_picture("webhooks", "avatar", hook, avatar.as_ref())?;
        }
        let stored = find(tx, hook)?.ok_or(Error::UNKNOWN_WEBHOOK)?;
        let kind = (action::WEBHOOK_CREATE, audit::WEBHOOK);
        tx.audit_change(&me, guild, kind, hook, None, Some(&stored.public()))?;
        changed(tx, guild, id)?;
        stored.full(tx).map(Json)
    })
    .await
}

async fn read(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Value>> {
    app.read(move |cx| managed(cx, &me, id)?.full(cx).map(Json)).await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EditWebhook {
    name: Option<String>,
    #[serde(deserialize_with = "double_option")]
    avatar: Option<Option<String>>,
    channel_id: Option<Snowflake>,
}

async fn edit(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(e): In<EditWebhook>,
) -> Result<Json<Value>> {
    let check = me.clone();
    app.read(move |cx| managed(cx, &check, id).map(drop)).await?;
    let new_name = e.name.map(|n| name("name", &n, 80)).transpose()?;
    let avatar = app.read_picture_change("avatar", e.avatar).await?;
    app.write(move |tx| {
        let old = managed(tx, &me, id)?;
        if let Some(channel) = e.channel_id.filter(|c| *c != old.channel) {
            let access = tx.access_with(me.user, channel, Permissions::MANAGE_WEBHOOKS)?;
            if access.channel.guild_id != Some(old.guild) || access.channel.kind.is_thread() {
                return Err(Error::UNKNOWN_CHANNEL);
            }
            require_writable(&access)?;
            tx.run("UPDATE webhooks SET channel_id = ? WHERE id = ?", [channel.db(), id.db()])?;
            changed(tx, old.guild, channel)?;
        }
        if let Some(name) = new_name {
            tx.run("UPDATE webhooks SET name = ? WHERE id = ?", (name, id.db()))?;
        }
        if let Some(picture) = &avatar {
            tx.set_picture("webhooks", "avatar", id, picture.as_ref())?;
        }
        let new = find(tx, id)?.ok_or(Error::UNKNOWN_WEBHOOK)?;
        let kind = (action::WEBHOOK_UPDATE, audit::WEBHOOK);
        tx.audit_change(&me, old.guild, kind, id, Some(&old.public()), Some(&new.public()))?;
        changed(tx, old.guild, old.channel)?;
        new.full(tx).map(Json)
    })
    .await
}

fn remove(tx: &mut Tx, hook: &Stored) -> Result<StatusCode> {
    tx.run("DELETE FROM webhooks WHERE id = ?", [hook.id.db()])?;
    tx.tidy_pictures(hook.id)?;
    changed(tx, hook.guild, hook.channel)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<StatusCode> {
    app.write(move |tx| {
        let hook = managed(tx, &me, id)?;
        let kind = (action::WEBHOOK_DELETE, audit::WEBHOOK);
        tx.audit_change(&me, hook.guild, kind, id, Some(&hook.public()), None)?;
        remove(tx, &hook)
    })
    .await
}

// ---- With the token -------------------------------------------------------

fn with_token(cx: &Ctx, id: Snowflake, token: &str) -> Result<Stored> {
    let hook = find(cx, id)?.ok_or(Error::UNKNOWN_WEBHOOK)?;
    if hook.token == token { Ok(hook) } else { Err(Error::INVALID_WEBHOOK_TOKEN) }
}

async fn read_with_token(State(app): State<Arc<App>>, P((id, token)): P<(Snowflake, String)>) -> Result<Json<Value>> {
    app.read(move |cx| {
        let mut hook = with_token(cx, id, &token)?.full(cx)?;
        // Whoever has the address need not know who made it.
        hook["user"] = Value::Null;
        Ok(Json(hook))
    })
    .await
}

async fn delete_with_token(State(app): State<Arc<App>>, P((id, token)): P<(Snowflake, String)>) -> Result<StatusCode> {
    app.write(move |tx| {
        let hook = with_token(tx, id, &token)?;
        remove(tx, &hook)
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Execution {
    wait: Option<bool>,
    thread_id: Option<Snowflake>,
}

const ALLOWED: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::SEND_MESSAGES)
    .union(Permissions::EMBED_LINKS)
    .union(Permissions::ATTACH_FILES)
    .union(Permissions::MENTION_EVERYONE);

/// The channel of a webhook, or one of its public threads.
fn destination(cx: &Ctx, hook: &Stored, thread: Option<Snowflake>) -> Result<Access> {
    let channel = store::channel(cx, thread.unwrap_or(hook.channel))?.ok_or(Error::UNKNOWN_CHANNEL)?;
    if thread.is_some() && (channel.parent_id != Some(hook.channel) || channel.kind == ChannelKind::PrivateThread) {
        return Err(Error::UNKNOWN_CHANNEL);
    }
    if channel.kind.is_forum() {
        return Err(Error::WEBHOOK_NEEDS_THREAD);
    }
    if channel.thread_metadata.as_ref().is_some_and(|m| m.locked) {
        return Err(Error::THREAD_LOCKED);
    }
    Ok(Access { channel, perms: ALLOWED, guild: Some(cx.guild(hook.guild)?), people: Vec::new() })
}

async fn execute(
    State(app): State<Arc<App>>,
    P((id, token)): P<(Snowflake, String)>,
    Q(q): Q<Execution>,
    request: Request,
) -> Result<Response> {
    let secret = token.clone();
    let creator = app.read(move |cx| with_token(cx, id, &secret).map(|h| h.creator)).await?;
    // After the token: the number of a webhook is in every message it sends, and
    // whoever read it could use up its share.
    app.limits.check(limit::WEBHOOK, id)?;
    // Files count in the space of who created the webhook.
    let mut message = messages::read_message(&app, creator, request).await?;
    let username = message.username.take();
    let embeds = clean_embeds(message.embeds.take().unwrap_or_default())?;
    let sent = app
        .write(move |tx| {
            // It may have been deleted while the files arrived.
            let hook = with_token(tx, id, &token)?;
            let access = destination(tx, &hook, q.thread_id)?;
            let name = text("username", username, 80)?.unwrap_or(hook.name);
            let draft = crate::messages::Draft {
                webhook: Some((id, name)),
                embeds,
                reference: None,
                kind: MessageKind::Default,
                ..message.into_draft()?
            };
            tx.post(hook.creator, &access, draft)
        })
        .await?;
    Ok(if q.wait == Some(true) { Json(sent).into_response() } else { StatusCode::NO_CONTENT.into_response() })
}

/// Keeps the text of what a program sent. Pictures are left out: this server
/// does not fetch them, and clients would tell their address to whoever hosts them.
fn clean_embeds(embeds: Vec<Embed>) -> Result<Vec<Embed>> {
    let too_long = || Error::field("embeds", "BASE_TYPE_MAX_LENGTH", "Too many embeds, or too much text in them.");
    if embeds.len() > MAX_EMBEDS {
        return Err(too_long());
    }
    let mut total = 0;
    let mut short = |text: Option<String>, max: usize| match text.filter(|t| !t.trim().is_empty()) {
        Some(text) => {
            let length = text.chars().count();
            total += length;
            if length > max || total > MAX_EMBED_TEXT { Err(too_long()) } else { Ok(Some(text)) }
        }
        None => Ok(None),
    };
    let link = |url: Option<String>| {
        url.filter(|u| u.len() <= 2048 && ["https://", "http://"].iter().any(|s| u.starts_with(s)))
    };
    let mut out = Vec::with_capacity(embeds.len());
    for e in embeds {
        let mut fields = Vec::with_capacity(e.fields.len().min(25));
        for f in e.fields.into_iter().take(25) {
            let (name, value) = (short(Some(f.name), 256)?, short(Some(f.value), 1024)?);
            fields.push(EmbedField {
                name: name.unwrap_or_default(),
                value: value.unwrap_or_default(),
                inline: f.inline,
            });
        }
        let author = e.author.unwrap_or_default();
        let author = EmbedCredit { name: short(author.name, 256)?, url: link(author.url), ..Default::default() };
        let footer = short(e.footer.and_then(|f| f.name), 2048)?;
        let clean = Embed {
            kind: Some("rich".into()),
            title: short(e.title, 256)?,
            description: short(e.description, 4096)?,
            url: link(e.url),
            timestamp: e.timestamp.filter(|t| crate::id::parse_iso(t).is_some()),
            color: e.color.map(|c| c & 0xff_ffff),
            author: author.name.is_some().then_some(author),
            footer: footer.map(|name| EmbedCredit { name: Some(name), ..Default::default() }),
            fields,
            ..Default::default()
        };
        let shows = clean.title.is_some()
            || clean.description.is_some()
            || clean.author.is_some()
            || clean.footer.is_some()
            || !clean.fields.is_empty();
        if shows {
            out.push(clean);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeds_keep_their_text_only() {
        let embeds: Vec<Embed> = serde_json::from_value(json!([
            {"title": "Build", "url": "javascript:alert(1)", "color": 0xff00_00ff_u32, "timestamp": "yesterday",
             "image": {"url": "https://tracker/x.png"}, "footer": {"text": "CI", "icon_url": "https://tracker/y.png"},
             "fields": [{"name": "a", "value": "b", "inline": true}]},
            {"image": {"url": "https://tracker/x.png"}},
        ]))
        .unwrap();
        let clean = serde_json::to_value(clean_embeds(embeds).unwrap()).unwrap();
        assert_eq!(clean.as_array().unwrap().len(), 1);
        assert!(!clean.to_string().contains("tracker") && !clean.to_string().contains("javascript"));
        assert_eq!((&clean[0]["footer"]["text"], &clean[0]["color"]), (&json!("CI"), &json!(255)));
        assert_eq!((&clean[0]["fields"][0]["inline"], &clean[0]["timestamp"]), (&json!(true), &json!(null)));

        let long = |n| Embed { description: Some("a".repeat(n)), ..Default::default() };
        assert!(clean_embeds(vec![long(4097)]).is_err());
        assert!(clean_embeds(vec![long(4000), long(4000)]).is_err());
        assert!(clean_embeds(vec![long(1); 11]).is_err());
    }
}
