//! Calls in private conversations: whether one may call, and who is called. Being in a call is a
//! matter of the gateway.

use super::{In, P};
use crate::{app::App, auth::Login, error::Result, voice::calls};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use std::sync::Arc;
use turbocord_model::{CallInfo, Snowflake};

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/channels/{id}/call", get(info))
        .route("/channels/{id}/call/ring", post(ring))
        .route("/channels/{id}/call/stop-ringing", post(stop_ringing))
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
