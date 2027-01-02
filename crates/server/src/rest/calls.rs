//! Calls in private conversations: whether one may call, and who is called. Being in a call is a
//! matter of the gateway.

use super::{In, P};
use crate::{
    app::App,
    auth::Login,
    error::{Error, Result},
    limit,
    voice::{calls, streams},
};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::{CallInfo, Snowflake, gateway::StreamKey};

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/channels/{id}/call", get(info))
        .route("/channels/{id}/call/ring", post(ring))
        .route("/channels/{id}/call/stop-ringing", post(stop_ringing))
        .route("/streams/{key}/preview", get(preview).post(set_preview))
}

/// What someone's shared screen looked like not long ago.
async fn preview(State(app): State<Arc<App>>, me: Login, P(key): P<StreamKey>) -> Result<Json<Value>> {
    let name = app.read(move |cx| streams::preview_name(cx, me.user, key)).await?;
    Ok(Json(json!({ "url": format!("{}/stream-previews/{name}.jpg", app.urls.http) })))
}

#[derive(Deserialize)]
struct Preview {
    thumbnail: String,
}

async fn set_preview(
    State(app): State<Arc<App>>,
    me: Login,
    P(key): P<StreamKey>,
    In(r): In<Preview>,
) -> Result<StatusCode> {
    if key.user != me.user {
        return Err(Error::MISSING_PERMISSIONS);
    }
    app.limits.check(limit::PREVIEW, me.user)?;
    let picture = app.read_picture("thumbnail", r.thumbnail, 512).await?;
    streams::set_preview(&app, me.user, key, picture.into_data())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn info(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<CallInfo>> {
    app.read(move |cx| Ok(Json(CallInfo { ringable: calls::is_ringable(cx, me.user, id)? }))).await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Called {
    /// Everybody else when ringing, oneself when not ringing any more.
    recipients: Option<Vec<Snowflake>>,
}

async fn ring(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>, In(r): In<Called>) -> Result<StatusCode> {
    app.write(move |tx| calls::ask(tx, me.user, id, r.recipients)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stop_ringing(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(r): In<Called>,
) -> Result<StatusCode> {
    app.write(move |tx| calls::hush(tx, me.user, id, r.recipients)).await?;
    Ok(StatusCode::NO_CONTENT)
}
