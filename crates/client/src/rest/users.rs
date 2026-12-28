//! Accounts: ours, friends, profiles, notes and settings.

use super::{ImageData, Rest, answer, edit};
use crate::{Error, Password, Result, Token};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use turbocord_model::{GuildNotificationSettings, NotificationLevel, Relationship, Snowflake, Status, User};

edit! {
    /// Changing `username`, `email` or `new_password` needs `password`.
    AccountEdit {
        username: String,
        global_name: Option<String>,
        avatar: Option<ImageData>,
        email: String,
        password: Password,
        new_password: Password,
    }

    ProfileEdit {
        bio: Option<String>,
        pronouns: Option<String>,
        banner: Option<ImageData>,
        accent_color: Option<u32>,
    }

    SettingsEdit {
        /// The one other sessions of the account take. See also
        /// [`crate::GatewayHandle::set_presence`] for this session.
        status: Status,
        custom_status: Option<CustomStatus>,
        locale: String,
    }

    NotificationEdit {
        muted: bool,
        /// `Some(None)` mutes without an end.
        mute_config: Option<MuteConfig>,
        message_notifications: NotificationLevel,
        suppress_everyone: bool,
        suppress_roles: bool,
        /// By channel.
        channel_overrides: BTreeMap<Snowflake, ChannelNotificationEdit>,
    }

    ChannelNotificationEdit {
        muted: bool,
        mute_config: Option<MuteConfig>,
        message_notifications: NotificationLevel,
    }
}

/// When to stop muting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MuteConfig {
    /// ISO 8601 date.
    pub end_time: String,
    /// What the user chose, in seconds.
    pub selected_time_window: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomStatus {
    pub text: Option<String>,
    pub emoji_id: Option<Snowflake>,
    /// Name of the custom emoji, or the Unicode one itself.
    pub emoji_name: Option<String>,
    /// ISO 8601 date.
    pub expires_at: Option<String>,
}

answer! {
    GuildFolder {
        /// Absent for a guild that is not in a folder.
        id: Option<Value>,
        name: Option<String>,
        color: Option<u32>,
        guild_ids: Vec<Snowflake>,
    }

    UserSettings {
        status: Option<Status>,
        custom_status: Option<CustomStatus>,
        locale: Option<String>,
        /// The order of the guilds, chosen by the user.
        guild_folders: Vec<GuildFolder>,
    }

    MutualGuild {
        id: Snowflake,
        nick: Option<String>,
    }

    ProfileMetadata {
        bio: Option<String>,
        pronouns: Option<String>,
        banner: Option<String>,
        accent_color: Option<u32>,
        theme_colors: Option<Vec<u32>>,
    }

    Profile {
        user: User,
        user_profile: ProfileMetadata,
        guild_member_profile: Option<ProfileMetadata>,
        mutual_guilds: Vec<MutualGuild>,
        mutual_friends: Vec<User>,
        mutual_friends_count: Option<u32>,
        premium_since: Option<String>,
    }
}

impl Rest {
    // ---- Our account ----

    /// Also the way to check that a token works.
    pub async fn me(&self) -> Result<User> {
        self.get("/users/@me").receive("user").await
    }

    /// The server may answer with a new token, already in use here and to be stored.
    pub async fn edit_account(&self, edit: &AccountEdit) -> Result<(User, Option<Token>)> {
        #[derive(Deserialize)]
        struct Account {
            #[serde(flatten)]
            user: User,
            token: Option<String>,
        }
        let account: Account = self.patch("/users/@me").json(edit).receive("user").await?;
        let token = account.token.as_deref().map(Token::new).transpose()?;
        if token.is_some() {
            self.set_token(token.clone());
        }
        Ok((account.user, token))
    }

    pub async fn edit_profile(&self, edit: &ProfileEdit) -> Result<()> {
        self.patch("/users/@me/profile").json(edit).done().await
    }

    pub async fn settings(&self) -> Result<UserSettings> {
        self.get("/users/@me/settings").receive("settings").await
    }

    pub async fn edit_settings(&self, edit: &SettingsEdit) -> Result<()> {
        self.patch("/users/@me/settings").json(edit).done().await
    }

    /// `None` for private conversations.
    pub async fn edit_notifications(
        &self,
        guild: Option<Snowflake>,
        edit: &NotificationEdit,
    ) -> Result<GuildNotificationSettings> {
        let guild = guild.map_or_else(|| "@me".to_owned(), |g| g.to_string());
        self.patch(format!("/users/@me/guilds/{guild}/settings")).json(edit).receive("notification settings").await
    }

    // ---- Other people ----

    pub async fn user(&self, user: Snowflake) -> Result<User> {
        self.get(format!("/users/{user}")).receive("user").await
    }

    /// Only for people we share a guild or a friendship with.
    pub async fn profile(&self, user: Snowflake, guild: Option<Snowflake>) -> Result<Profile> {
        self.get(format!("/users/{user}/profile"))
            .query("with_mutual_guilds", true)
            .query("with_mutual_friends", true)
            .query_some("guild_id", guild)
            .receive("profile")
            .await
    }

    /// Our private note about someone, empty when there is none.
    pub async fn note(&self, user: Snowflake) -> Result<String> {
        #[derive(Deserialize)]
        struct Note {
            note: String,
        }
        match self.get(format!("/users/@me/notes/{user}")).receive::<Note>("note").await {
            Ok(note) => Ok(note.note),
            Err(Error::Api { status: 404, .. }) => Ok(String::new()),
            Err(e) => Err(e),
        }
    }

    pub async fn set_note(&self, user: Snowflake, note: &str) -> Result<()> {
        self.put(format!("/users/@me/notes/{user}")).json(&json!({ "note": note })).done().await
    }

    // ---- Relationships ----

    pub async fn relationships(&self) -> Result<Vec<Relationship>> {
        self.get("/users/@me/relationships").receive("relationships").await
    }

    /// `name` is a user name, or `name#1234` on servers still using tags.
    pub async fn request_friend(&self, name: &str) -> Result<()> {
        let name = name.trim().trim_start_matches('@');
        let tagged = name.rsplit_once('#').filter(|(_, tag)| tag.len() == 4 && tag.bytes().all(|b| b.is_ascii_digit()));
        let (username, discriminator) = tagged.map_or((name, None), |(name, tag)| (name, Some(tag)));
        let body = json!({ "username": username, "discriminator": discriminator });
        self.post("/users/@me/relationships").json(&body).done().await
    }

    /// Asks someone to be a friend, or accepts what they asked.
    pub async fn add_friend(&self, user: Snowflake) -> Result<()> {
        self.put(format!("/users/@me/relationships/{user}")).json(&json!({})).done().await
    }

    pub async fn block(&self, user: Snowflake) -> Result<()> {
        self.put(format!("/users/@me/relationships/{user}")).json(&json!({ "type": 2 })).done().await
    }

    /// Ends a friendship, a request in either direction, or a block.
    pub async fn remove_relationship(&self, user: Snowflake) -> Result<()> {
        self.delete(format!("/users/@me/relationships/{user}")).done().await
    }

    pub async fn set_friend_nickname(&self, user: Snowflake, nickname: Option<&str>) -> Result<()> {
        let body = json!({ "nickname": nickname });
        self.patch(format!("/users/@me/relationships/{user}")).json(&body).done().await
    }
}
