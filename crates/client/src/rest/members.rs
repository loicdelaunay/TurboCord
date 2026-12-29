//! Members of a guild and moderation. Combine with [`Rest::because`] to give a reason.

use super::{ImageData, Rest, edit};
use crate::{Error, Result};
use serde::Deserialize;
use serde_json::json;
use turbocord_model::{Ban, Member, Snowflake};

edit! {
    MemberEdit {
        nick: Option<String>,
        /// Replaces every role.
        roles: Vec<Snowflake>,
        /// ISO 8601 date, 28 days ahead at most. `Some(None)` ends the timeout.
        communication_disabled_until: Option<String>,
        /// By a moderator, for everybody and until told otherwise. This one, `deaf` and
        /// `channel_id` are refused for someone who is in no voice channel.
        mute: bool,
        deaf: bool,
        /// Moves them to another voice channel of the guild. `Some(None)` disconnects them.
        channel_id: Option<Snowflake>,
    }

    /// Ourselves, in one guild.
    OwnMemberEdit {
        nick: Option<String>,
        /// Official Discord wants a subscription for this one.
        avatar: Option<ImageData>,
    }
}

/// The numbers of Discord.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MemberOrder {
    #[default]
    LastJoined = 1,
    FirstJoined = 2,
    NewestAccount = 3,
    OldestAccount = 4,
}

/// Which members to list, for those who manage them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct MemberQuery {
    /// Part of a name, or an identifier.
    pub name: String,
    pub role: Option<Snowflake>,
    pub order: MemberOrder,
    /// The last one of the former page, with when it joined in Unix milliseconds.
    pub after: Option<(Snowflake, u64)>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct MemberPage {
    pub members: Vec<Member>,
    /// How many match, when the server says it.
    pub total: Option<u32>,
    pub has_more: bool,
}

impl Rest {
    /// 100 members at a time.
    pub async fn browse_members(&self, guild: Snowflake, query: &MemberQuery) -> Result<MemberPage> {
        const PAGE: usize = 100;
        #[derive(Deserialize)]
        struct Row {
            member: Member,
        }
        #[derive(Deserialize)]
        struct Answer {
            #[serde(default)]
            members: Vec<Row>,
            #[serde(default)]
            total_result_count: u32,
        }
        let mut filters = json!({});
        let name = query.name.trim();
        if !name.is_empty() {
            filters["usernames"] = json!({ "or_query": [name] });
        }
        if let Some(role) = query.role {
            filters["roles"] = json!({ "and_query": [role] });
        }
        let mut body = json!({ "limit": PAGE, "sort": query.order as u8, "and_query": filters, "or_query": {} });
        if let Some((user, joined)) = query.after {
            body["after"] = json!({ "user_id": user, "guild_joined_at": joined });
        }
        match self.post(format!("/guilds/{guild}/members-search")).json(&body).receive::<Answer>("members").await {
            Ok(answer) => {
                let has_more = answer.members.len() >= PAGE;
                let members = answer.members.into_iter().map(|r| r.member).collect();
                Ok(MemberPage { members, total: Some(answer.total_result_count), has_more })
            }
            // Servers without this route have simpler ones, open to everyone.
            Err(e @ Error::Api { status: 404 | 405 | 501, .. })
                if e.api_code() < 10_000 && !self.endpoints().quirks.official =>
            {
                if !name.is_empty() {
                    let members = self.search_members(guild, name, 100).await?;
                    return Ok(MemberPage { members, ..Default::default() });
                }
                let call = self.get(format!("/guilds/{guild}/members")).query("limit", PAGE);
                let after = query.after.map(|(user, _)| user);
                let members: Vec<Member> = call.query_some("after", after).receive("members").await?;
                Ok(MemberPage { has_more: members.len() >= PAGE, members, total: None })
            }
            Err(e) => Err(e),
        }
    }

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

    /// By name, or by identifier.
    pub async fn search_bans(&self, guild: Snowflake, query: &str) -> Result<Vec<Ban>> {
        let call = self.get(format!("/guilds/{guild}/bans/search")).query("query", query.trim());
        call.query("limit", 100).receive("bans").await
    }
}
