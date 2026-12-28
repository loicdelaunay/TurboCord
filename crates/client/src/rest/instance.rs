//! The server itself: what it says of itself, and who may create an account on
//! it. Only `turbocord-server` answers the second part, to its administrators.

use super::{Rest, answer, edit, encode};
use crate::Result;
use turbocord_model::Snowflake;

answer! {
    InstanceInfo {
        #[serde(rename = "instanceName")]
        name: String,
        registration: Registration,
    }

    Registration {
        /// An account takes an invitation.
        #[serde(rename = "inviteOnly")]
        invite_only: bool,
        /// Whether that of a guild is enough.
        #[serde(rename = "guildInvites")]
        guild_invites: bool,
    }

    /// Lets people create their account.
    InstanceInvite {
        code: String,
        guild_id: Option<Snowflake>,
        max_uses: u32,
        uses: u32,
        expires_at: Option<String>,
    }
}

edit! {
    NewInstanceInvite {
        /// 0 for no limit.
        max_uses: u32,
        /// In seconds, 0 for never.
        max_age: u64,
        /// Joined by those who use it.
        guild_id: Snowflake,
    }
}

impl Rest {
    pub async fn instance_info(&self) -> Result<InstanceInfo> {
        self.get("/policies/instance").receive("instance").await
    }

    pub async fn instance_invites(&self) -> Result<Vec<InstanceInvite>> {
        self.get("/instance/invites").receive("invitations").await
    }

    pub async fn create_instance_invite(&self, invite: &NewInstanceInvite) -> Result<InstanceInvite> {
        self.post("/instance/invites").json(invite).receive("invitation").await
    }

    pub async fn delete_instance_invite(&self, code: &str) -> Result<()> {
        self.delete(format!("/instance/invites/{}", encode(code))).done().await
    }
}
