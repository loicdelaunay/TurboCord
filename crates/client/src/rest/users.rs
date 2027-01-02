//! Accounts: ours, friends, profiles, notes and settings.

use super::{ImageData, Rest, answer, edit};
use crate::{Error, Password, Result, Token};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use turbocord_model::{
    CustomStatus, FriendSources, GuildFolder, GuildNotificationSettings, NotificationLevel, Relationship, Snowflake,
    Status, User, UserSettings,
};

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
        guild_folders: Vec<GuildFolder>,
        restricted_guilds: Vec<Snowflake>,
        default_guilds_restricted: bool,
        friend_source_flags: FriendSources,
        show_current_game: bool,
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

/// When to stop muting. Read back as [`turbocord_model::MuteEnd`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MuteConfig {
    /// ISO 8601 date.
    pub end_time: String,
    /// What the user chose, in seconds.
    pub selected_time_window: u32,
}

answer! {
    MutualGuild {
        id: Snowflake,
        nick: Option<String>,
    }

    ProfileBadge {
        id: String,
        description: String,
    }

    ConnectedAccount {
        /// Name of the other site, such as `github`.
        #[serde(rename = "type")]
        kind: String,
        name: String,
        verified: bool,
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
        badges: Vec<ProfileBadge>,
        connected_accounts: Vec<ConnectedAccount>,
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

    /// Shows the tag of a guild beside our name, or none.
    pub async fn show_tag_of(&self, guild: Option<Snowflake>) -> Result<User> {
        let body = json!({ "identity_enabled": guild.is_some(), "identity_guild_id": guild });
        self.put("/users/@me/clan").json(&body).receive("user").await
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

    /// Hides what someone writes without telling them, whatever they are to us, or shows it
    /// again. [`Error::Unsupported`] where the server has never heard of it.
    pub async fn ignore(&self, user: Snowflake, ignored: bool) -> Result<()> {
        let path = format!("/users/@me/relationships/{user}/ignore");
        let call = if ignored { self.put(path) } else { self.delete(path) };
        match call.done().await {
            // Without a code, it is the address that does not exist, not the person.
            Err(Error::Api { status: 404 | 405, error }) if error.code == 0 => Err(Error::Unsupported),
            answer => answer,
        }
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
