//! Invitations to a guild.

use super::{In, P, audit, instance};
use crate::{
    app::{App, Ctx, Tx},
    auth::Login,
    error::{Error, Result},
    hub::Audience,
    id::{code, iso, now_ms},
    limit,
    net::ClientIp,
    store::{self, RowExt, Sql, ToDb},
};
use axum::{Json, Router, extract::State, routing::get};
use rusqlite::{Connection, Row};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use turbocord_model::{audit as action, *};

const MAX_INVITES: u32 = 500;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/invites/{code}", get(lookup).post(accept).delete(revoke))
        .route("/channels/{id}/invites", get(of_channel).post(create))
        .route("/guilds/{id}/invites", get(of_guild))
}

pub struct Stored {
    code: String,
    pub guild: Snowflake,
    channel: Snowflake,
    inviter: Snowflake,
    created_at: u64,
    max_age: u32,
    max_uses: u32,
    uses: u32,
}

const COLUMNS: &str = "code, guild_id, channel_id, inviter_id, created_at, max_age, max_uses, uses";

fn read(r: &Row) -> rusqlite::Result<Stored> {
    Ok(Stored {
        code: r.get(0)?,
        guild: r.id(1)?,
        channel: r.id(2)?,
        inviter: r.id(3)?,
        created_at: r.uint(4)?,
        max_age: r.get(5)?,
        max_uses: r.get(6)?,
        uses: r.get(7)?,
    })
}

const VALID: &str = "(max_uses = 0 OR uses < max_uses) AND (max_age = 0 OR created_at + max_age * 1000 > ";

/// An invitation may be pasted as a link.
pub fn bare_code(input: &str) -> &str {
    input.trim().trim_end_matches('/').rsplit('/').next().unwrap_or("")
}

pub fn valid(conn: &Connection, code: &str) -> Result<Option<Stored>> {
    let sql = format!("SELECT {COLUMNS} FROM invites WHERE code = ? AND {VALID} ?)");
    Ok(conn.one(&sql, (code, now_ms().db()), read)?)
}

pub fn count_use(conn: &Connection, code: &str) -> Result<()> {
    conn.run("UPDATE invites SET uses = uses + 1 WHERE code = ?", [code])?;
    Ok(())
}

/// As the audit log describes it.
fn recorded(s: &Stored) -> Value {
    json!({
        "code": s.code, "channel_id": s.channel, "inviter_id": s.inviter,
        "max_age": s.max_age, "max_uses": s.max_uses, "uses": s.uses,
    })
}

/// What opens `id`, without saying who invites, nor where.
fn describe_guild(cx: &Ctx, code: &str, id: Snowflake, expires: Option<u64>) -> Result<Value> {
    let guild = store::guild(cx, id)?.ok_or(Error::UNKNOWN_INVITE)?;
    let state = cx.guild(id)?;
    Ok(json!({
        "type": 0, "code": code,
        "guild": {
            "id": guild.id, "name": guild.name, "icon": guild.icon, "banner": guild.banner,
            "description": guild.description, "features": guild.features, "premium_tier": 0,
        },
        "channel": null, "inviter": null, "expires_at": expires.map(iso),
        "approximate_member_count": state.members.len(),
        "approximate_presence_count": cx.app.hub.presences(state.members.keys().copied()).len(),
    }))
}

/// `counts` also gives how it was used, which only concerns its guild.
fn describe(cx: &Ctx, s: &Stored, counts: bool) -> Result<Value> {
    let channel = store::channel(cx, s.channel)?.ok_or(Error::UNKNOWN_INVITE)?;
    let expires = (s.max_age > 0).then(|| s.created_at + u64::from(s.max_age) * 1000);
    let mut out = describe_guild(cx, &s.code, s.guild, expires)?;
    out["channel"] = json!({"id": channel.id, "name": channel.name, "type": channel.kind});
    out["inviter"] = json!(store::user(cx, s.inviter)?);
    if counts {
        out["uses"] = json!(s.uses);
        out["max_uses"] = json!(s.max_uses);
        out["max_age"] = json!(s.max_age);
        out["created_at"] = json!(iso(s.created_at));
    }
    Ok(out)
}

fn managers(s: &Stored) -> Audience {
    Audience::Holders { guild: s.guild, channel: Some(s.channel), perms: Permissions::MANAGE_CHANNELS }
}

/// Needs no account: someone may look at it before registering.
async fn lookup(State(app): State<Arc<App>>, ClientIp(ip): ClientIp, P(code): P<String>) -> Result<Json<Value>> {
    app.limits.check(limit::INVITE_LOOKUP, ip)?;
    app.read(move |cx| match valid(cx, &code)? {
        Some(invite) => describe(cx, &invite, false).map(Json),
        None => {
            let (guild, expires) = instance::invited_guild(cx, &code)?.ok_or(Error::UNKNOWN_INVITE)?;
            describe_guild(cx, &code, guild, expires).map(Json)
        }
    })
    .await
}

async fn accept(
    State(app): State<Arc<App>>,
    ClientIp(ip): ClientIp,
    me: Login,
    P(code): P<String>,
) -> Result<Json<Value>> {
    app.limits.check(limit::INVITE_LOOKUP, ip)?;
    app.write(move |tx| {
        let Some(invite) = valid(tx, &code)? else {
            // An invitation to this server that also opens a guild serves those
            // who already have their account.
            let (guild, expires) = instance::invited_guild(tx, &code)?.ok_or(Error::UNKNOWN_INVITE)?;
            if tx.join_guild(guild, me.user)? {
                instance::redeem_invite(tx, &code)?;
            }
            return describe_guild(tx, &code, guild, expires).map(Json);
        };
        if tx.join_guild(invite.guild, me.user)? {
            count_use(tx, &code)?;
        }
        describe(tx, &invite, false).map(Json)
    })
    .await
}

#[derive(Deserialize)]
#[serde(default)]
struct NewInvite {
    max_age: u32,
    max_uses: u32,
}

impl Default for NewInvite {
    fn default() -> Self {
        Self { max_age: 86_400, max_uses: 0 }
    }
}

async fn create(
    State(app): State<Arc<App>>,
    me: Login,
    P(channel): P<Snowflake>,
    In(new): In<NewInvite>,
) -> Result<Json<Value>> {
    app.write(move |tx| {
        let access = tx.access_with(me.user, channel, Permissions::CREATE_INSTANT_INVITE)?;
        let guild = access.guild()?.id;
        prune(tx, guild)?;
        if tx.value::<u32>("SELECT count(*) FROM invites WHERE guild_id = ?", [guild.db()])? >= MAX_INVITES {
            return Err(Error::TOO_MANY_INVITES);
        }
        let stored = Stored {
            code: code::<8>(),
            guild,
            channel: access.anchor(),
            inviter: me.user,
            created_at: now_ms(),
            max_age: new.max_age.min(365 * 86_400),
            max_uses: new.max_uses.min(10_000),
            uses: 0,
        };
        tx.run(
            &format!("INSERT INTO invites ({COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?, 0)"),
            (
                &stored.code,
                guild.db(),
                stored.channel.db(),
                me.user.db(),
                stored.created_at.db(),
                stored.max_age,
                stored.max_uses,
            ),
        )?;
        let mut invite = describe(tx, &stored, true)?;
        let reply = invite.clone();
        invite["guild_id"] = json!(guild);
        invite["channel_id"] = json!(stored.channel);
        tx.emit(managers(&stored), "INVITE_CREATE", &invite)?;
        let kind = (action::INVITE_CREATE, audit::INVITE);
        tx.audit_change(&me, guild, kind, stored.channel, None, Some(&recorded(&stored)))?;
        Ok(Json(reply))
    })
    .await
}

fn prune(tx: &Tx, guild: Snowflake) -> Result<()> {
    let sql = format!("DELETE FROM invites WHERE guild_id = ? AND NOT ({VALID} ?))");
    tx.run(&sql, [guild.db(), now_ms().db()])?;
    Ok(())
}

fn list(cx: &Ctx, column: &str, id: Snowflake, shown: impl Fn(Snowflake) -> bool) -> Result<Json<Vec<Value>>> {
    let sql = format!("SELECT {COLUMNS} FROM invites WHERE {column} = ? AND {VALID} ?) ORDER BY created_at DESC");
    let all = cx.all(&sql, [id.db(), now_ms().db()], read)?;
    all.iter().filter(|s| shown(s.channel)).map(|s| describe(cx, s, true)).collect::<Result<_>>().map(Json)
}

async fn of_channel(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<Value>>> {
    app.read(move |cx| {
        cx.access_with(me.user, id, Permissions::MANAGE_CHANNELS)?;
        list(cx, "channel_id", id, |_| true)
    })
    .await
}

async fn of_guild(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<Value>>> {
    app.read(move |cx| {
        let guild = cx.guild_with(me.user, id, Permissions::MANAGE_GUILD)?;
        list(cx, "guild_id", id, |channel| guild.can_see(me.user, channel))
    })
    .await
}

async fn revoke(State(app): State<Arc<App>>, me: Login, P(code): P<String>) -> Result<Json<Value>> {
    app.write(move |tx| {
        let invite = valid(tx, &code)?.ok_or(Error::UNKNOWN_INVITE)?;
        let guild = tx.guild_of(me.user, invite.guild).map_err(|_| Error::UNKNOWN_INVITE)?;
        let manages = guild.permissions(me.user).contains(Permissions::MANAGE_GUILD)
            || guild.channel_permissions(me.user, invite.channel).contains(Permissions::MANAGE_CHANNELS);
        if !manages && invite.inviter != me.user {
            return Err(Error::MISSING_PERMISSIONS);
        }
        let reply = describe(tx, &invite, true)?;
        tx.run("DELETE FROM invites WHERE code = ?", [&code])?;
        let event = json!({"code": code, "guild_id": invite.guild, "channel_id": invite.channel});
        tx.emit(managers(&invite), "INVITE_DELETE", &event)?;
        let kind = (action::INVITE_DELETE, audit::INVITE);
        tx.audit_change(&me, invite.guild, kind, invite.channel, Some(&recorded(&invite)), None)?;
        Ok(Json(reply))
    })
    .await
}

#[cfg(test)]
mod tests {
    #[test]
    fn codes_may_come_as_links() {
        for input in ["abc", " https://chat.example.org/invite/abc ", "chat.example.org/invite/abc/"] {
            assert_eq!(super::bare_code(input), "abc");
        }
    }
}
