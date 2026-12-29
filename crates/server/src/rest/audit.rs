//! The journal of what those who run a guild do.

use super::{P, Q};
use crate::{
    app::{App, Tx},
    auth::Login,
    error::Result,
    hub::Audience,
    id::now_ms,
    store::{self, RowExt, Sql, ToDb},
};
use axum::{Json, Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};
use turbocord_model::{audit::*, *};

/// How long entries are kept.
const KEPT_MS: u64 = 90 * 86_400_000;

pub fn router() -> Router<Arc<App>> {
    Router::new().route("/guilds/{id}/audit-logs", get(list))
}

/// What is worth recording of each kind of object.
pub const GUILD: &[&str] = &[
    "name",
    "description",
    "icon",
    "banner",
    "owner_id",
    "system_channel_id",
    "rules_channel_id",
    "default_message_notifications",
    "verification_level",
    "features",
];
pub const CHANNEL: &[&str] = &[
    "name",
    "type",
    "topic",
    "nsfw",
    "parent_id",
    "rate_limit_per_user",
    "permission_overwrites",
    "available_tags",
    "default_auto_archive_duration",
    "default_thread_rate_limit_per_user",
    "default_sort_order",
    "default_forum_layout",
    "default_reaction_emoji",
    "flags",
    "bitrate",
    "user_limit",
];
pub const THREAD: &[&str] =
    &["name", "type", "archived", "locked", "auto_archive_duration", "rate_limit_per_user", "applied_tags"];
pub const OVERWRITE: &[&str] = &["id", "type", "allow", "deny"];
pub const ROLE: &[&str] = &["name", "color", "hoist", "mentionable", "permissions", "icon", "unicode_emoji"];
pub const MEMBER: &[&str] = &["nick", "avatar", "communication_disabled_until"];
pub const EMOJI: &[&str] = &["name"];
pub const STICKER: &[&str] = &["name", "description", "tags"];
pub const INVITE: &[&str] = &["code", "channel_id", "inviter_id", "max_age", "max_uses", "uses"];
pub const WEBHOOK: &[&str] = &["name", "type", "channel_id", "avatar"];
pub const EVENT: &[&str] =
    &["name", "description", "scheduled_start_time", "scheduled_end_time", "status", "entity_metadata", "image"];

/// The fields that differ between two states of an object, `None` for one that
/// does not exist.
pub fn changes(before: Option<Value>, after: Option<Value>, fields: &[&str]) -> Vec<Value> {
    let read = |object: &Option<Value>, field: &str| {
        let object = object.as_ref()?;
        // Those of a thread are apart.
        let found = object.get(field).or_else(|| object.get("thread_metadata")?.get(field));
        found.filter(|v| !v.is_null()).cloned()
    };
    let change = |field: &&str| {
        let (old, new) = (read(&before, field), read(&after, field));
        if old == new {
            return None;
        }
        let suffix = if matches!(*field, "icon" | "banner" | "avatar" | "image") { "_hash" } else { "" };
        let mut change = json!({ "key": format!("{field}{suffix}") });
        for (key, value) in [("old_value", old), ("new_value", new)] {
            if let Some(value) = value {
                change[key] = value;
            }
        }
        Some(change)
    };
    fields.iter().filter_map(change).collect()
}

impl Tx<'_> {
    /// Records an action. `options` is specific to each.
    pub fn audit(
        &mut self,
        me: &Login,
        guild_id: Snowflake,
        action_type: u32,
        target: Snowflake,
        changes: Vec<Value>,
        options: Value,
    ) -> Result<()> {
        let entry = AuditEntry {
            id: self.app.ids.next(),
            action_type,
            user_id: Some(me.user),
            target_id: Some(target.to_string()),
            reason: me.reason.as_deref().map(str::to_owned),
            changes,
            options: Some(options).filter(|o| !o.is_null()),
        };
        self.run(
            "INSERT INTO audit_log (id, guild_id, user_id, action, target_id, reason, changes, options)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            (
                entry.id.db(),
                guild_id.db(),
                me.user.db(),
                action_type,
                target.db(),
                &entry.reason,
                (!entry.changes.is_empty()).then(|| serde_json::to_string(&entry.changes)).transpose()?,
                entry.options.as_ref().map(Value::to_string),
            ),
        )?;
        let old = Snowflake::from_timestamp_ms(now_ms().saturating_sub(KEPT_MS));
        self.run("DELETE FROM audit_log WHERE guild_id = ? AND id < ?", [guild_id.db(), old.db()])?;
        let readers = Audience::Holders { guild: guild_id, channel: None, perms: Permissions::VIEW_AUDIT_LOG };
        self.emit(readers, "GUILD_AUDIT_LOG_ENTRY_CREATE", &gateway::AuditLogEntry { guild_id, entry })
    }

    /// Records the creation, the change or the deletion of an object, depending
    /// on which of its two states exists. A change of nothing is not recorded.
    pub fn audit_change<T: Serialize>(
        &mut self,
        me: &Login,
        guild: Snowflake,
        (action, fields): (u32, &[&str]),
        target: Snowflake,
        before: Option<&T>,
        after: Option<&T>,
    ) -> Result<()> {
        let read = |object: Option<&T>| object.map(serde_json::to_value).transpose();
        let changes = changes(read(before)?, read(after)?, fields);
        if changes.is_empty() && before.is_some() && after.is_some() {
            return Ok(());
        }
        self.audit(me, guild, action, target, changes, Value::Null)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Page {
    user_id: Option<Snowflake>,
    target_id: Option<Snowflake>,
    action_type: Option<u32>,
    before: Option<Snowflake>,
    after: Option<Snowflake>,
    limit: Option<u32>,
}

/// Most recent first, unless read forwards with `after`.
async fn list(State(app): State<Arc<App>>, me: Login, P(id): P<Snowflake>, Q(page): Q<Page>) -> Result<Json<Value>> {
    app.read(move |cx| {
        let guild = cx.guild_with(me.user, id, Permissions::VIEW_AUDIT_LOG)?;
        let order = if page.after.is_some() { "ASC" } else { "DESC" };
        let sql = format!(
            "SELECT id, user_id, action, target_id, reason, changes, options FROM audit_log
             WHERE guild_id = ?1 AND id < ?2 AND id > ?3 AND (?4 IS NULL OR user_id = ?4)
             AND (?5 IS NULL OR target_id = ?5) AND (?6 IS NULL OR action = ?6) ORDER BY id {order} LIMIT ?7"
        );
        let params = (
            id.db(),
            page.before.map_or(i64::MAX, ToDb::db),
            page.after.map_or(0, ToDb::db),
            page.user_id.map(ToDb::db),
            page.target_id.map(ToDb::db),
            page.action_type,
            page.limit.unwrap_or(50).clamp(1, 100),
        );
        let entries = cx.all(&sql, params, |r| {
            Ok(AuditEntry {
                id: r.id(0)?,
                user_id: r.opt_id(1)?,
                action_type: r.get(2)?,
                target_id: r.opt_id(3)?.map(|id| id.to_string()),
                reason: r.get(4)?,
                changes: r.json(5)?.unwrap_or_default(),
                options: r.json(6)?,
            })
        })?;
        let (mut people, mut hooks) = (BTreeSet::new(), BTreeSet::new());
        for entry in &entries {
            people.extend(entry.user_id);
            let target = entry.target_id.as_deref().and_then(|t| t.parse::<Snowflake>().ok());
            match entry.action_type {
                MEMBER_KICK..=MEMBER_ROLES | MESSAGE_DELETE | MESSAGE_PIN | MESSAGE_UNPIN => people.extend(target),
                WEBHOOK_CREATE..=WEBHOOK_DELETE => hooks.extend(target),
                _ => {}
            }
        }
        let mut webhooks = Vec::new();
        for hook in hooks {
            // Those of channels this reader does not see are left out.
            let found = super::webhooks::find(cx, hook)?;
            webhooks.extend(found.filter(|h| guild.can_see(me.user, h.channel)).map(|h| h.public()));
        }
        Ok(Json(json!({
            "audit_log_entries": entries, "users": store::users(cx, &people.into_iter().collect::<Vec<_>>())?,
            "webhooks": webhooks, "application_commands": [], "auto_moderation_rules": [],
            "guild_scheduled_events": [], "integrations": [], "threads": [],
        })))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_differences_are_recorded() {
        let before =
            json!({"name": "a", "topic": null, "icon": "x", "position": 1, "thread_metadata": {"locked": false}});
        let after =
            json!({"name": "a", "topic": "t", "icon": null, "position": 2, "thread_metadata": {"locked": true}});
        let fields = ["name", "topic", "icon", "locked"];
        assert_eq!(
            changes(Some(before), Some(after.clone()), &fields),
            [
                json!({"key": "topic", "new_value": "t"}),
                json!({"key": "icon_hash", "old_value": "x"}),
                json!({"key": "locked", "old_value": false, "new_value": true}),
            ]
        );
        assert_eq!(changes(None, Some(after), &["name"]), [json!({"key": "name", "new_value": "a"})]);
    }
}
