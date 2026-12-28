//! Guilds and what administers them: roles, invites, emojis, stickers, webhooks.

use super::{ImageData, Rest, Upload, answer, edit, encode, upload::Form};
use crate::Result;
use serde::Serialize;
use serde_json::{Value, json};
use turbocord_model::{Emoji, Guild, Invite, Permissions, Role, Snowflake, Sticker, User};

edit! {
    GuildEdit {
        name: String,
        icon: Option<ImageData>,
        banner: Option<ImageData>,
        description: Option<String>,
        owner_id: Snowflake,
        system_channel_id: Option<Snowflake>,
        rules_channel_id: Option<Snowflake>,
        afk_channel_id: Option<Snowflake>,
        /// In seconds.
        afk_timeout: u32,
        /// 0 for every message, 1 for mentions only.
        default_message_notifications: u8,
        /// From 0, none, to 4, a verified phone number.
        verification_level: u8,
    }

    RoleEdit {
        name: String,
        permissions: Permissions,
        color: u32,
        /// Lists its members apart.
        hoist: bool,
        mentionable: bool,
        icon: Option<ImageData>,
        unicode_emoji: Option<String>,
    }

    EmojiEdit {
        name: String,
        /// Restricts it to these roles.
        roles: Vec<Snowflake>,
    }

    StickerEdit {
        name: String,
        description: String,
        /// The emoji it is suggested for.
        tags: String,
    }

    NewInvite {
        /// In seconds, 0 for never.
        max_age: u32,
        /// 0 for no limit.
        max_uses: u32,
        temporary: bool,
        /// Do not reuse a similar invite.
        unique: bool,
    }
}

answer! {
    AuditEntry {
        id: Snowflake,
        /// See Discord's list of audit log events.
        action_type: u32,
        user_id: Option<Snowflake>,
        target_id: Option<String>,
        reason: Option<String>,
        /// Objects with `key`, `old_value` and `new_value`.
        changes: Vec<Value>,
        options: Option<Value>,
    }

    AuditLog {
        audit_log_entries: Vec<AuditEntry>,
        /// The people the entries refer to.
        users: Vec<User>,
    }

    Webhook {
        id: Snowflake,
        /// 1 for an ordinary one, 2 for a followed channel, 3 for an application.
        #[serde(rename = "type")]
        kind: u8,
        channel_id: Option<Snowflake>,
        guild_id: Option<Snowflake>,
        name: Option<String>,
        avatar: Option<String>,
        user: Option<User>,
        /// Whoever knows it can write in the channel.
        url: Option<String>,
    }

    ScheduledEvent {
        id: Snowflake,
        guild_id: Snowflake,
        channel_id: Option<Snowflake>,
        name: String,
        description: Option<String>,
        scheduled_start_time: String,
        scheduled_end_time: Option<String>,
        /// 1 scheduled, 2 active, 3 completed, 4 canceled.
        status: u8,
        /// 1 stage, 2 voice, 3 somewhere else.
        entity_type: u8,
        entity_metadata: Option<Value>,
        creator: Option<User>,
        user_count: u32,
        image: Option<String>,
    }
}

/// Filters of the audit log.
#[derive(Clone, Copy, Debug, Default)]
pub struct AuditQuery {
    pub user: Option<Snowflake>,
    pub action: Option<u32>,
    pub before: Option<Snowflake>,
}

impl Rest {
    // ---- Guilds ----

    pub async fn guild(&self, guild: Snowflake) -> Result<Guild> {
        self.get(format!("/guilds/{guild}")).receive("guild").await
    }

    pub async fn create_guild(&self, name: &str, icon: Option<ImageData>) -> Result<Guild> {
        self.post("/guilds").json(&json!({ "name": name, "icon": icon })).receive("guild").await
    }

    pub async fn edit_guild(&self, guild: Snowflake, edit: &GuildEdit) -> Result<Guild> {
        self.patch(format!("/guilds/{guild}")).json(edit).receive("guild").await
    }

    pub async fn leave_guild(&self, guild: Snowflake) -> Result<()> {
        self.delete(format!("/users/@me/guilds/{guild}")).done().await
    }

    /// Only for the owner. Often answers [`crate::Error::MfaRequired`] first.
    pub async fn delete_guild(&self, guild: Snowflake) -> Result<()> {
        self.delete(format!("/guilds/{guild}")).done().await
    }

    pub async fn audit_log(&self, guild: Snowflake, query: &AuditQuery) -> Result<AuditLog> {
        self.get(format!("/guilds/{guild}/audit-logs"))
            .query("limit", 50)
            .query_some("user_id", query.user)
            .query_some("action_type", query.action)
            .query_some("before", query.before)
            .receive("audit log")
            .await
    }

    pub async fn scheduled_events(&self, guild: Snowflake) -> Result<Vec<ScheduledEvent>> {
        self.get(format!("/guilds/{guild}/scheduled-events")).query("with_user_count", true).receive("events").await
    }

    // ---- Roles ----

    pub async fn roles(&self, guild: Snowflake) -> Result<Vec<Role>> {
        self.get(format!("/guilds/{guild}/roles")).receive("roles").await
    }

    pub async fn create_role(&self, guild: Snowflake, role: &RoleEdit) -> Result<Role> {
        self.post(format!("/guilds/{guild}/roles")).json(role).receive("role").await
    }

    pub async fn edit_role(&self, guild: Snowflake, role: Snowflake, edit: &RoleEdit) -> Result<Role> {
        self.patch(format!("/guilds/{guild}/roles/{role}")).json(edit).receive("role").await
    }

    /// Higher positions win over lower ones.
    pub async fn move_roles(&self, guild: Snowflake, positions: &[(Snowflake, i32)]) -> Result<()> {
        #[derive(Serialize)]
        struct Position {
            id: Snowflake,
            position: i32,
        }
        let body: Vec<_> = positions.iter().map(|&(id, position)| Position { id, position }).collect();
        self.patch(format!("/guilds/{guild}/roles")).json(&body).done().await
    }

    pub async fn delete_role(&self, guild: Snowflake, role: Snowflake) -> Result<()> {
        self.delete(format!("/guilds/{guild}/roles/{role}")).done().await
    }

    // ---- Invites ----

    /// Works without being a member, and without an account.
    pub async fn invite(&self, code: &str) -> Result<Invite> {
        self.get(format!("/invites/{}", encode(code))).query("with_counts", true).receive("invite").await
    }

    /// `session` is the one of the gateway, needed for temporary guests.
    pub async fn accept_invite(&self, code: &str, session: Option<&str>) -> Result<Invite> {
        let body = session.map_or_else(|| json!({}), |id| json!({ "session_id": id }));
        self.post(format!("/invites/{}", encode(code))).json(&body).receive("invite").await
    }

    pub async fn revoke_invite(&self, code: &str) -> Result<()> {
        self.delete(format!("/invites/{}", encode(code))).done().await
    }

    pub async fn create_invite(&self, channel: Snowflake, invite: &NewInvite) -> Result<Invite> {
        self.post(format!("/channels/{channel}/invites")).json(invite).receive("invite").await
    }

    pub async fn guild_invites(&self, guild: Snowflake) -> Result<Vec<Invite>> {
        self.get(format!("/guilds/{guild}/invites")).receive("invites").await
    }

    pub async fn channel_invites(&self, channel: Snowflake) -> Result<Vec<Invite>> {
        self.get(format!("/channels/{channel}/invites")).receive("invites").await
    }

    // ---- Emojis and stickers ----

    pub async fn emojis(&self, guild: Snowflake) -> Result<Vec<Emoji>> {
        self.get(format!("/guilds/{guild}/emojis")).receive("emojis").await
    }

    pub async fn create_emoji(&self, guild: Snowflake, name: &str, image: &ImageData) -> Result<Emoji> {
        let body = json!({ "name": name, "image": image });
        self.post(format!("/guilds/{guild}/emojis")).json(&body).receive("emoji").await
    }

    pub async fn edit_emoji(&self, guild: Snowflake, emoji: Snowflake, edit: &EmojiEdit) -> Result<Emoji> {
        self.patch(format!("/guilds/{guild}/emojis/{emoji}")).json(edit).receive("emoji").await
    }

    pub async fn delete_emoji(&self, guild: Snowflake, emoji: Snowflake) -> Result<()> {
        self.delete(format!("/guilds/{guild}/emojis/{emoji}")).done().await
    }

    pub async fn stickers(&self, guild: Snowflake) -> Result<Vec<Sticker>> {
        self.get(format!("/guilds/{guild}/stickers")).receive("stickers").await
    }

    /// A PNG, APNG or GIF file. `tags` is the emoji it is suggested for.
    pub async fn create_sticker(
        &self,
        guild: Snowflake,
        name: &str,
        description: &str,
        tags: &str,
        file: &Upload,
    ) -> Result<Sticker> {
        let fields = [("name", name), ("description", description), ("tags", tags)];
        let fields = fields.map(|(k, v)| (k, v.to_owned())).to_vec();
        let form = Form::new(fields, vec![("file".to_owned(), file)], None).await?;
        self.post(format!("/guilds/{guild}/stickers")).form(form).receive("sticker").await
    }

    pub async fn edit_sticker(&self, guild: Snowflake, sticker: Snowflake, edit: &StickerEdit) -> Result<Sticker> {
        self.patch(format!("/guilds/{guild}/stickers/{sticker}")).json(edit).receive("sticker").await
    }

    pub async fn delete_sticker(&self, guild: Snowflake, sticker: Snowflake) -> Result<()> {
        self.delete(format!("/guilds/{guild}/stickers/{sticker}")).done().await
    }

    // ---- Webhooks ----

    pub async fn guild_webhooks(&self, guild: Snowflake) -> Result<Vec<Webhook>> {
        self.get(format!("/guilds/{guild}/webhooks")).receive("webhooks").await
    }

    pub async fn channel_webhooks(&self, channel: Snowflake) -> Result<Vec<Webhook>> {
        self.get(format!("/channels/{channel}/webhooks")).receive("webhooks").await
    }

    pub async fn create_webhook(&self, channel: Snowflake, name: &str, avatar: Option<ImageData>) -> Result<Webhook> {
        let body = json!({ "name": name, "avatar": avatar });
        self.post(format!("/channels/{channel}/webhooks")).json(&body).receive("webhook").await
    }

    pub async fn delete_webhook(&self, webhook: Snowflake) -> Result<()> {
        self.delete(format!("/webhooks/{webhook}")).done().await
    }
}
