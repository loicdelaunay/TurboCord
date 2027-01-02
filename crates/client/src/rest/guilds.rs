//! Guilds and what administers them: roles, invites, emojis, stickers, webhooks.

use super::{ImageData, Rest, Upload, answer, edit, encode, upload::Form};
use crate::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use turbocord_model::{
    AuditLog, Emoji, Guild, Invite, Permissions, Role, RoleColors, ScheduledEvent, Snowflake, Sticker, User, Webhook,
};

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
        /// 0 nobody, 1 members without a role, 2 everyone. Official Discord only.
        explicit_content_filter: u8,
        /// All of them, known or not.
        features: Vec<String>,
    }

    RoleEdit {
        name: String,
        permissions: Permissions,
        color: u32,
        /// Instead of `color`, where the guild has `ENHANCED_ROLE_COLORS`.
        colors: RoleColors,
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

    WebhookEdit {
        name: String,
        avatar: Option<ImageData>,
        /// Moves it.
        channel_id: Snowflake,
    }

    /// Creates or changes an event.
    ScheduledEventEdit {
        name: String,
        description: Option<String>,
        /// ISO 8601 date.
        scheduled_start_time: String,
        /// Needed by an event somewhere else.
        scheduled_end_time: Option<String>,
        /// 1 stage, 2 voice, 3 somewhere else.
        entity_type: u8,
        /// For the first two kinds.
        channel_id: Option<Snowflake>,
        /// For the last one.
        #[serde(rename = "entity_metadata", serialize_with = "location")]
        location: String,
        image: Option<ImageData>,
        /// 2 starts it, 3 ends it, 4 cancels it.
        status: u8,
    }
}

answer! {
    /// A guild of the directory.
    ListedGuild {
        id: Snowflake,
        name: String,
        icon: Option<String>,
        banner: Option<String>,
        description: Option<String>,
        approximate_member_count: u64,
        approximate_presence_count: u64,
    }

    Directory {
        guilds: Vec<ListedGuild>,
        total: u32,
    }
}

fn location<S: serde::Serializer>(place: &Option<String>, s: S) -> Result<S::Ok, S::Error> {
    json!({ "location": place }).serialize(s)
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

    pub async fn create_scheduled_event(&self, guild: Snowflake, event: &ScheduledEventEdit) -> Result<ScheduledEvent> {
        let mut body = json!(event);
        // Visible to the members of the guild, the only level there is.
        body["privacy_level"] = 2.into();
        self.post(format!("/guilds/{guild}/scheduled-events")).json(&body).receive("event").await
    }

    /// Also starts, ends or cancels it, with `status`.
    pub async fn edit_scheduled_event(
        &self,
        guild: Snowflake,
        event: Snowflake,
        edit: &ScheduledEventEdit,
    ) -> Result<ScheduledEvent> {
        self.patch(format!("/guilds/{guild}/scheduled-events/{event}")).json(edit).receive("event").await
    }

    /// Removes it without a trace, where `status` 4 tells that it was cancelled.
    pub async fn delete_scheduled_event(&self, guild: Snowflake, event: Snowflake) -> Result<()> {
        self.delete(format!("/guilds/{guild}/scheduled-events/{event}")).done().await
    }

    /// Tells whether we are interested in an event.
    pub async fn follow_scheduled_event(&self, guild: Snowflake, event: Snowflake, interested: bool) -> Result<()> {
        let path = format!("/guilds/{guild}/scheduled-events/{event}/users/@me");
        if interested { self.put(path).json(&json!({})).done().await } else { self.delete(path).done().await }
    }

    /// Interested people, 100 at a time.
    pub async fn scheduled_event_users(
        &self,
        guild: Snowflake,
        event: Snowflake,
        after: Option<Snowflake>,
    ) -> Result<Vec<User>> {
        #[derive(Deserialize)]
        struct Interested {
            user: User,
        }
        let call = self.get(format!("/guilds/{guild}/scheduled-events/{event}/users"));
        let users: Vec<Interested> = call.query("limit", 100).query_some("after", after).receive("event").await?;
        Ok(users.into_iter().map(|i| i.user).collect())
    }

    /// The events of a guild that we said we are interested in.
    pub async fn followed_scheduled_events(&self, guild: Snowflake) -> Result<Vec<Snowflake>> {
        #[derive(Deserialize)]
        struct Followed {
            guild_scheduled_event_id: Snowflake,
        }
        let call = self.get("/users/@me/scheduled-events").query("guild_ids", guild);
        let followed: Vec<Followed> = call.receive("events").await?;
        Ok(followed.into_iter().map(|f| f.guild_scheduled_event_id).collect())
    }

    /// The guilds that anyone may join, by 24.
    pub async fn discover_guilds(&self, query: &str, offset: u32) -> Result<Directory> {
        let call = self.get("/discoverable-guilds").query("offset", offset).query("limit", 24);
        call.query_some("query", Some(query).filter(|q| !q.is_empty())).receive("directory").await
    }

    /// Joins one of them, without an invitation.
    pub async fn join_guild(&self, guild: Snowflake) -> Result<()> {
        self.put(format!("/guilds/{guild}/members/@me")).json(&json!({})).done().await
    }

    // ---- Roles ----

    pub async fn roles(&self, guild: Snowflake) -> Result<Vec<Role>> {
        self.get(format!("/guilds/{guild}/roles")).receive("roles").await
    }

    /// How many members have each role.
    pub async fn role_counts(&self, guild: Snowflake) -> Result<HashMap<Snowflake, u32>> {
        self.get(format!("/guilds/{guild}/roles/member-counts")).receive("roles").await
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

    pub async fn edit_webhook(&self, webhook: Snowflake, edit: &WebhookEdit) -> Result<Webhook> {
        self.patch(format!("/webhooks/{webhook}")).json(edit).receive("webhook").await
    }

    pub async fn delete_webhook(&self, webhook: Snowflake) -> Result<()> {
        self.delete(format!("/webhooks/{webhook}")).done().await
    }
}
