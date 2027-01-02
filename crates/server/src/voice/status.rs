//! A few words about what goes on in a voice channel. In memory only, like the calls: they are gone once
//! everybody has left, or with the server.

use super::states::Change;
use crate::{
    app::{App, Ctx, Tx},
    auth::Login,
    error::{Error, Result},
    gateway::session::Packet,
    hub::Audience,
    limit,
    rest::{In, P},
};
use axum::{Router, extract::State, http::StatusCode, routing::put};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use turbocord_model::{audit as action, *};

/// In characters.
const LONGEST: usize = 500;

pub fn router() -> Router<Arc<App>> {
    Router::new().route("/channels/{id}/voice-status", put(write))
}

#[derive(Deserialize)]
struct Written {
    #[serde(default)]
    status: Option<String>,
}

async fn write(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(written): In<Written>,
) -> Result<StatusCode> {
    app.limits.check(limit::VOICE_STATUS, (me.user, id))?;
    app.write(move |tx| {
        let access = tx.access(me.user, id)?;
        let guild = access.guild()?.id;
        if access.channel.kind != ChannelKind::Voice {
            return Err(Error::UNKNOWN_CHANNEL);
        }
        access.require(Permissions::SET_VOICE_CHANNEL_STATUS)?;
        // From outside, it takes someone who looks after the channel.
        if tx.app.hub.voice(me.user).is_none_or(|p| p.state.channel_id != Some(id)) {
            access.require(Permissions::MANAGE_CHANNELS)?;
        }
        let status = written.status.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if status.is_some_and(|s| s.chars().count() > LONGEST) {
            let message = format!("Must be {LONGEST} or fewer in length.");
            return Err(Error::field("status", "BASE_TYPE_MAX_LENGTH", message));
        }
        let status = status.map(str::to_owned);
        if tx.app.hub.voice_status(id) == status {
            return Ok(StatusCode::NO_CONTENT);
        }
        said(tx, &me, guild, id, status.as_deref())?;
        tx.voice(Change::Status { guild, channel: id, status });
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

fn said(tx: &mut Tx, me: &Login, guild: Snowflake, channel: Snowflake, status: Option<&str>) -> Result<()> {
    match status {
        Some(status) => {
            tx.audit(me, guild, action::VOICE_STATUS_UPDATE, channel, Vec::new(), json!({ "status": status }))
        }
        None => tx.audit(me, guild, action::VOICE_STATUS_DELETE, channel, Vec::new(), json!(null)),
    }
}

/// Changes it, and tells those who see the channel.
pub fn set(cx: &Ctx, guild: Snowflake, channel: Snowflake, status: Option<String>) -> Result<()> {
    if cx.app.hub.set_voice_status(channel, status.clone()) {
        let event = VoiceStatus { id: channel, guild_id: Some(guild), status };
        let audience = Audience::Channel { guild, channel, only: None };
        cx.app.hub.publish(&audience, &Packet::new("VOICE_CHANNEL_STATUS_UPDATE", &event)?);
    }
    Ok(())
}

/// Someone left: what the last one says is not true any more.
pub fn forget_if_empty(cx: &Ctx, guild: Snowflake, channel: Snowflake) -> Result<()> {
    if cx.app.hub.voices(|s| s.channel_id == Some(channel)).is_empty() { set(cx, guild, channel, None) } else { Ok(()) }
}
