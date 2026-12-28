//! Roles of a guild.

use super::{In, P, audit, name};
use crate::{
    app::{App, Tx},
    auth::Login,
    error::{Error, Result},
    guild::GuildState,
    hub::Audience,
    store::{self, Sql, ToDb},
};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, patch},
};
use serde::Deserialize;
use std::sync::Arc;
use turbocord_model::{audit as action, *};

const MAX_ROLES: usize = 250;

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/guilds/{id}/roles", get(list).post(create).patch(reorder))
        .route("/guilds/{id}/roles/{role}", patch(edit).delete(delete))
}

async fn list(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>) -> Result<Json<Vec<Role>>> {
    app.read(move |cx| {
        cx.guild_of(me.user, id)?;
        Ok(Json(store::roles(cx, id)?))
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RoleFields {
    name: Option<String>,
    permissions: Option<Permissions>,
    color: Option<u32>,
    hoist: Option<bool>,
    mentionable: Option<bool>,
}

/// Nobody can give a permission they do not have.
fn require_owned(guild: &GuildState, me: Snowflake, changed: Permissions) -> Result<()> {
    if guild.permissions(me).contains(changed) { Ok(()) } else { Err(Error::MISSING_PERMISSIONS) }
}

fn apply(tx: &Tx, role: Snowflake, f: &RoleFields) -> Result<()> {
    let id = role.db();
    if let Some(v) = &f.name {
        tx.run("UPDATE roles SET name = ? WHERE id = ?", (name("name", v, 100)?, id))?;
    }
    if let Some(v) = f.permissions {
        tx.run("UPDATE roles SET permissions = ? WHERE id = ?", [v.db(), id])?;
    }
    if let Some(v) = f.color {
        tx.run("UPDATE roles SET color = ? WHERE id = ?", (v & 0xff_ffff, id))?;
    }
    if let Some(v) = f.hoist {
        tx.run("UPDATE roles SET hoist = ? WHERE id = ?", (v, id))?;
    }
    if let Some(v) = f.mentionable {
        tx.run("UPDATE roles SET mentionable = ? WHERE id = ?", (v, id))?;
    }
    Ok(())
}

fn announce(tx: &mut Tx, guild_id: Snowflake, role: Snowflake, event: &'static str) -> Result<Role> {
    tx.touch(guild_id);
    let role = store::roles(tx, guild_id)?.into_iter().find(|r| r.id == role).ok_or(Error::UNKNOWN_ROLE)?;
    tx.emit(Audience::Guild(guild_id), event, &gateway::GuildRole { guild_id, role: role.clone() })?;
    Ok(role)
}

async fn create(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(mut fields): In<RoleFields>,
) -> Result<Json<Role>> {
    app.write(move |tx| {
        let guild = tx.guild_with(me.user, id, Permissions::MANAGE_ROLES)?;
        if guild.roles.len() >= MAX_ROLES {
            return Err(Error::TOO_MANY_ROLES);
        }
        let default = guild.roles.iter().find(|r| r.id == id).map_or(Permissions::empty(), |r| r.permissions);
        let permissions = *fields.permissions.get_or_insert(default & guild.permissions(me.user));
        require_owned(&guild, me.user, permissions)?;
        tx.run("UPDATE roles SET position = position + 1 WHERE guild_id = ? AND position > 0", [id.db()])?;
        let role = tx.app.ids.next();
        tx.run("INSERT INTO roles (id, guild_id, name, position) VALUES (?, ?, 'new role', 1)", [role.db(), id.db()])?;
        apply(tx, role, &fields)?;
        let created = announce(tx, id, role, "GUILD_ROLE_CREATE")?;
        tx.audit_change(&me, id, (action::ROLE_CREATE, audit::ROLE), role, None, Some(&created))?;
        Ok(Json(created))
    })
    .await
}

/// The role, if `me` ranks above it and manages roles. `@everyone` is at the bottom.
fn editable(guild: &GuildState, me: Snowflake, role: Snowflake) -> Result<&Role> {
    let role = guild.roles.iter().find(|r| r.id == role).ok_or(Error::UNKNOWN_ROLE)?;
    let below = role.id == guild.id || role.position < guild.rank(me);
    if below && guild.permissions(me).contains(Permissions::MANAGE_ROLES) {
        Ok(role)
    } else {
        Err(Error::MISSING_PERMISSIONS)
    }
}

async fn edit(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, role)): P<(Snowflake, Snowflake)>,
    In(mut fields): In<RoleFields>,
) -> Result<Json<Role>> {
    app.write(move |tx| {
        let guild = tx.guild_of(me.user, id)?;
        let old = editable(&guild, me.user, role)?;
        if let Some(new) = fields.permissions {
            require_owned(&guild, me.user, new ^ old.permissions)?;
        }
        if role == id {
            fields = RoleFields { permissions: fields.permissions, ..Default::default() };
        }
        apply(tx, role, &fields)?;
        let new = announce(tx, id, role, "GUILD_ROLE_UPDATE")?;
        tx.audit_change(&me, id, (action::ROLE_UPDATE, audit::ROLE), role, Some(old), Some(&new))?;
        Ok(Json(new))
    })
    .await
}

#[derive(Deserialize)]
struct Position {
    id: Snowflake,
    position: Option<i32>,
}

async fn reorder(
    State(app): State<Arc<App>>,
    me: Login,
    P(id): P<Snowflake>,
    In(positions): In<Vec<Position>>,
) -> Result<Json<Vec<Role>>> {
    app.write(move |tx| {
        let guild = tx.guild_of(me.user, id)?;
        let mut moved = Vec::new();
        for p in positions {
            let Some(position) = p.position.map(|n| n.clamp(1, 1000)) else { continue };
            let role = editable(&guild, me.user, p.id)?;
            if role.id == id || role.position == position {
                continue;
            }
            if position >= guild.rank(me.user) {
                return Err(Error::MISSING_PERMISSIONS);
            }
            tx.run("UPDATE roles SET position = ? WHERE id = ?", (position, p.id.db()))?;
            moved.push(p.id);
        }
        for role in moved {
            announce(tx, id, role, "GUILD_ROLE_UPDATE")?;
        }
        Ok(Json(store::roles(tx, id)?))
    })
    .await
}

async fn delete(
    State(app): State<Arc<App>>,
    me: Login,
    P((id, role)): P<(Snowflake, Snowflake)>,
) -> Result<StatusCode> {
    app.write(move |tx| {
        let guild = tx.guild_of(me.user, id)?;
        let old = editable(&guild, me.user, role)?;
        if role == id {
            return Err(Error::MISSING_PERMISSIONS);
        }
        tx.run("DELETE FROM overwrites WHERE kind = 0 AND target_id = ?", [role.db()])?;
        tx.run("DELETE FROM roles WHERE id = ?", [role.db()])?;
        tx.touch(id);
        let event = gateway::GuildRoleDelete { guild_id: id, role_id: role };
        tx.emit(Audience::Guild(id), "GUILD_ROLE_DELETE", &event)?;
        tx.audit_change(&me, id, (action::ROLE_DELETE, audit::ROLE), role, Some(old), None)?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}
