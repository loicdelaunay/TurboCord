//! The state of the world, as sent to a client that connects.

use super::session::{Packet, Session};
use crate::{
    app::Tx,
    auth,
    error::Result,
    id::{hex, now_ms, random},
    rest,
    store::{self, RowExt, Sql, ToDb},
    voice,
};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashSet},
    sync::Arc,
};
use turbocord_model::{
    gateway::{MergedPresences, Ready, ReadySupplemental, Versioned},
    *,
};

pub struct Opened {
    pub session: Arc<Session>,
    pub ready: String,
    pub supplemental: Arc<Packet>,
}

/// Fields that the shared types do not have, or read in part only.
#[derive(Serialize)]
struct FullReady {
    #[serde(flatten)]
    ready: Ready,
    user_settings: serde_json::Map<String, serde_json::Value>,
    user_settings_proto: String,
}

/// Clients that say so are told of the calls going on in their conversations. The others ask.
const CALLS_GOING_ON: u64 = 1 << 12;

pub fn open(tx: &mut Tx, token: &str, capabilities: u64, presence: Option<(Status, Vec<Activity>)>) -> Result<Opened> {
    let login = auth::verify(tx, token)?;
    let me = login.user;
    tx.run("UPDATE sessions SET last_used = ? WHERE id = ?", [now_ms().db(), login.id.db()])?;

    let mut ready = Ready {
        v: 9,
        user: store::full_user(tx, me, true)?.unwrap_or_default(),
        session_id: hex(&random::<16>()),
        resume_gateway_url: Some(tx.app.urls.ws.clone()),
        video_limits: tx.app.voice.is_on().then(|| tx.app.config.voice.video_limits()),
        ..Default::default()
    };
    // Users and channels referred to elsewhere in the payload.
    let (mut users, mut visible) = (BTreeSet::new(), HashSet::new());

    let ids = tx.all("SELECT guild_id FROM members WHERE user_id = ? ORDER BY joined_at", [me.db()], |r| r.id(0))?;
    let mut guilds = Vec::with_capacity(ids.len());
    for id in ids {
        let state = tx.guild(id)?;
        let Some(guild) = visible_guild(tx, &state, me)? else { continue };
        // What was read in a thread only matters to those who joined it.
        let threads = guild.threads.iter().filter(|t| t.member.is_some());
        visible.extend(guild.channels.iter().chain(threads).map(|c| c.id));
        ready.guilds.push(Some(guild));
        let own = store::member(tx, id, me)?.unwrap_or_default();
        ready.merged_members.push(vec![Member { user: None, user_id: Some(me), ..own }]);
        guilds.push(state);
    }

    ready.private_channels = conversations(tx, me)?;
    for channel in &ready.private_channels {
        visible.insert(channel.id);
        users.extend(channel.recipient_ids.iter().copied());
    }
    ready.relationships = store::relationships(tx, me)?;
    ready.users = store::users(tx, &users.into_iter().collect::<Vec<_>>())?;

    let mut read_states = tx.all(
        "SELECT channel_id, last_message_id, mention_count FROM read_states WHERE user_id = ?",
        [me.db()],
        |r| {
            Ok(ReadState {
                id: r.id(0)?,
                last_message_id: r.id(1)?,
                mention_count: r.get(2)?,
                read_state_type: Some(0),
            })
        },
    )?;
    read_states.retain(|r| visible.contains(&r.id));
    ready.read_state = Versioned::whole(read_states);
    ready.user_guild_settings = Versioned::whole(rest::notifications(tx, me)?);

    let friends = store::friends(tx, me)?;
    let others = |s: &Arc<crate::guild::GuildState>| s.members.keys().copied().filter(|u| *u != me).collect::<Vec<_>>();
    let supplemental = ReadySupplemental {
        merged_presences: MergedPresences {
            guilds: guilds.iter().map(|g| tx.app.hub.presences(others(g))).collect(),
            friends: tx.app.hub.presences(friends.iter().copied()),
        },
        // Those in a voice channel are shown before the member list is asked for.
        merged_members: ready.guilds.iter().map(|g| people_in_voice(tx, g.as_ref())).collect::<Result<_>>()?,
        lazy_private_channels: Vec::new(),
        // Said in the guilds of `READY`.
        guilds: Vec::new(),
    };

    let session = Arc::new(Session::new(ready.session_id.clone(), me, login.id));
    let (user_settings, user_settings_proto) = (rest::preferences(tx, me)?, rest::proto(tx, me, 1)?);
    let conversations: Vec<_> = ready.private_channels.iter().map(|c| c.id).collect();
    let ready = serde_json::to_string(&FullReady { ready, user_settings, user_settings_proto })?;
    let supplemental = Packet::new("READY_SUPPLEMENTAL", &supplemental)?;
    tx.app.hub.open(session.clone(), guilds, friends, presence);
    // At once, for none to be told after its end.
    for channel in conversations.into_iter().filter(|_| capabilities & CALLS_GOING_ON != 0) {
        if let Some(call) = voice::calls::announcement(tx, channel)? {
            session.push(&call);
        }
    }
    Ok(Opened { session, ready, supplemental })
}

/// The members in the voice channels of a guild, among those that are shown.
pub fn people_in_voice(cx: &crate::app::Ctx, guild: Option<&Guild>) -> Result<Vec<Member>> {
    let states = guild.map_or(&[][..], |g| &g.voice_states);
    states.iter().filter_map(|s| voice::states::member_of(cx, s).transpose()).map(|m| Ok(*m?)).collect()
}

/// A guild with the channels, voice states and threads `user` may see.
pub fn visible_guild(cx: &crate::app::Ctx, state: &crate::guild::GuildState, user: Snowflake) -> Result<Option<Guild>> {
    let Some(mut guild) = store::guild(cx, state.id)? else { return Ok(None) };
    guild.channels = store::guild_channels(cx, state.id)?;
    guild.channels.retain(|c| state.can_see(user, c.id));
    cx.app.hub.write_statuses(&mut guild.channels);
    guild.threads = cx.active_threads(state, user, None)?;
    let there = |s: &VoiceState| s.guild_id == Some(state.id) && s.channel_id.is_some_and(|c| state.can_see(user, c));
    guild.voice_states = cx.app.hub.voices(there).into_iter().map(|v| v.state).collect();
    guild.guild_scheduled_events = rest::current_events(cx, state.id)?;
    guild.joined_at = store::member(cx, state.id, user)?.and_then(|m| m.joined_at);
    Ok(Some(guild))
}

/// Open direct and group conversations, their people given by identifier.
fn conversations(conn: &rusqlite::Connection, user: Snowflake) -> anyhow::Result<Vec<Channel>> {
    let mut channels = store::channels(
        conn,
        "c.id IN (SELECT channel_id FROM recipients WHERE user_id = ? AND closed = 0) ORDER BY c.last_message_id DESC",
        [user.db()],
    )?;
    for channel in &mut channels {
        channel.recipient_ids = store::recipients(conn, channel.id)?;
        channel.recipient_ids.retain(|u| *u != user);
        channel.nicks = store::nicks(conn, channel.id)?;
    }
    Ok(channels)
}
