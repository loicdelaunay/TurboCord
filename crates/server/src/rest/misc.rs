//! Harmless answers to what clients ask by habit.

use crate::{app::App, auth::Login};
use axum::{
    Json, Router,
    http::StatusCode,
    routing::{get, post},
};
use serde_json::json;
use std::sync::Arc;

pub fn router() -> Router<Arc<App>> {
    let mut router = Router::new()
        .route("/science", post(async || StatusCode::NO_CONTENT))
        .route("/metrics", post(async || StatusCode::NO_CONTENT))
        .route("/experiments", get(async || Json(json!({"assignments": [], "guild_experiments": []}))))
        .route("/auth/location-metadata", get(async || Json(json!({"consent_required": false}))))
        .route("/auth/fingerprint", post(async || Json(json!({"fingerprint": "0"}))));
    // Features that do not exist here look unused instead of failing.
    for (path, answer) in [
        ("/users/@me/connections", json!([])),
        ("/users/@me/affinities/users", json!({"user_affinities": []})),
        ("/users/@me/affinities/guilds", json!({"guild_affinities": []})),
        ("/users/@me/library", json!([])),
        ("/users/@me/billing/subscriptions", json!([])),
        ("/users/@me/application-command-index", json!({"applications": [], "application_commands": []})),
        ("/guilds/{id}/application-command-index", json!({"applications": [], "application_commands": []})),
        ("/channels/{id}/application-command-index", json!({"applications": [], "application_commands": []})),
        ("/guilds/{id}/stickers", json!([])),
        ("/guilds/{id}/scheduled-events", json!([])),
        ("/guilds/{id}/webhooks", json!([])),
        ("/guilds/{id}/integrations", json!([])),
        ("/channels/{id}/webhooks", json!([])),
        ("/sticker-packs", json!({"sticker_packs": []})),
        ("/gifs/trending", json!({"categories": [], "gifs": []})),
        ("/gifs/search", json!([])),
        ("/soundboard-default-sounds", json!([])),
        ("/voice/regions", json!([])),
    ] {
        router = router.route(path, get(async move |_: Login| Json(answer)));
    }
    router
}
