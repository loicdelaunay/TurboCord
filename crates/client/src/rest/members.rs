//! Members of a guild and moderation. Combine with [`Rest::because`] to give a reason.

use super::{ImageData, Rest, edit};
use crate::Result;
use serde_json::json;
use turbocord_model::{Ban, Member, Snowflake};

edit! {
    MemberEdit {
        nick: Option<String>,
        /// Replaces every role.
        roles: Vec<Snowflake>,
        /// ISO 8601 date, 28 days ahead at most. `Some(None)` ends the timeout.
        communication_disabled_until: Option<String>,
    }

    /// Ourselves, in one guild.
    OwnMemberEdit {
        nick: Option<String>,
        /// Official Discord wants a subscription for this one.
        avatar: Option<ImageData>,
    }
}

impl Rest {
    pub async fn member(&self, guild: Snowflake, user: Snowflake) -> Result<Member> {
        self.get(format!("/guilds/{guild}/members/{user}")).receive("member").await
    }

    /// Members whose name starts with `query`. Official Discord refuses this to
    /// user accounts: use [`crate::GatewayHandle::request_members`] there.
    pub async fn search_members(&self, guild: Snowflake, query: &str, limit: u16) -> Result<Vec<Member>> {
        let call = self.get(format!("/guilds/{guild}/members/search"));
        call.query("query", query).query("limit", limit.clamp(1, 1000)).receive("members").await
    }

    /// Changes someone's nickname, roles or timeout.
    pub async fn edit_member(&self, guild: Snowflake, user: Snowflake, edit: &MemberEdit) -> Result<Member> {
        self.patch(format!("/guilds/{guild}/members/{user}")).json(edit).receive("member").await
    }

    /// What is cleared goes back to that of the account.
    pub async fn edit_own_member(&self, guild: Snowflake, edit: &OwnMemberEdit) -> Result<Member> {
        self.patch(format!("/guilds/{guild}/members/@me")).json(edit).receive("member").await
    }

    pub async fn add_role(&self, guild: Snowflake, user: Snowflake, role: Snowflake) -> Result<()> {
        self.put(format!("/guilds/{guild}/members/{user}/roles/{role}")).done().await
    }

    pub async fn remove_role(&self, guild: Snowflake, user: Snowflake, role: Snowflake) -> Result<()> {
        self.delete(format!("/guilds/{guild}/members/{user}/roles/{role}")).done().await
    }

    pub async fn kick(&self, guild: Snowflake, user: Snowflake) -> Result<()> {
        self.delete(format!("/guilds/{guild}/members/{user}")).done().await
    }

    /// Also deletes what the user wrote in the last `delete_seconds`, up to 7 days.
    pub async fn ban(&self, guild: Snowflake, user: Snowflake, delete_seconds: u32) -> Result<()> {
        let mut body = json!({ "delete_message_seconds": delete_seconds });
        if !self.endpoints().quirks.official {
            // The former unit, the only one older servers know.
            body["delete_message_days"] = delete_seconds.div_ceil(86_400).into();
        }
        self.put(format!("/guilds/{guild}/bans/{user}")).json(&body).done().await
    }

    pub async fn unban(&self, guild: Snowflake, user: Snowflake) -> Result<()> {
        self.delete(format!("/guilds/{guild}/bans/{user}")).done().await
    }

    /// Ordered by user, 1000 at a time.
    pub async fn bans(&self, guild: Snowflake, after: Option<Snowflake>) -> Result<Vec<Ban>> {
        self.get(format!("/guilds/{guild}/bans")).query("limit", 1000).query_some("after", after).receive("bans").await
    }
}
