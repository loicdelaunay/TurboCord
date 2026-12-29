//! Stickers of a guild.

use super::{In, P, audit, name, text};
use crate::{
    app::{App, Ctx, Tx},
    auth::Login,
    error::{Error, Result},
    hub::Audience,
    media,
    store::{self, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, State, multipart::MultipartError},
    http::StatusCode,
    routing::get,
};
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc};
use turbocord_model::{audit as action, *};

const MAX_STICKERS: u32 = 60;
/// Of the picture as it is sent: without animation, it is then made smaller.
const MAX_BODY: usize = 9 << 20;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/guilds/{id}/stickers", get(list).post(create).layer(DefaultBodyLimit::max(MAX_BODY)))
        .route("/guilds/{id}/stickers/{sticker}", get(read).patch(edit).delete(delete))
}

async fn list(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<Sticker>>> {
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        Ok(Json(store::stickers(cx, id)?))
    })
    .await
}

async fn read(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, sticker)): P<(Snowflake, Snowflake)>,
) -> Result<Json<Sticker>> {
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        find(cx, id, sticker).map(Json)
    })
    .await
}

fn find(cx: &Ctx, guild: Snowflake, id: Snowflake) -> Result<Sticker> {
    store::stickers(cx, guild)?.into_iter().find(|s| s.id == id).ok_or(Error::UNKNOWN_STICKER)
}

fn changed(tx: &mut Tx, guild_id: Snowflake) -> Result<()> {
    let event = gateway::GuildStickers { guild_id, stickers: store::stickers(tx, guild_id)? };
    tx.emit(Audience::Guild(guild_id), "GUILD_STICKERS_UPDATE", &event)
}

fn check_name(value: &str) -> Result<String> {
    let value = name("name", value, 30)?;
    if value.chars().count() < 2 {
        return Err(Error::field("name", "BASE_TYPE_BAD_LENGTH", "Must be between 2 and 30 in length."));
    }
    Ok(value)
}

async fn create(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    mut form: Multipart,
) -> Result<(StatusCode, Json<Sticker>)> {
    let user = me.user;
    app.read(move |cx| cx.guild_with(user, id, Permissions::MANAGE_EXPRESSIONS).map(|_| ())).await?;
    let invalid = |e: MultipartError| if e.status() == 413 { Error::TOO_LARGE } else { Error::INVALID_FORM };
    let (mut fields, mut file) = (HashMap::new(), None);
    while let Some(field) = form.next_field().await.map_err(invalid)? {
        match field.name().unwrap_or_default() {
            "file" => file = Some(field.bytes().await.map_err(invalid)?),
            key @ ("name" | "description" | "tags") => {
                let key = key.to_owned();
                fields.insert(key, field.text().await.map_err(invalid)?);
            }
            _ => {}
        }
    }
    let title = check_name(fields.remove("name").as_deref().unwrap_or_default())?;
    let description = text("description", fields.remove("description"), 100)?.unwrap_or_default();
    let tags = name("tags", fields.remove("tags").as_deref().unwrap_or_default(), 200)?;
    let file = file.ok_or_else(|| Error::field("file", "BASE_TYPE_REQUIRED", "This field is required"))?;
    let permit = app.imaging.clone().acquire_owned().await?;
    let (format, picture) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        media::read_sticker(file.into())
    })
    .await??;
    app.write(move |tx| {
        tx.guild_with(me.user, id, Permissions::MANAGE_EXPRESSIONS)?;
        if tx.value::<u32>("SELECT count(*) FROM stickers WHERE guild_id = ?", [id.db()])? >= MAX_STICKERS {
            return Err(Error::TOO_MANY_STICKERS);
        }
        let sticker = tx.app.ids.next();
        tx.run(
            "INSERT INTO stickers (id, guild_id, name, description, tags, format) VALUES (?, ?, ?, ?, ?, ?)",
            (sticker.db(), id.db(), title, description, tags, format.code()),
        )?;
        tx.store_picture(sticker, &picture.hash, &picture)?;
        changed(tx, id)?;
        let new = find(tx, id, sticker)?;
        tx.audit_change(&me, id, (action::STICKER_CREATE, audit::STICKER), sticker, None, Some(&new))?;
        Ok((StatusCode::CREATED, Json(new)))
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Fields {
    name: Option<String>,
    description: Option<String>,
    tags: Option<String>,
}

async fn edit(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, sticker)): P<(Snowflake, Snowflake)>,
    In(f): In<Fields>,
) -> Result<Json<Sticker>> {
    let title = f.name.as_deref().map(check_name).transpose()?;
    let description = f.description.map(|d| text("description", Some(d), 100)).transpose()?;
    let tags = f.tags.map(|t| name("tags", &t, 200)).transpose()?;
    app.write(move |tx| {
        tx.guild_with(me.user, id, Permissions::MANAGE_EXPRESSIONS)?;
        let old = find(tx, id, sticker)?;
        tx.run(
            "UPDATE stickers SET name = coalesce(?, name), description = coalesce(?, description),
                    tags = coalesce(?, tags) WHERE id = ?",
            (title, description.map(Option::unwrap_or_default), tags, sticker.db()),
        )?;
        changed(tx, id)?;
        let new = find(tx, id, sticker)?;
        tx.audit_change(&me, id, (action::STICKER_UPDATE, audit::STICKER), sticker, Some(&old), Some(&new))?;
        Ok(Json(new))
    })
    .await
}

async fn delete(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, sticker)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        tx.guild_with(me.user, id, Permissions::MANAGE_EXPRESSIONS)?;
        let old = find(tx, id, sticker)?;
        tx.run("DELETE FROM stickers WHERE id = ?", [sticker.db()])?;
        tx.run("DELETE FROM images WHERE owner_id = ?", [sticker.db()])?;
        changed(tx, id)?;
        tx.audit_change(&me, id, (action::STICKER_DELETE, audit::STICKER), sticker, Some(&old), None)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}
